//! 应用功能 `preview`：读取会话 `transcript.jsonl` 并返回清洗后的最近对话轮次。

use std::sync::Arc;

use files_contract::{FILES, Files};
use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait, register_component,
};
use log_contract::{LOG, Logger};
use preview_contracts::{PREVIEW, Preview, SessionPreview};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
struct Config {
    /// 每个会话最多返回的最近对话轮次数。
    max_turns: usize,
    /// 单条消息最大字符数。
    max_chars_per_message: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_turns: 12,
            max_chars_per_message: 600,
        }
    }
}

struct Service {
    files: Arc<dyn Files>,
    log: Logger,
    max_turns: usize,
    max_chars_per_message: usize,
}

#[async_trait]
impl Preview for Service {
    async fn load(&self, session_id: String) -> Result<SessionPreview, AppError> {
        if session_id.trim().is_empty() || session_id.contains('/') || session_id.contains("..") {
            return Err(AppError::validation(format!("无效的会话 ID：{session_id}")));
        }
        let path = preview_core::transcript_rel_path(&session_id);
        let Some(raw) = self.files.read(path).await? else {
            self.log
                .debug(format!("会话 {session_id} 尚无 transcript.jsonl"))
                .await;
            return Ok(SessionPreview::default());
        };
        Ok(preview_core::parse_transcript(
            &raw,
            self.max_turns,
            self.max_chars_per_message,
        ))
    }
}

/// 应用功能组件：`preview`。
pub struct PreviewComponent;

impl Component for PreviewComponent {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "preview",
            kind: Kind::Feature,
            summary: "解析 transcript.jsonl 提供会话对话内容预览",
            provides: vec![PREVIEW.id()],
            requires: vec![FILES.id(), LOG.id()],
            optional_requires: vec![],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let cfg: Config = config.parse()?;
        let files = host.resolve(&FILES)?;
        let log = Logger::new(host.resolve(&LOG)?, "preview");
        host.provide(
            &PREVIEW,
            Arc::new(Service {
                files,
                log,
                max_turns: cfg.max_turns,
                max_chars_per_message: cfg.max_chars_per_message,
            }),
        )
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<Config>()
    }
}

register_component!(PreviewComponent);

#[cfg(test)]
mod tests {
    use super::*;
    use files_contract::testing::MemoryFiles;
    use log_contract::testing::MemoryLog;
    use preview_contracts::TurnRole;

    #[tokio::test]
    async fn loads_turns_from_memory_files() {
        let files = MemoryFiles::default();
        files
            .write(
                "brain/s1/.system_generated/logs/transcript.jsonl".to_owned(),
                r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"t1","content":"<USER_REQUEST>\n你好\n</USER_REQUEST>"}"#
                    .to_owned(),
            )
            .await
            .unwrap();

        let app = testkit::app()
            .with(files)
            .with(MemoryLog::default())
            .with(PreviewComponent)
            .boot()
            .await
            .unwrap();
        let svc = app.resolve(&PREVIEW).unwrap();
        let res = svc.load("s1".to_owned()).await.unwrap();
        assert_eq!(res.turns.len(), 1);
        assert_eq!(res.turns[0].role, TurnRole::User);
        assert_eq!(res.turns[0].text, "你好");

        let empty = svc.load("missing".to_owned()).await.unwrap();
        assert!(empty.turns.is_empty());
        app.stop().await;
    }
}
