//! 契约：会话恢复命令构造与目录校验。

use interactive_exec_contract::InteractiveCommand;
use kernel_api::{AppError, contract};
use serde::{Deserialize, Serialize};

/// 准备恢复一个会话的请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeRequest {
    pub session_id: String,
    /// 会话原本记录的工作目录；为空时沿用当前目录。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_dir: Option<String>,
    /// 当 `workspace_dir` 已不存在时，是否允许回退到当前目录恢复。
    #[serde(default)]
    pub allow_fallback_cwd: bool,
}

/// 准备恢复的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResumePlan {
    /// 可直接交接终端执行。
    Ready { command: InteractiveCommand },
    /// 原工作目录已不存在，需要上层询问用户是否改在当前目录恢复。
    WorkspaceMissing {
        missing_dir: String,
        fallback_command: InteractiveCommand,
    },
}

contract! {
    /// 会话恢复准备。
    pub trait Launcher as LAUNCHER = service("launcher", 1) {
        async fn prepare_resume(&self, request: ResumeRequest) -> Result<ResumePlan, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 假实现：供组件测试使用。

    use std::sync::{Arc, Mutex, PoisonError};

    use interactive_exec_contract::InteractiveCommand;
    use kernel_api::{AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait};

    use super::{LAUNCHER, Launcher, ResumePlan, ResumeRequest};

    #[derive(Clone, Default)]
    pub struct FakeLauncher(Arc<Mutex<Option<String>>>);

    impl FakeLauncher {
        /// 标记某个目录不存在，以触发 `WorkspaceMissing` 分支。
        pub fn mark_missing_dir(&self, dir: impl Into<String>) -> &Self {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(dir.into());
            self
        }
    }

    #[async_trait]
    impl Launcher for FakeLauncher {
        async fn prepare_resume(&self, request: ResumeRequest) -> Result<ResumePlan, AppError> {
            let missing = self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let fallback = InteractiveCommand {
                program: "agy".to_owned(),
                args: vec!["--resume".to_owned(), request.session_id.clone()],
                cwd: None,
            };
            if let Some(ref ws) = request.workspace_dir
                && missing.as_deref() == Some(ws.as_str())
                && !request.allow_fallback_cwd
            {
                return Ok(ResumePlan::WorkspaceMissing {
                    missing_dir: ws.clone(),
                    fallback_command: fallback,
                });
            }
            let cwd = if request.allow_fallback_cwd && missing == request.workspace_dir {
                None
            } else {
                request.workspace_dir
            };
            Ok(ResumePlan::Ready {
                command: InteractiveCommand { cwd, ..fallback },
            })
        }
    }

    impl Component for FakeLauncher {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "launcher-fake",
                kind: Kind::Service,
                summary: "测试用的假会话恢复启动服务",
                provides: vec![LAUNCHER.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&LAUNCHER, Arc::new(self.clone()))
        }
    }
}
