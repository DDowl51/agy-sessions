//! 应用功能 `catalog`：聚合只读 SQLite 会话摘要、`.db` 文件大小、文件锁活跃态与 FTS5 检索。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use aliases_contracts::{ALIASES, Aliases};
use catalog_contracts::{CATALOG, Catalog, CatalogListResult, CatalogQuery, SessionSummary};
use catalog_core::{FileMeta, RawSummaryRow};
use files_contract::{FILES, Files};
use kernel_api::{
    AppError, Component, ConfigSection, ErrorKind, Host, Kind, Manifest, NoConfig, async_trait,
    register_component,
};
use lock_probe_contract::{LOCK_PROBE, LockProbe};
use log_contract::{LOG, Logger};
use sqlite_ro_contract::{SQLITE_RO, SqlValue, SqliteRo, Statement};

const SELECT_ALL_SUMMARIES: &str = "\
SELECT conversation_id, title, preview, step_count, last_modified_time, \
       workspace_uris, agent_name, parent_conversation_id, nesting_depth \
FROM conversation_summaries";

const SELECT_FTS_IDS: &str = "\
SELECT DISTINCT conversation_id FROM conversations_fts WHERE conversations_fts MATCH ?1";

struct Service {
    db: Arc<dyn SqliteRo>,
    files: Arc<dyn Files>,
    aliases: Option<Arc<dyn Aliases>>,
    locks: Option<Arc<dyn LockProbe>>,
    log: Logger,
}

fn cell_str(row: &[SqlValue], idx: usize) -> String {
    row.get(idx)
        .and_then(SqlValue::as_str)
        .unwrap_or("")
        .to_owned()
}

fn cell_i64(row: &[SqlValue], idx: usize) -> i64 {
    row.get(idx).and_then(SqlValue::as_i64).unwrap_or(0)
}

impl Service {
    async fn load_all(&self) -> Result<Vec<SessionSummary>, AppError> {
        let rows = match self.db.query(Statement::new(SELECT_ALL_SUMMARIES)).await {
            Ok(r) => r,
            Err(e) if e.kind == ErrorKind::NotFound => {
                self.log
                    .warn(format!("会话摘要库不存在，按空列表处理：{}", e.message))
                    .await;
                return Ok(Vec::new());
            }
            Err(e) => return Err(e),
        };

        let raw_rows: Vec<RawSummaryRow> = rows
            .rows
            .iter()
            .map(|r| RawSummaryRow {
                id: cell_str(r, 0),
                title: cell_str(r, 1),
                preview: cell_str(r, 2),
                step_count: cell_i64(r, 3),
                last_modified_time: cell_str(r, 4),
                workspace_uris: cell_str(r, 5),
                agent_name: cell_str(r, 6),
                parent_conversation_id: cell_str(r, 7),
                nesting_depth: cell_i64(r, 8),
            })
            .collect();

        // 从 conversations/*.db 统计文件体积与文件系统修改时间
        let mut file_meta = BTreeMap::new();
        match self
            .files
            .list("conversations".to_owned(), ".db".to_owned())
            .await
        {
            Ok(list) => {
                for info in list {
                    if let Some(stem) = info
                        .path
                        .strip_prefix("conversations/")
                        .and_then(|s| s.strip_suffix(".db"))
                    {
                        file_meta.insert(
                            stem.to_owned(),
                            FileMeta {
                                size_bytes: info.size,
                                modified_ms: info.modified_ms,
                            },
                        );
                    }
                }
            }
            Err(e) => {
                self.log
                    .warn(format!("读取 conversations/*.db 列表失败：{}", e.message))
                    .await;
            }
        }

        // 探测 presence/<id>.lock 活跃状态（可选服务）
        let mut active_ids = BTreeSet::new();
        if let Some(ref probe) = self.locks {
            let lock_paths: Vec<String> = raw_rows
                .iter()
                .map(|r| format!("presence/{}.lock", r.id))
                .collect();
            match probe.held(lock_paths).await {
                Ok(held) => {
                    for p in held {
                        if let Some(id) = p
                            .strip_prefix("presence/")
                            .and_then(|s| s.strip_suffix(".lock"))
                        {
                            active_ids.insert(id.to_owned());
                        }
                    }
                }
                Err(e) => {
                    self.log
                        .warn(format!("探测活跃锁状态失败：{}", e.message))
                        .await;
                }
            }
        }

        let mut custom_titles = BTreeMap::new();
        if let Some(ref aliases) = self.aliases {
            match aliases.list_all().await {
                Ok(entries) => {
                    for entry in entries {
                        custom_titles.insert(entry.session_id, entry.title);
                    }
                }
                Err(e) => {
                    self.log
                        .warn(format!("读取自定义标题失败：{}", e.message))
                        .await;
                }
            }
        }
        Ok(catalog_core::assemble_sessions(
            &raw_rows,
            &file_meta,
            &active_ids,
            &custom_titles,
        ))
    }

    async fn query_fts_ids(&self, raw_query: &str) -> Result<BTreeSet<String>, AppError> {
        let mut hits = BTreeSet::new();

        // 纯 ASCII 词优先走 FTS5 倒排索引
        if !catalog_core::contains_non_ascii(raw_query)
            && let Some(expr) = catalog_core::build_fts_match_expr(raw_query)
        {
            let rows = self
                .db
                .query(Statement::new(SELECT_FTS_IDS).bind(expr))
                .await?;
            for r in rows.rows {
                if let Some(id) = r.first().and_then(SqlValue::as_str) {
                    hits.insert(id.to_owned());
                }
            }
            if !hits.is_empty() {
                return Ok(hits);
            }
        }

        // 中文（unicode61 不切词）或 ASCII 词中子串走 conversations_fts 子串匹配
        if let Some((sql, params)) = catalog_core::build_fts_substring_query(raw_query) {
            let mut stmt = Statement::new(sql);
            for p in params {
                stmt = stmt.bind(p);
            }
            let rows = self.db.query(stmt).await?;
            for r in rows.rows {
                if let Some(id) = r.first().and_then(SqlValue::as_str) {
                    hits.insert(id.to_owned());
                }
            }
        }
        Ok(hits)
    }
}

