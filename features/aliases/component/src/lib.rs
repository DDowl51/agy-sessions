//! 应用功能 `aliases`：在侧车数据库 `aliases_titles` 表中持久化会话自定义标题。

use std::sync::Arc;

use aliases_contracts::{ALIASES, Aliases, TitleEntry};
use clock_contract::{CLOCK, Clock};
use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, NoConfig, async_trait,
    register_component,
};
use log_contract::{LOG, Logger};
use sql_contract::{MIGRATIONS, SQL, Sql, SqlValue, Statement, StaticMigrations};

const MIGRATION_V1: &str = "\
CREATE TABLE aliases_titles (
    conversation_id TEXT PRIMARY KEY,
    custom_title TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;";

struct Service {
    sql: Arc<dyn Sql>,
    clock: Arc<dyn Clock>,
    log: Logger,
}

#[async_trait]
impl Aliases for Service {
    async fn list_all(&self) -> Result<Vec<TitleEntry>, AppError> {
        let rows = self
            .sql
            .query(Statement::new(
                "SELECT conversation_id, custom_title, updated_at FROM aliases_titles ORDER BY updated_at DESC",
            ))
            .await?;
        let mut out = Vec::with_capacity(rows.rows.len());
        for row in rows.rows {
            let Some(session_id) = row.first().and_then(SqlValue::as_str) else {
                continue;
            };
            let Some(title) = row.get(1).and_then(SqlValue::as_str) else {
                continue;
            };
            let updated_at = row.get(2).and_then(SqlValue::as_i64).unwrap_or(0);
            out.push(TitleEntry {
                session_id: session_id.to_owned(),
                title: title.to_owned(),
                updated_at,
            });
        }
        Ok(out)
    }

    async fn set(&self, session_id: String, title: String) -> Result<(), AppError> {
        if session_id.trim().is_empty() {
            return Err(AppError::validation("会话 ID 不能为空"));
        }
        let cleaned = title.trim();
        if cleaned.is_empty() {
            let _ = self.remove(session_id).await?;
            return Ok(());
        }
        let now = self.clock.now().await?.utc_ms;
        self.sql
            .execute(vec![
                Statement::new(
                    "INSERT INTO aliases_titles (conversation_id, custom_title, updated_at) \
                     VALUES (?1, ?2, ?3) \
                     ON CONFLICT(conversation_id) DO UPDATE SET \
                     custom_title = excluded.custom_title, updated_at = excluded.updated_at",
                )
                .bind(session_id.clone())
                .bind(cleaned)
                .bind(now),
            ])
            .await?;
        self.log
            .info(format!("更新会话 {session_id} 自定义标题为 {cleaned:?}"))
            .await;
        Ok(())
    }

    async fn remove(&self, session_id: String) -> Result<bool, AppError> {
        if session_id.trim().is_empty() {
            return Err(AppError::validation("会话 ID 不能为空"));
        }
        let res = self
            .sql
            .execute(vec![
                Statement::new("DELETE FROM aliases_titles WHERE conversation_id = ?1")
                    .bind(session_id),
            ])
            .await?;
        Ok(res.first().is_some_and(|r| r.affected > 0))
    }
}

/// 应用功能组件：`aliases`。
pub struct AliasesComponent;

impl Component for AliasesComponent {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "aliases",
            kind: Kind::Feature,
            summary: "在自有侧车 SQLite 库中存取会话自定义标题",
            provides: vec![ALIASES.id()],
            requires: vec![SQL.id(), MIGRATIONS.id(), CLOCK.id(), LOG.id()],
            optional_requires: vec![],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let _: NoConfig = config.parse()?;
        host.contribute(
            &MIGRATIONS,
            Arc::new(StaticMigrations::new(
                "aliases",
                &[("init_titles", MIGRATION_V1)],
            )),
        )?;
        let sql = host.resolve(&SQL)?;
        let clock = host.resolve(&CLOCK)?;
        let log = Logger::new(host.resolve(&LOG)?, "aliases");
        host.provide(&ALIASES, Arc::new(Service { sql, clock, log }))
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<NoConfig>()
    }
}

register_component!(AliasesComponent);

#[cfg(test)]
mod tests {
    use super::*;
    use clock_contract::testing::FakeClock;
    use log_contract::testing::MemoryLog;
    use storage_sqlite::StorageSqlite;

    #[tokio::test]
    async fn persists_updates_and_clears_custom_titles() {
        let app = testkit::app()
            .with(StorageSqlite)
            .with(FakeClock::at(1_700_000_000_000, 480))
            .with(MemoryLog::default())
            .with(AliasesComponent)
            .config("storage-sqlite", serde_json::json!({ "path": ":memory:" }))
            .unwrap()
            .boot()
            .await
            .unwrap();

        let aliases = app.resolve(&ALIASES).unwrap();
        assert!(aliases.list_all().await.unwrap().is_empty());

        aliases
            .set("s1".to_owned(), "  排查启动问题  ".to_owned())
            .await
            .unwrap();
        let list = aliases.list_all().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "排查启动问题");

        // 留空即恢复原生标题
        aliases
            .set("s1".to_owned(), "   ".to_owned())
            .await
            .unwrap();
        assert!(aliases.list_all().await.unwrap().is_empty());

        app.stop().await;
    }
}
