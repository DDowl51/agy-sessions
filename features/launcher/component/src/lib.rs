//! 应用功能 `launcher`：校验原工作目录并构造 `agy --resume` 命令。

use std::sync::Arc;

use interactive_exec_contract::{INTERACTIVE_EXEC, InteractiveExec};
use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait, register_component,
};
use launcher_contracts::{LAUNCHER, Launcher, ResumePlan, ResumeRequest};
use log_contract::{LOG, Logger};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
struct Config {
    /// 恢复会话时调用的可执行程序名。
    program: String,
    /// 附加在 `--resume <id>` 之前的额外命令行参数。
    extra_args: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            program: "agy".to_owned(),
            extra_args: Vec::new(),
        }
    }
}

struct Service {
    exec: Arc<dyn InteractiveExec>,
    log: Logger,
    program: String,
    extra_args: Vec<String>,
}

#[async_trait]
impl Launcher for Service {
    async fn prepare_resume(&self, request: ResumeRequest) -> Result<ResumePlan, AppError> {
        if request.session_id.trim().is_empty() {
            return Err(AppError::validation("会话 ID 不能为空"));
        }
        let exists = match &request.workspace_dir {
            Some(dir) if !dir.trim().is_empty() => self.exec.dir_exists(dir.clone()).await?,
            _ => true,
        };
        if !exists {
            self.log
                .warn(format!(
                    "会话 {} 的原目录不存在：{:?}",
                    request.session_id, request.workspace_dir
                ))
                .await;
        }
        Ok(launcher_core::decide_plan(
            &self.program,
            &self.extra_args,
            &request,
            exists,
        ))
    }
}

/// 应用功能组件：`launcher`。
pub struct LauncherComponent;

impl Component for LauncherComponent {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "launcher",
            kind: Kind::Feature,
            summary: "校验目标工作目录并生成 agy --resume 交接命令",
            provides: vec![LAUNCHER.id()],
            requires: vec![INTERACTIVE_EXEC.id(), LOG.id()],
            optional_requires: vec![],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let cfg: Config = config.parse()?;
        if cfg.program.trim().is_empty() {
            return Err(AppError::config("launcher.program 不能为空"));
        }
        let exec = host.resolve(&INTERACTIVE_EXEC)?;
        let log = Logger::new(host.resolve(&LOG)?, "launcher");
        host.provide(
            &LAUNCHER,
            Arc::new(Service {
                exec,
                log,
                program: cfg.program,
                extra_args: cfg.extra_args,
            }),
        )
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<Config>()
    }
}

register_component!(LauncherComponent);

#[cfg(test)]
mod tests {
    use super::*;
    use interactive_exec_contract::testing::FakeInteractiveExec;
    use log_contract::testing::MemoryLog;

    #[tokio::test]
    async fn checks_directory_via_interactive_exec() {
        let exec = FakeInteractiveExec::default();
        exec.add_dir("/home/user/code/a");

        let app = testkit::app()
            .with(exec)
            .with(MemoryLog::default())
            .with(LauncherComponent)
            .boot()
            .await
            .unwrap();
        let launcher = app.resolve(&LAUNCHER).unwrap();

        let ready = launcher
            .prepare_resume(ResumeRequest {
                session_id: "id-1".to_owned(),
                workspace_dir: Some("/home/user/code/a".to_owned()),
                allow_fallback_cwd: false,
            })
            .await
            .unwrap();
        assert!(matches!(ready, ResumePlan::Ready { .. }));

        let missing = launcher
            .prepare_resume(ResumeRequest {
                session_id: "id-2".to_owned(),
                workspace_dir: Some("/home/user/deleted".to_owned()),
                allow_fallback_cwd: false,
            })
            .await
            .unwrap();
        assert!(matches!(missing, ResumePlan::WorkspaceMissing { .. }));
        app.stop().await;
    }
}
