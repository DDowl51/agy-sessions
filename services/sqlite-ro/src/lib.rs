//! 系统服务 `sqlite-ro`：以只读模式查询外部 SQLite 文件。
//!
//! 每次查询按只读标志打开并开启 `PRAGMA query_only = ON`，避免持有过期的 WAL 快照，
//! 并在执行前校验语句为只读，从驱动与协议两层拒绝任何写入操作。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait, register_component,
};
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde::{Deserialize, Serialize};
use sqlite_ro_contract::{Rows, SQLITE_RO, SqlValue, SqliteRo, Statement};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
struct Config {
    /// 目标 SQLite 数据库文件路径（支持 `~/` 展开），通常由启动器设置默认值。
    path: Option<String>,
    /// 遇锁时最大等待毫秒数。
    busy_timeout_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            path: None,
            busy_timeout_ms: 3000,
        }
    }
}

fn expand_path(raw: &str) -> Result<PathBuf, AppError> {
    if let Some(rest) = raw.strip_prefix("~/") {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| AppError::config("sqlite-ro.path 使用了 ~，但环境中没有 HOME"))?;
        Ok(PathBuf::from(home).join(rest))
    } else {
        Ok(PathBuf::from(raw))
    }
}

fn to_rusqlite(value: &SqlValue) -> rusqlite::types::Value {
    match value {
        SqlValue::Null => rusqlite::types::Value::Null,
        SqlValue::Integer(i) => rusqlite::types::Value::Integer(*i),
        SqlValue::Real(f) => rusqlite::types::Value::Real(*f),
        SqlValue::Text(s) => rusqlite::types::Value::Text(s.clone()),
        SqlValue::Blob(b) => rusqlite::types::Value::Blob(b.clone()),
    }
}

fn from_rusqlite(value: ValueRef<'_>) -> SqlValue {
    match value {
        ValueRef::Null => SqlValue::Null,
        ValueRef::Integer(i) => SqlValue::Integer(i),
        ValueRef::Real(f) => SqlValue::Real(f),
        ValueRef::Text(bytes) => SqlValue::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => SqlValue::Blob(bytes.to_vec()),
    }
}

fn map_sql_err(err: rusqlite::Error) -> AppError {
    match &err {
        rusqlite::Error::SqliteFailure(code, _) => match code.code {
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                AppError::temp_fail(format!("SQLite 忙：{err}"))
            }
            rusqlite::ErrorCode::ReadOnly => AppError::unauthorized(format!("SQLite 只读：{err}")),
            rusqlite::ErrorCode::CannotOpen => {
                AppError::not_found(format!("无法打开 SQLite 文件：{err}"))
            }
            _ => AppError::validation(format!("SQLite 查询失败：{err}")),
        },
        _ => AppError::validation(format!("SQLite 查询失败：{err}")),
    }
}

fn run_query(path: &Path, busy_timeout_ms: u64, statement: &Statement) -> Result<Rows, AppError> {
    if !path.exists() {
        return Err(AppError::not_found(format!(
            "SQLite 文件不存在：{}",
            path.display()
        )));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).map_err(map_sql_err)?;
    conn.busy_timeout(Duration::from_millis(busy_timeout_ms))
        .map_err(map_sql_err)?;
    conn.pragma_update(None, "query_only", "ON")
        .map_err(map_sql_err)?;

    let mut stmt = conn.prepare(&statement.sql).map_err(map_sql_err)?;
    if !stmt.readonly() {
        return Err(AppError::unauthorized("sqlite-ro 仅允许只读查询语句"));
    }

    let columns: Vec<String> = stmt.column_names().into_iter().map(str::to_owned).collect();
    let params: Vec<rusqlite::types::Value> = statement.params.iter().map(to_rusqlite).collect();
    let mut query_rows = stmt
        .query(rusqlite::params_from_iter(params.iter()))
        .map_err(map_sql_err)?;

    let mut rows = Vec::new();
    while let Some(row) = query_rows.next().map_err(map_sql_err)? {
        let mut cells = Vec::with_capacity(columns.len());
        for idx in 0..columns.len() {
            let val = row.get_ref(idx).map_err(map_sql_err)?;
            cells.push(from_rusqlite(val));
        }
        rows.push(cells);
    }

    Ok(Rows {
        columns,
        rows,
        affected: 0,
    })
}

