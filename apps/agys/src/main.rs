//! 启动器 `agys`：装配组件后把终端交给 `picker-tui`，退出时优雅停机并映射退出码。

use std::path::PathBuf;
use std::process::ExitCode;

use boot::App;
use cli_contract::{EXIT_USAGE, exit_code};
use kernel_api::AppError;
use picker_tui_contract::PICKER_TUI;
use serde_json::Value;

include!(concat!(env!("OUT_DIR"), "/components.rs"));

const NAME: &str = "agys";

const USAGE: &str = "\
用法：agys [--all] [--cwd <目录>] [--config <文件>] [--trace]

在终端中浏览、搜索、预览与管理 agy 历史会话，回车后自动切换到原工作目录并恢复。

  --all            默认展示全部目录的会话（默认仅当前目录，无会话时自动回退全部）
  --cwd <目录>     指定作为当前目录的路径
  --config <文件>  指定配置文件路径（默认 ~/.config/agys/config.toml）
  --trace          把组件调用记录按行输出到 stderr（配合 2>trace.log 使用）
  -h, --help       显示本帮助
";

struct LaunchOpts {
    all: bool,
    cwd: Option<String>,
}

fn parse_rest(rest: &[String]) -> Result<Option<LaunchOpts>, AppError> {
    let mut opts = LaunchOpts {
        all: false,
        cwd: None,
    };
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "-h" | "--help" => return Ok(None),
            "--all" => {
                opts.all = true;
                i += 1;
            }
            "--cwd" => {
                let val = rest
                    .get(i + 1)
                    .ok_or_else(|| AppError::validation("--cwd 需要一个目录参数"))?;
                opts.cwd = Some(val.clone());
                i += 2;
            }
            other => {
                return Err(AppError::validation(format!(
                    "不认识的参数 {other:?}。用 --help 查看用法"
                )));
            }
        }
    }
    Ok(Some(opts))
}

fn agy_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AGY_DATA_DIR") {
        return PathBuf::from(dir);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".gemini")
        .join("antigravity-cli")
}

async fn run(app: &App, opts: &LaunchOpts) -> Result<u8, AppError> {
    let agy_dir = agy_data_dir();
    let summaries_db = agy_dir.join("conversation_summaries.db");
    let sidecar_db = boot::data_dir(NAME).join("data.db");

    let running = boot::start(app, |settings| {
        // 全屏 TUI 下默认仅输出 error 日志，避免普通日志写乱画面
        settings.set_default("log-stderr", "level", Value::String("error".to_owned()));
        settings.set_default(
            "sqlite-ro",
            "path",
            Value::String(summaries_db.to_string_lossy().into_owned()),
        );
        settings.set_default(
            "files-std",
            "root",
            Value::String(agy_dir.to_string_lossy().into_owned()),
        );
        settings.set_default(
            "lock-probe-flock",
            "root",
            Value::String(agy_dir.to_string_lossy().into_owned()),
        );
        settings.set_default(
            "storage-sqlite",
            "path",
            Value::String(sidecar_db.to_string_lossy().into_owned()),
        );
        if opts.all {
            settings.set("browser", "default_scope", Value::String("all".to_owned()));
        }
        if let Some(ref cwd) = opts.cwd {
            settings.set("browser", "cwd", Value::String(cwd.clone()));
        }
    })
    .await?;

    let code = match running.resolve(&PICKER_TUI) {
        Ok(tui) => tui.run().await,
        Err(e) => Err(e),
    };
    running.stop().await;
    code
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flags = match boot::launcher_flags(&args) {
        Ok(f) => f,
        Err(e) => {
            boot::report(NAME, &e);
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let opts = match parse_rest(&flags.rest) {
        Ok(Some(o)) => o,
        Ok(None) => {
            boot::say(USAGE);
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            boot::report(NAME, &e);
            return ExitCode::from(EXIT_USAGE);
        }
    };

    let app = App {
        name: NAME,
        config_dir: NAME,
        known_components: KNOWN_COMPONENTS,
        config: flags.config,
        trace: flags.trace,
        export: &[],
        connect: false,
    };

    match boot::block_on(run(&app, &opts)) {
        Ok(Ok(code)) => ExitCode::from(code),
        Ok(Err(e)) | Err(e) => {
            boot::report(NAME, &e);
            ExitCode::from(exit_code(e.kind))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_linked_component_is_registered() {
        let registered: Vec<&str> = kernel_api::registered_components()
            .iter()
            .map(|c| c.manifest().id)
            .collect();
        assert_eq!(registered, LINKED_COMPONENTS);
        assert_eq!(
            LINKED_COMPONENTS,
            [
                "aliases",
                "browser",
                "catalog",
                "clock-system",
                "exec-tokio",
                "files-std",
                "interactive-exec-unix",
                "launcher",
                "lock-probe-flock",
                "log-stderr",
                "maintenance",
                "picker-tui-ratatui",
                "preview",
                "sqlite-ro",
                "storage-sqlite",
            ]
        );
    }
}
