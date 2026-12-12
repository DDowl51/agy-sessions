//! 契约：会话自定义标题（侧车存储，不修改 agy 自身数据库）。

use kernel_api::{AppError, contract};
use serde::{Deserialize, Serialize};

/// 一条自定义标题记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleEntry {
    pub session_id: String,
    pub title: String,
    pub updated_at: i64,
}

contract! {
    /// 会话自定义标题存储。
    pub trait Aliases as ALIASES = service("aliases", 1) {
        /// 列出全部已保存的自定义标题。
        async fn list_all(&self) -> Result<Vec<TitleEntry>, AppError>;

        /// 设置自定义标题；当 `title` 去除首尾空白后为空时，清除该会话的自定义标题并恢复原标题。
        async fn set(&self, session_id: String, title: String) -> Result<(), AppError>;

        /// 删除指定会话的自定义标题（不存在返回 false）。
        async fn remove(&self, session_id: String) -> Result<bool, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 内存假实现：供组件测试使用。

    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, PoisonError};

    use kernel_api::{AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait};

    use super::{ALIASES, Aliases, TitleEntry};

    #[derive(Clone, Default)]
    pub struct FakeAliases(Arc<Mutex<BTreeMap<String, TitleEntry>>>);

    #[async_trait]
    impl Aliases for FakeAliases {
        async fn list_all(&self) -> Result<Vec<TitleEntry>, AppError> {
            Ok(self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .values()
                .cloned()
                .collect())
        }

        async fn set(&self, session_id: String, title: String) -> Result<(), AppError> {
            let trimmed = title.trim();
            let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if trimmed.is_empty() {
                map.remove(&session_id);
            } else {
                map.insert(
                    session_id.clone(),
                    TitleEntry {
                        session_id,
                        title: trimmed.to_owned(),
                        updated_at: 0,
                    },
                );
            }
            Ok(())
        }

        async fn remove(&self, session_id: String) -> Result<bool, AppError> {
            Ok(self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&session_id)
                .is_some())
        }
    }

    impl Component for FakeAliases {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "aliases-fake",
                kind: Kind::Service,
                summary: "测试用的内存自定义标题服务",
                provides: vec![ALIASES.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&ALIASES, Arc::new(self.clone()))
        }
    }
}
