//! 契约：在前台接管终端运行交互式外部命令。
//!
//! 区别于捕获输出的 `exec` 契约，本契约用于将当前 TTY 交给需要持续交互的外部程序，
//! 等待其退出并返回退出码。

use kernel_api::{AppError, contract};
use serde::{Deserialize, Serialize};

/// 前台交互命令描述。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InteractiveCommand {
    /// 可执行程序名或绝对路径，不经由 shell。
    pub program: String,
    /// 参数列表。
    #[serde(default)]
    pub args: Vec<String>,
    /// 目标工作目录；`None` 表示沿用当前工作目录。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

contract! {
    /// 前台交互式命令执行。
    pub trait InteractiveExec as INTERACTIVE_EXEC = service("interactive-exec", 1) {
        /// 检查给定路径是否为已存在的目录。
        async fn dir_exists(&self, path: String) -> Result<bool, AppError>;

        /// 切换到 `cwd`（如有）并在前台继承标准流运行命令，返回退出码。
        /// `program` 为空返回 `validation`；`cwd` 不存在返回 `not_found`；启动失败返回 `unavailable`。
        async fn run(&self, command: InteractiveCommand) -> Result<u8, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 契约测试与内存假实现。

    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex, PoisonError};

    use kernel_api::{
        AppError, Component, ConfigSection, ErrorKind, Host, Kind, Manifest, async_trait,
    };

    use super::{INTERACTIVE_EXEC, InteractiveCommand, InteractiveExec};

    fn check(ok: bool, what: &str) -> Result<(), AppError> {
        if ok {
            Ok(())
        } else {
            Err(AppError::validation(format!("契约不满足：{what}")))
        }
    }

    /// 契约测试：调用方传入一个存在的目录与一个不存在的目录。
    pub async fn interactive_exec_contract(
        exec: Arc<dyn InteractiveExec>,
        existing_dir: &str,
        missing_dir: &str,
    ) -> Result<(), AppError> {
        check(
            exec.dir_exists(existing_dir.to_owned()).await?,
            "存在的目录返回 true",
        )?;
        check(
            !exec.dir_exists(missing_dir.to_owned()).await?,
            "不存在的目录返回 false",
        )?;

        let code = exec
            .run(InteractiveCommand {
                program: "/bin/sh".to_owned(),
                args: vec!["-c".to_owned(), "exit 7".to_owned()],
                cwd: Some(existing_dir.to_owned()),
            })
            .await?;
        check(code == 7, "透传子进程退出码")?;

        let empty_prog = exec.run(InteractiveCommand::default()).await;
        check(
            matches!(empty_prog, Err(ref e) if e.kind == ErrorKind::Validation),
            "空程序名返回 validation",
        )?;

        let bad_dir = exec
            .run(InteractiveCommand {
                program: "/bin/sh".to_owned(),
                args: vec!["-c".to_owned(), "exit 0".to_owned()],
                cwd: Some(missing_dir.to_owned()),
            })
            .await;
        check(
            matches!(bad_dir, Err(ref e) if e.kind == ErrorKind::NotFound),
            "不存在的 cwd 返回 not_found",
        )?;

        let bad_prog = exec
            .run(InteractiveCommand {
                program: "/no/such/interactive-bin".to_owned(),
                args: vec![],
                cwd: None,
            })
            .await;
        check(
            matches!(bad_prog, Err(ref e) if e.kind == ErrorKind::Unavailable),
            "不存在的可执行文件返回 unavailable",
        )
    }

    #[derive(Default)]
    struct State {
        dirs: BTreeSet<String>,
        exit_code: u8,
        recorded: Vec<InteractiveCommand>,
    }

    /// 内存假实现：记录全部调用，不真正启动子进程。
    #[derive(Clone, Default)]
    pub struct FakeInteractiveExec(Arc<Mutex<State>>);

    impl FakeInteractiveExec {
        pub fn add_dir(&self, path: impl Into<String>) -> &Self {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .dirs
                .insert(path.into());
            self
        }

        pub fn set_exit_code(&self, code: u8) -> &Self {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .exit_code = code;
            self
        }

        pub fn recorded(&self) -> Vec<InteractiveCommand> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recorded
                .clone()
        }
    }

    #[async_trait]
    impl InteractiveExec for FakeInteractiveExec {
        async fn dir_exists(&self, path: String) -> Result<bool, AppError> {
            Ok(self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .dirs
                .contains(&path))
        }

        async fn run(&self, command: InteractiveCommand) -> Result<u8, AppError> {
            if command.program.trim().is_empty() {
                return Err(AppError::validation("program 不能为空"));
            }
            if command.program.starts_with("/no/such/") {
                return Err(AppError::unavailable("程序不存在"));
            }
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(ref cwd) = command.cwd
                && !state.dirs.contains(cwd)
            {
                return Err(AppError::not_found(format!("目录不存在：{cwd}")));
            }
            state.recorded.push(command);
            Ok(state.exit_code)
        }
    }

    impl Component for FakeInteractiveExec {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "interactive-exec-fake",
                kind: Kind::Service,
                summary: "测试用的内存交互式命令执行服务",
                provides: vec![INTERACTIVE_EXEC.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&INTERACTIVE_EXEC, Arc::new(self.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::testing::{FakeInteractiveExec, interactive_exec_contract};

    #[tokio::test]
    async fn fake_satisfies_contract() {
        let fake = FakeInteractiveExec::default();
        fake.add_dir("/tmp/ok").set_exit_code(7);
        interactive_exec_contract(Arc::new(fake), "/tmp/ok", "/tmp/missing")
            .await
            .unwrap();
    }
}
