//! 契约：会话对话内容预览。

use kernel_api::{AppError, contract};
use serde::{Deserialize, Serialize};

/// 对话轮次的角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    User,
    Assistant,
    System,
}

/// 一条清洗后的对话消息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewTurn {
    pub role: TurnRole,
    pub created_at: String,
    pub text: String,
}

/// 单个会话的预览摘要。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionPreview {
    /// transcript 中的总步数（行数）。
    pub total_lines: usize,
    /// 提取出的最近若干轮可见对话。
    pub turns: Vec<PreviewTurn>,
}

contract! {
    /// 会话内容预览。
    pub trait Preview as PREVIEW = service("preview", 1) {
        /// 读取指定会话的最近对话轮次。transcript 不存在时返回空 `SessionPreview`。
        async fn load(&self, session_id: String) -> Result<SessionPreview, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 假实现：供组件测试使用。

    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, PoisonError};

    use kernel_api::{AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait};

    use super::{PREVIEW, Preview, SessionPreview};

    #[derive(Clone, Default)]
    pub struct FakePreview(Arc<Mutex<BTreeMap<String, SessionPreview>>>);

    impl FakePreview {
        pub fn insert(&self, id: impl Into<String>, preview: SessionPreview) -> &Self {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id.into(), preview);
            self
        }
    }

    #[async_trait]
    impl Preview for FakePreview {
        async fn load(&self, session_id: String) -> Result<SessionPreview, AppError> {
            Ok(self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&session_id)
                .cloned()
                .unwrap_or_default())
        }
    }

    impl Component for FakePreview {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "preview-fake",
                kind: Kind::Service,
                summary: "测试用的内存预览服务",
                provides: vec![PREVIEW.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&PREVIEW, Arc::new(self.clone()))
        }
    }
}
