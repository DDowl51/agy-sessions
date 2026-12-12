//! 系统服务 `interactive-exec-unix`：前台继承 TTY 运行交互式外部命令。

use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use interactive_exec_contract::{INTERACTIVE_EXEC, InteractiveCommand, InteractiveExec};
use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, NoConfig, async_trait,
    register_component,
};

fn expand_path(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(raw)
}

fn exit_status_to_u8(status: std::process::ExitStatus) -> u8 {
    if let Some(code) = status.code() {
        return u8::try_from(code).unwrap_or(1);
    }
    if let Some(sig) = status.signal() {
        return u8::try_from(128 + sig).unwrap_or(1);
    }
    1
}

struct Service;

#[async_trait]
impl InteractiveExec for Service {
    async fn dir_exists(&self, path: String) -> Result<bool, AppError> {
        let p = expand_path(&path);
        tokio::task::spawn_blocking(move || p.is_dir())
            .await
            .map_err(|e| AppError::unavailable(format!("目录检查任务异常退出：{e}")))
    }

    async fn run(&self, command: InteractiveCommand) -> Result<u8, AppError> {
        if command.program.trim().is_empty() {
            return Err(AppError::validation("interactive-exec 的 program 不能为空"));
        }
        let cwd = command.cwd.as_deref().map(expand_path);
        tokio::task::spawn_blocking(move || {
            if let Some(ref dir) = cwd
                && !dir.is_dir()
            {
                return Err(AppError::not_found(format!(
                    "目标工作目录不存在：{}",
                    dir.display()
                )));
            }
            let mut cmd = Command::new(&command.program);
            cmd.args(&command.args)
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit());
            if let Some(ref dir) = cwd {
                cmd.current_dir(dir);
            }
            let status = cmd.status().map_err(|e| {
                AppError::unavailable(format!("启动外部命令 `{}` 失败：{e}", command.program))
            })?;
            Ok(exit_status_to_u8(status))
        })
        .await
        .map_err(|e| AppError::unavailable(format!("执行外部命令任务异常退出：{e}")))?
    }
}

/// 系统服务组件：`interactive-exec-unix`。
pub struct InteractiveExecUnix;

impl Component for InteractiveExecUnix {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "interactive-exec-unix",
            kind: Kind::Service,
            summary: "校验工作目录并在前台接管终端运行交互式外部命令",
            provides: vec![INTERACTIVE_EXEC.id()],
            requires: vec![],
            optional_requires: vec![],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let _: NoConfig = config.parse()?;
        host.provide(&INTERACTIVE_EXEC, Arc::new(Service))
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<NoConfig>()
    }
}

register_component!(InteractiveExecUnix);

#[cfg(test)]
mod tests {
    use super::*;
    use interactive_exec_contract::testing::interactive_exec_contract;

    #[tokio::test]
    async fn real_unix_exec_passes_contract() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().to_string_lossy().into_owned();
        let missing = dir
            .path()
            .join("missing-dir")
            .to_string_lossy()
            .into_owned();

        let app = testkit::app()
            .with(InteractiveExecUnix)
            .boot()
            .await
            .unwrap();
        let svc = app.resolve(&INTERACTIVE_EXEC).unwrap();
        interactive_exec_contract(svc, &existing, &missing)
            .await
            .unwrap();
        app.stop().await;
    }
}
