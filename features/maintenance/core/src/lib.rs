//! 纯逻辑：校验会话 ID 合法性、构造 `agy conversations clean` 请求并解释执行输出。

use exec_contract::{CommandOutput, CommandRequest};
use kernel_api::AppError;

/// 校验会话 ID 白名单（仅允许字母、数字、`-`、`_`，且不能以 `-` 开头防参数注入）。
pub fn validate_session_id(id: &str) -> Result<(), AppError> {
    if id.is_empty() || id.starts_with('-') {
        return Err(AppError::validation(format!("非法的会话 ID：{id:?}")));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::validation(format!("非法的会话 ID：{id:?}")));
    }
    Ok(())
}

/// 构造 `agy conversations clean --yes <id...>` 命令请求。
pub fn build_clean_command(
    program: &str,
    ids: &[String],
    timeout_ms: u64,
) -> Result<CommandRequest, AppError> {
    if ids.is_empty() {
        return Err(AppError::validation("至少需要提供一个要删除的会话 ID"));
    }
    for id in ids {
        validate_session_id(id)?;
    }
    let mut argv = Vec::with_capacity(ids.len() + 4);
    argv.push(program.to_owned());
    argv.push("conversations".to_owned());
    argv.push("clean".to_owned());
    argv.push("--yes".to_owned());
    argv.extend(ids.iter().cloned());
    Ok(CommandRequest {
        argv,
        stdin: None,
        env: Vec::new(),
        timeout_ms,
    })
}

/// 解释 `agy conversations clean` 的执行结果。
pub fn check_clean_output(output: &CommandOutput) -> Result<(), AppError> {
    if output.code == Some(0) {
        return Ok(());
    }
    let detail = if !output.stderr.trim().is_empty() {
        output.stderr.trim()
    } else if !output.stdout.trim().is_empty() {
        output.stdout.trim()
    } else {
        "未返回错误详情"
    };
    Err(AppError::unavailable(format!(
        "删除命令失败（exit={:?}）：{detail}",
        output.code
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::ErrorKind;

    #[test]
    fn rejects_flag_injection_and_builds_clean_command() {
        assert_eq!(
            validate_session_id("--older-than").unwrap_err().kind,
            ErrorKind::Validation
        );
        assert_eq!(
            validate_session_id("../etc").unwrap_err().kind,
            ErrorKind::Validation
        );

        let req = build_clean_command("agy", &["abc-123".to_owned()], 15_000).unwrap();
        assert_eq!(
            req.argv,
            vec!["agy", "conversations", "clean", "--yes", "abc-123"]
        );
    }

    #[test]
    fn maps_nonzero_exit_to_unavailable() {
        let ok = CommandOutput {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        };
        assert!(check_clean_output(&ok).is_ok());

        let bad = CommandOutput {
            code: Some(1),
            stdout: String::new(),
            stderr: "permission denied".to_owned(),
        };
        let err = check_clean_output(&bad).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Unavailable);
        assert!(err.message.contains("permission denied"));
    }
}
