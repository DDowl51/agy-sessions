//! 契约：只读查询外部 SQLite 数据库。
//!
//! 复用 `sql-contract` 的语句与行数据类型，仅暴露只读查询能力；
//! 与本应用自有可读写存储天然隔离。

use kernel_api::{AppError, contract};
pub use sql_contract::{Rows, SqlValue, Statement};

contract! {
    /// 只读外部 SQLite 查询。
    pub trait SqliteRo as SQLITE_RO = service("sqlite-ro", 1) {
        /// 执行一条只读查询语句。写入语句返回 `unauthorized`，语法错误返回 `validation`。
        async fn query(&self, statement: Statement) -> Result<Rows, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 契约测试与内存假实现。

    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, PoisonError};

    use kernel_api::{
        AppError, Component, ConfigSection, ErrorKind, Host, Kind, Manifest, async_trait,
    };

    use super::{Rows, SQLITE_RO, SqlValue, SqliteRo, Statement};

    fn check(ok: bool, what: &str) -> Result<(), AppError> {
        if ok {
            Ok(())
        } else {
            Err(AppError::validation(format!("契约不满足：{what}")))
        }
    }

    /// 任何只读查询实现都应通过的契约测试。
    /// 调用方需先在目标库中准备好表 `items(id TEXT, score INTEGER)` 并写入 `("a", 10)`。
    pub async fn sqlite_ro_contract(db: Arc<dyn SqliteRo>) -> Result<(), AppError> {
        let rows = db
            .query(Statement::new("SELECT id, score FROM items WHERE id = ?1").bind("a"))
            .await?;
        check(
            rows.columns == vec!["id".to_owned(), "score".to_owned()],
            "返回列名正确",
        )?;
        check(rows.rows.len() == 1, "按参数查到 1 行")?;
        check(rows.rows[0][0].as_str() == Some("a"), "文本列值正确")?;
        check(rows.rows[0][1].as_i64() == Some(10), "整数列值正确")?;

        let write_err = db
            .query(Statement::new(
                "INSERT INTO items(id, score) VALUES ('b', 20)",
            ))
            .await;
        check(
            matches!(write_err, Err(ref e) if e.kind == ErrorKind::Unauthorized),
            "写入语句被拒绝且错误类型为 unauthorized",
        )?;

        let syntax_err = db.query(Statement::new("SELECT FROM ???")).await;
        check(
            matches!(syntax_err, Err(ref e) if e.kind == ErrorKind::Validation),
            "非法 SQL 返回 validation",
        )
    }

    struct Rule {
        needle: String,
        result: Result<Rows, AppError>,
    }

    #[derive(Default)]
    struct Inner {
        rules: Vec<Rule>,
        queue: VecDeque<Result<Rows, AppError>>,
        recorded: Vec<Statement>,
    }

    /// 假实现：按规则匹配或按队列返回结果，并记录收到的所有语句。
    #[derive(Clone, Default)]
    pub struct FakeSqliteRo(Arc<Mutex<Inner>>);

    impl FakeSqliteRo {
        /// 当 SQL 包含 `needle`（不区分大小写）时返回给定结果；后添加的优先匹配。
        pub fn on_sql(&self, needle: impl Into<String>, result: Result<Rows, AppError>) -> &Self {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .rules
                .push(Rule {
                    needle: needle.into().to_lowercase(),
                    result,
                });
            self
        }

        /// 按调用顺序依次返回结果。
        pub fn push(&self, result: Result<Rows, AppError>) -> &Self {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .queue
                .push_back(result);
            self
        }

        pub fn recorded(&self) -> Vec<Statement> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recorded
                .clone()
        }
    }

    fn is_write_sql(sql: &str) -> bool {
        let first = sql
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        matches!(
            first.as_str(),
            "INSERT" | "UPDATE" | "DELETE" | "REPLACE" | "CREATE" | "DROP" | "ALTER" | "VACUUM"
        )
    }

    #[async_trait]
    impl SqliteRo for FakeSqliteRo {
        async fn query(&self, statement: Statement) -> Result<Rows, AppError> {
            if is_write_sql(&statement.sql) {
                return Err(AppError::unauthorized("只读查询服务拒绝写入语句"));
            }
            if statement.sql.contains("???") {
                return Err(AppError::validation("非法 SQL 语法"));
            }
            let mut inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            inner.recorded.push(statement.clone());
            if let Some(res) = inner.queue.pop_front() {
                return res;
            }
            let lower = statement.sql.to_lowercase();
            for rule in inner.rules.iter().rev() {
                if lower.contains(&rule.needle) {
                    return rule.result.clone();
                }
            }
            Ok(Rows::default())
        }
    }

    impl Component for FakeSqliteRo {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "sqlite-ro-fake",
                kind: Kind::Service,
                summary: "测试用的内存只读 SQLite 服务",
                provides: vec![SQLITE_RO.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&SQLITE_RO, Arc::new(self.clone()))
        }
    }

    /// 构造带 `("a", 10)` 默认测试数据的假实现，便于自测契约。
    pub fn sample_fake() -> FakeSqliteRo {
        let fake = FakeSqliteRo::default();
        fake.on_sql(
            "from items",
            Ok(Rows {
                columns: vec!["id".to_owned(), "score".to_owned()],
                rows: vec![vec![SqlValue::from("a"), SqlValue::from(10_i64)]],
                affected: 0,
            }),
        );
        fake
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::testing::{sample_fake, sqlite_ro_contract};

    #[tokio::test]
    async fn fake_satisfies_contract() {
        let fake = Arc::new(sample_fake());
        sqlite_ro_contract(fake).await.unwrap();
    }
}
