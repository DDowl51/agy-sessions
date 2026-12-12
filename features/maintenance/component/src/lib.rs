//! 应用功能 `maintenance`：通过 `agy conversations clean` 删除会话并同步清理侧车标题。

use std::sync::Arc;

use aliases_contracts::{ALIASES, Aliases};
use catalog_contracts::{CATALOG, Catalog};
use exec_contract::{EXEC, Exec};
use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait, register_component,
};
use log_contract::{LOG, Logger};
use maintenance_contracts::{CleanPlan, DeleteResult, MAINTENANCE, Maintenance};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
struct Config {
    /// 清理会话时调用的可执行程序名。
    program: String,
    /// 单次清理命令超时毫秒数。
    timeout_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            program: "agy".to_owned(),
            timeout_ms: 15_000,
        }
    }
}

struct Service {
    exec: Arc<dyn Exec>,
    catalog: Arc<dyn Catalog>,
    aliases: Option<Arc<dyn Aliases>>,
    log: Logger,
    program: String,
    timeout_ms: u64,
}

#[async_trait]
impl Maintenance for Service {
    async fn delete_sessions(&self, ids: Vec<String>) -> Result<DeleteResult, AppError> {
        let req = maintenance_core::build_clean_command(&self.program, &ids, self.timeout_ms)?;
        let mut estimated_bytes = 0u64;
        for id in &ids {
            if let Ok(Some(s)) = self.catalog.get(id.clone()).await {
                estimated_bytes = estimated_bytes.saturating_add(s.size_bytes);
            }
        }
        let out = self.exec.run(req).await?;
        maintenance_core::check_clean_output(&out)?;

        if let Some(ref aliases) = self.aliases {
            for id in &ids {
                let _ = aliases.remove(id.clone()).await;
            }
        }
        self.log
            .info(format!("已清理 {} 条会话 ({estimated_bytes} B)", ids.len()))
            .await;
        Ok(DeleteResult {
            deleted: ids.len(),
            freed_bytes: estimated_bytes,
        })
    }

    async fn plan_empty_cleanup(&self) -> Result<CleanPlan, AppError> {
        let empties = self.catalog.list_empty().await?;
        let total_size_bytes = empties.iter().map(|s| s.size_bytes).sum();
        let ids = empties.into_iter().map(|s| s.id).collect();
        Ok(CleanPlan {
            ids,
            total_size_bytes,
        })
    }

    async fn clean_empty(&self) -> Result<DeleteResult, AppError> {
        let plan = self.plan_empty_cleanup().await?;
        if plan.ids.is_empty() {
            return Ok(DeleteResult::default());
        }
        self.delete_sessions(plan.ids).await
    }
}

/// 应用功能组件：`maintenance`。
pub struct MaintenanceComponent;

impl Component for MaintenanceComponent {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "maintenance",
            kind: Kind::Feature,
            summary: "调用 agy conversations clean 安全删除指定会话或清理空会话",
            provides: vec![MAINTENANCE.id()],
            requires: vec![EXEC.id(), CATALOG.id(), LOG.id()],
            optional_requires: vec![ALIASES.id()],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let cfg: Config = config.parse()?;
        if cfg.program.trim().is_empty() {
            return Err(AppError::config("maintenance.program 不能为空"));
        }
        let exec = host.resolve(&EXEC)?;
        let catalog = host.resolve(&CATALOG)?;
        let aliases = host.try_resolve(&ALIASES)?;
        let log = Logger::new(host.resolve(&LOG)?, "maintenance");
        host.provide(
            &MAINTENANCE,
            Arc::new(Service {
                exec,
                catalog,
                aliases,
                log,
                program: cfg.program,
                timeout_ms: cfg.timeout_ms,
            }),
        )
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<Config>()
    }
}

register_component!(MaintenanceComponent);

#[cfg(test)]
mod tests {
    use super::*;
    use aliases_contracts::testing::FakeAliases;
    use catalog_contracts::{SessionSummary, testing::FakeCatalog};
    use exec_contract::testing::FakeExec;
    use log_contract::testing::MemoryLog;

    fn empty_session(id: &str, sz: u64) -> SessionSummary {
        SessionSummary {
            id: id.to_owned(),
            display_title: "(untitled)".to_owned(),
            native_title: "(untitled)".to_owned(),
            custom_title: None,
            workspace_dir: Some("/home/user".to_owned()),
            workspace_dirs: vec!["/home/user".to_owned()],
            modified_ms: 0,
            step_count: 0,
            size_bytes: sz,
            is_active: false,
            parent_id: None,
            nesting_depth: 0,
            agent_name: String::new(),
            subagent_count: 0,
            subagent_size_bytes: 0,
        }
    }

    #[tokio::test]
    async fn cleans_empty_sessions_and_removes_aliases() {
        let exec = FakeExec::new([FakeExec::ok("removed")]);
        let catalog = FakeCatalog::default();
        catalog.set_sessions(vec![empty_session("e1", 4096)]);
        let aliases = FakeAliases::default();
        aliases
            .set("e1".to_owned(), "临时".to_owned())
            .await
            .unwrap();

        let app = testkit::app()
            .with(exec.clone())
            .with(catalog)
            .with(aliases.clone())
            .with(MemoryLog::default())
            .with(MaintenanceComponent)
            .boot()
            .await
            .unwrap();

        let maint = app.resolve(&MAINTENANCE).unwrap();
        let plan = maint.plan_empty_cleanup().await.unwrap();
        assert_eq!(plan.ids, vec!["e1"]);
        assert_eq!(plan.total_size_bytes, 4096);

        let res = maint.clean_empty().await.unwrap();
        assert_eq!(res.deleted, 1);
        assert_eq!(res.freed_bytes, 4096);
        assert!(aliases.list_all().await.unwrap().is_empty());

        let calls = exec.seen();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].argv,
            vec!["agy", "conversations", "clean", "--yes", "e1"]
        );

        app.stop().await;
    }
}
