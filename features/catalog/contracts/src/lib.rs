//! 契约：会话目录与全文检索。

use kernel_api::{AppError, contract};
use serde::{Deserialize, Serialize};

/// 单条会话摘要（聚合数据库元数据、文件大小、活跃状态与自定义标题）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    /// 最终展示标题（自定义标题 → 原生 title → preview → `(untitled)`）。
    pub display_title: String,
    /// agy 原生标题（`title` 或 `preview` 回退，无自定义覆盖）。
    pub native_title: String,
    /// 本工具侧车库中的自定义标题（如有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
    /// 解码后的主工作目录绝对路径（如 `/home/user/code/app`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_dir: Option<String>,
    /// 所有工作目录路径。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_dirs: Vec<String>,
    /// 最后修改时间（UTC 毫秒，0 表示未知）。
    pub modified_ms: i64,
    pub step_count: i64,
    /// 主会话 `.db` 文件字节数。
    pub size_bytes: u64,
    /// 是否正被存活的 agy 进程持有文件锁。
    pub is_active: bool,
    /// 父会话 ID（顶层会话为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub nesting_depth: i64,
    /// 子代理名称（如 `implementer`、`research`、`self`）。
    #[serde(default)]
    pub agent_name: String,
    /// 挂在该会话下的子会话数量。
    pub subagent_count: usize,
    /// 子会话 `.db` 合计字节数。
    pub subagent_size_bytes: u64,
}

/// 顶层会话列表查询条件。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CatalogQuery {
    /// 若给定则仅匹配包含该目录的会话。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_filter: Option<String>,
    /// 当 `workspace_filter` 命不中任何会话时，是否自动回退到全部目录。
    #[serde(default)]
    pub fallback_all_when_empty: bool,
    /// 是否包含 `step_count == 0` 的空会话。
    #[serde(default)]
    pub include_empty: bool,
    /// 关键词（按标题、路径、ID 模糊匹配，或走 FTS5 全文匹配）。
    #[serde(default)]
    pub search: String,
    /// true 使用 FTS5 全文检索，false 使用本地标题/路径过滤。
    #[serde(default)]
    pub full_text: bool,
}

/// 列表查询结果。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CatalogListResult {
    pub sessions: Vec<SessionSummary>,
    /// 过滤前所有顶层非空会话总数（供顶栏状态显示）。
    pub total_top_level: usize,
    /// 空会话总数（`step_count == 0` 的顶层会话）。
    pub empty_count: usize,
    /// 因当前目录无会话而触发自动回退到全部目录时为 true。
    pub fell_back_to_all: bool,
}

contract! {
    /// 会话目录查询。
    pub trait Catalog as CATALOG = service("catalog", 1) {
        /// 查询顶层会话列表（默认排除子代理会话，按修改时间倒序）。
        async fn list(&self, query: CatalogQuery) -> Result<CatalogListResult, AppError>;

        /// 列出指定父会话下的全部子代理会话（按修改时间倒序）。
        async fn list_children(&self, parent_id: String) -> Result<Vec<SessionSummary>, AppError>;

        /// 按 ID 获取单条会话详情（含顶层与子会话）。
        async fn get(&self, session_id: String) -> Result<Option<SessionSummary>, AppError>;

        /// 列出全部顶层空会话（`step_count == 0`），用于批量清理。
        async fn list_empty(&self) -> Result<Vec<SessionSummary>, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 假实现：供 `browser`、`maintenance` 组件测试使用。

    use std::sync::{Arc, Mutex, PoisonError};

    use kernel_api::{AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait};

    use super::{CATALOG, Catalog, CatalogListResult, CatalogQuery, SessionSummary};

    #[derive(Clone, Default)]
    pub struct FakeCatalog(Arc<Mutex<Vec<SessionSummary>>>);

    impl FakeCatalog {
        pub fn set_sessions(&self, sessions: Vec<SessionSummary>) -> &Self {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = sessions;
            self
        }

        pub fn remove_id(&self, id: &str) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|s| s.id != id);
        }
    }

    #[async_trait]
    impl Catalog for FakeCatalog {
        async fn list(&self, query: CatalogQuery) -> Result<CatalogListResult, AppError> {
            let all = self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let top: Vec<SessionSummary> = all
                .into_iter()
                .filter(|s| s.parent_id.is_none() && s.nesting_depth == 0)
                .collect();
            let empty_count = top.iter().filter(|s| s.step_count == 0).count();
            let total_top_level = top.len() - empty_count;
            let base: Vec<SessionSummary> = top
                .into_iter()
                .filter(|s| query.include_empty || s.step_count > 0)
                .collect();

            let mut fell_back = false;
            let scoped = if let Some(ref ws) = query.workspace_filter {
                let matched: Vec<SessionSummary> = base
                    .iter()
                    .filter(|s| s.workspace_dir.as_deref() == Some(ws.as_str()))
                    .cloned()
                    .collect();
                if matched.is_empty() && query.fallback_all_when_empty && !base.is_empty() {
                    fell_back = true;
                    base
                } else {
                    matched
                }
            } else {
                base
            };

            let q = query.search.trim().to_lowercase();
            let sessions = if q.is_empty() {
                scoped
            } else {
                scoped
                    .into_iter()
                    .filter(|s| {
                        s.display_title.to_lowercase().contains(&q)
                            || s.workspace_dir
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&q)
                            || s.id.to_lowercase().contains(&q)
                    })
                    .collect()
            };

            Ok(CatalogListResult {
                sessions,
                total_top_level,
                empty_count,
                fell_back_to_all: fell_back,
            })
        }

        async fn list_children(&self, parent_id: String) -> Result<Vec<SessionSummary>, AppError> {
            let all = self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            Ok(all
                .into_iter()
                .filter(|s| s.parent_id.as_deref() == Some(parent_id.as_str()))
                .collect())
        }

        async fn get(&self, session_id: String) -> Result<Option<SessionSummary>, AppError> {
            let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(all.iter().find(|s| s.id == session_id).cloned())
        }

        async fn list_empty(&self) -> Result<Vec<SessionSummary>, AppError> {
            let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(all
                .iter()
                .filter(|s| s.parent_id.is_none() && s.nesting_depth == 0 && s.step_count == 0)
                .cloned()
                .collect())
        }
    }

    impl Component for FakeCatalog {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "catalog-fake",
                kind: Kind::Service,
                summary: "测试用的内存会话目录服务",
                provides: vec![CATALOG.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&CATALOG, Arc::new(self.clone()))
        }
    }
}
