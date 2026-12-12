//! 契约：会话删除与空会话清理。

use kernel_api::{AppError, contract};
use serde::{Deserialize, Serialize};

/// 清理预览计划。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CleanPlan {
    pub ids: Vec<String>,
    pub total_size_bytes: u64,
}

/// 删除或清理结果。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeleteResult {
    pub deleted: usize,
    pub freed_bytes: u64,
}

contract! {
    /// 会话清理维护。
    pub trait Maintenance as MAINTENANCE = service("maintenance", 1) {
        /// 删除指定 ID 的会话（通过 `agy conversations clean --yes` 保证索引一致性）。
        async fn delete_sessions(&self, ids: Vec<String>) -> Result<DeleteResult, AppError>;

        /// 预览当前可清理的顶层空会话数量与体积。
        async fn plan_empty_cleanup(&self) -> Result<CleanPlan, AppError>;

        /// 执行空会话批量清理。
        async fn clean_empty(&self) -> Result<DeleteResult, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 假实现：供组件测试使用。

    use std::sync::{Arc, Mutex, PoisonError};

    use kernel_api::{AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait};

    use super::{CleanPlan, DeleteResult, MAINTENANCE, Maintenance};

    #[derive(Default)]
    struct State {
        deleted_ids: Vec<String>,
        empty_plan: CleanPlan,
    }

    #[derive(Clone, Default)]
    pub struct FakeMaintenance(Arc<Mutex<State>>);

    impl FakeMaintenance {
        pub fn set_empty_plan(&self, plan: CleanPlan) -> &Self {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .empty_plan = plan;
            self
        }

        pub fn deleted_ids(&self) -> Vec<String> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .deleted_ids
                .clone()
        }
    }

    #[async_trait]
    impl Maintenance for FakeMaintenance {
        async fn delete_sessions(&self, ids: Vec<String>) -> Result<DeleteResult, AppError> {
            let mut st = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let n = ids.len();
            st.deleted_ids.extend(ids);
            Ok(DeleteResult {
                deleted: n,
                freed_bytes: 0,
            })
        }

        async fn plan_empty_cleanup(&self) -> Result<CleanPlan, AppError> {
            Ok(self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .empty_plan
                .clone())
        }

        async fn clean_empty(&self) -> Result<DeleteResult, AppError> {
            let mut st = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let plan = std::mem::take(&mut st.empty_plan);
            let n = plan.ids.len();
            st.deleted_ids.extend(plan.ids);
            Ok(DeleteResult {
                deleted: n,
                freed_bytes: plan.total_size_bytes,
            })
        }
    }

    impl Component for FakeMaintenance {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "maintenance-fake",
                kind: Kind::Service,
                summary: "测试用的假会话清理服务",
                provides: vec![MAINTENANCE.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&MAINTENANCE, Arc::new(self.clone()))
        }
    }
}