struct Service {
    path: PathBuf,
    busy_timeout_ms: u64,
}

#[async_trait]
impl SqliteRo for Service {
    async fn query(&self, statement: Statement) -> Result<Rows, AppError> {
        let path = self.path.clone();
        let busy_timeout_ms = self.busy_timeout_ms;
        tokio::task::spawn_blocking(move || run_query(&path, busy_timeout_ms, &statement))
            .await
            .map_err(|e| AppError::unavailable(format!("查询任务异常退出：{e}")))?
    }
}

/// 系统服务组件：`sqlite-ro`。
pub struct SqliteRoComponent;

impl Component for SqliteRoComponent {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "sqlite-ro",
            kind: Kind::Service,
            summary: "以只读模式查询外部 SQLite 数据库（含 FTS5）",
            provides: vec![SQLITE_RO.id()],
            requires: vec![],
            optional_requires: vec![],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let cfg: Config = config.parse()?;
        let raw_path = cfg.path.ok_or_else(|| {
            AppError::config(
                "缺少数据库路径：请在 [components.sqlite-ro] 中配置 path（启动器通常会提供默认值）",
            )
        })?;
        let path = expand_path(&raw_path)?;
        host.provide(
            &SQLITE_RO,
            Arc::new(Service {
                path,
                busy_timeout_ms: cfg.busy_timeout_ms,
            }),
        )
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<Config>()
    }
}

register_component!(SqliteRoComponent);

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::ErrorKind;
    use sqlite_ro_contract::testing::sqlite_ro_contract;

    fn make_sample_db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("sample.db");
        let conn = Connection::open(&db).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.execute_batch(
            "CREATE TABLE items (id TEXT PRIMARY KEY, score INTEGER);
             INSERT INTO items (id, score) VALUES ('a', 10);
             CREATE VIRTUAL TABLE docs_fts USING fts5(doc_id UNINDEXED, body);
             INSERT INTO docs_fts (doc_id, body) VALUES ('d1', 'rust terminal picker');",
        )
        .unwrap();
        (dir, db)
    }

    #[tokio::test]
    async fn real_sqlite_ro_passes_contract_and_fts5() {
        let (_dir, db_path) = make_sample_db();
        let app = testkit::app()
            .with(SqliteRoComponent)
            .config(
                "sqlite-ro",
                serde_json::json!({ "path": db_path.to_string_lossy() }),
            )
            .unwrap()
            .boot()
            .await
            .unwrap();

        let svc = app.resolve(&SQLITE_RO).unwrap();
        sqlite_ro_contract(svc.clone()).await.unwrap();

        let fts = svc
            .query(
                Statement::new("SELECT doc_id FROM docs_fts WHERE docs_fts MATCH ?1")
                    .bind("picker"),
            )
            .await
            .unwrap();
        assert_eq!(fts.rows.len(), 1);
        assert_eq!(fts.rows[0][0].as_str(), Some("d1"));

        app.stop().await;
    }

    #[tokio::test]
    async fn missing_file_returns_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.db");
        let app = testkit::app()
            .with(SqliteRoComponent)
            .config(
                "sqlite-ro",
                serde_json::json!({ "path": missing.to_string_lossy() }),
            )
            .unwrap()
            .boot()
            .await
            .unwrap();
        let svc = app.resolve(&SQLITE_RO).unwrap();
        let err = svc.query(Statement::new("SELECT 1")).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound);
        app.stop().await;
    }
}