#[async_trait]
impl Catalog for Service {
    async fn list(&self, query: CatalogQuery) -> Result<CatalogListResult, AppError> {
        let all = self.load_all().await?;
        let fts_hits = if query.full_text && !query.search.trim().is_empty() {
            match self.query_fts_ids(&query.search).await {
                Ok(hits) => Some(hits),
                Err(e) => {
                    self.log
                        .warn(format!("FTS5 检索失败，退回本地过滤：{}", e.message))
                        .await;
                    None
                }
            }
        } else {
            None
        };
        Ok(catalog_core::filter_top_level(
            &all,
            &query,
            fts_hits.as_ref(),
        ))
    }

    async fn list_children(&self, parent_id: String) -> Result<Vec<SessionSummary>, AppError> {
        let all = self.load_all().await?;
        Ok(all
            .into_iter()
            .filter(|s| s.parent_id.as_deref() == Some(parent_id.as_str()))
            .collect())
    }

    async fn get(&self, session_id: String) -> Result<Option<SessionSummary>, AppError> {
        let all = self.load_all().await?;
        Ok(all.into_iter().find(|s| s.id == session_id))
    }

    async fn list_empty(&self) -> Result<Vec<SessionSummary>, AppError> {
        let all = self.load_all().await?;
        Ok(all
            .into_iter()
            .filter(|s| s.parent_id.is_none() && s.nesting_depth == 0 && s.step_count == 0)
            .collect())
    }
}

/// 应用功能组件：`catalog`。
pub struct CatalogComponent;

impl Component for CatalogComponent {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "catalog",
            kind: Kind::Feature,
            summary: "聚合会话元数据、子会话关系、FTS5 检索、体积与活跃状态",
            provides: vec![CATALOG.id()],
            requires: vec![SQLITE_RO.id(), FILES.id(), LOG.id()],
            optional_requires: vec![ALIASES.id(), LOCK_PROBE.id()],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let _: NoConfig = config.parse()?;
        let db = host.resolve(&SQLITE_RO)?;
        let files = host.resolve(&FILES)?;
        let aliases = host.try_resolve(&ALIASES)?;
        let locks = host.try_resolve(&LOCK_PROBE)?;
        let log = Logger::new(host.resolve(&LOG)?, "catalog");
        host.provide(
            &CATALOG,
            Arc::new(Service {
                db,
                files,
                aliases,
                locks,
                log,
            }),
        )
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<NoConfig>()
    }
}

register_component!(CatalogComponent);

#[cfg(test)]
mod tests {
    use super::*;
    use files_contract::testing::MemoryFiles;
    use lock_probe_contract::testing::FakeLockProbe;
    use log_contract::testing::MemoryLog;
    use sqlite_ro_contract::{Rows, testing::FakeSqliteRo};

    #[tokio::test]
    async fn aggregates_db_files_locks_and_fts() {
        let db = FakeSqliteRo::default();
        db.on_sql(
            "from conversation_summaries",
            Ok(Rows {
                columns: vec![],
                rows: vec![
                    vec![
                        SqlValue::from("s1"),
                        SqlValue::from("排查网络问题"),
                        SqlValue::from(""),
                        SqlValue::from(12_i64),
                        SqlValue::from("2026-12-11 10:00:00+00:00"),
                        SqlValue::from(r#"["file:///home/user/code/net"]"#),
                        SqlValue::from(""),
                        SqlValue::from(""),
                        SqlValue::from(0_i64),
                    ],
                    vec![
                        SqlValue::from("sub1"),
                        SqlValue::from(""),
                        SqlValue::from(""),
                        SqlValue::from(5_i64),
                        SqlValue::from("2026-12-11 09:50:00+00:00"),
                        SqlValue::from(r#"["file:///home/user/code/net"]"#),
                        SqlValue::from("research"),
                        SqlValue::from("s1"),
                        SqlValue::from(1_i64),
                    ],
                ],
                affected: 0,
            }),
        );
        db.on_sql(
            "from conversations_fts",
            Ok(Rows {
                columns: vec!["conversation_id".to_owned()],
                rows: vec![vec![SqlValue::from("s1")]],
                affected: 0,
            }),
        );

        let files = MemoryFiles::default();
        files
            .write("conversations/s1.db".to_owned(), "123456".to_owned())
            .await
            .unwrap();
        files
            .write("conversations/sub1.db".to_owned(), "123".to_owned())
            .await
            .unwrap();

        let locks = FakeLockProbe::default();
        locks.mark_held("presence/s1.lock");

        let app = testkit::app()
            .with(db)
            .with(files)
            .with(locks)
            .with(MemoryLog::default())
            .with(CatalogComponent)
            .boot()
            .await
            .unwrap();

        let catalog = app.resolve(&CATALOG).unwrap();
        let listed = catalog
            .list(CatalogQuery {
                search: "tcpdump".to_owned(),
                full_text: true,
                ..CatalogQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(listed.sessions.len(), 1);
        assert_eq!(listed.sessions[0].id, "s1");
        assert!(listed.sessions[0].is_active);
        assert_eq!(listed.sessions[0].size_bytes, 6);
        assert_eq!(listed.sessions[0].subagent_count, 1);

        let children = catalog.list_children("s1".to_owned()).await.unwrap();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].agent_name, "research");

        app.stop().await;
    }
}
