//! 纯逻辑：构造会话恢复命令与工作目录缺失回退决策。

use interactive_exec_contract::InteractiveCommand;
use launcher_contracts::{ResumePlan, ResumeRequest};

/// 构造 `agy --resume <id>` 命令（保留配置中的额外参数）。
pub fn build_command(
    program: &str,
    extra_args: &[String],
    session_id: &str,
    cwd: Option<String>,
) -> InteractiveCommand {
    let mut args = Vec::with_capacity(extra_args.len() + 2);
    args.extend(extra_args.iter().cloned());
    args.push("--resume".to_owned());
    args.push(session_id.to_owned());
    InteractiveCommand {
        program: program.to_owned(),
        args,
        cwd,
    }
}

/// 根据目录存在性探测结果决定直接恢复还是提示目录缺失。
pub fn decide_plan(
    program: &str,
    extra_args: &[String],
    request: &ResumeRequest,
    workspace_exists: bool,
) -> ResumePlan {
    match &request.workspace_dir {
        Some(dir) if !dir.trim().is_empty() => {
            if workspace_exists {
                ResumePlan::Ready {
                    command: build_command(
                        program,
                        extra_args,
                        &request.session_id,
                        Some(dir.clone()),
                    ),
                }
            } else {
                let fallback = build_command(program, extra_args, &request.session_id, None);
                if request.allow_fallback_cwd {
                    ResumePlan::Ready { command: fallback }
                } else {
                    ResumePlan::WorkspaceMissing {
                        missing_dir: dir.clone(),
                        fallback_command: fallback,
                    }
                }
            }
        }
        _ => ResumePlan::Ready {
            command: build_command(program, extra_args, &request.session_id, None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_ready_plan_when_workspace_exists() {
        let req = ResumeRequest {
            session_id: "abc".to_owned(),
            workspace_dir: Some("/home/user/code/app".to_owned()),
            allow_fallback_cwd: false,
        };
        let plan = decide_plan("agy", &["--sandbox".to_owned()], &req, true);
        assert_eq!(
            plan,
            ResumePlan::Ready {
                command: InteractiveCommand {
                    program: "agy".to_owned(),
                    args: vec![
                        "--sandbox".to_owned(),
                        "--resume".to_owned(),
                        "abc".to_owned()
                    ],
                    cwd: Some("/home/user/code/app".to_owned()),
                }
            }
        );
    }

    #[test]
    fn prompts_or_falls_back_when_workspace_missing() {
        let mut req = ResumeRequest {
            session_id: "abc".to_owned(),
            workspace_dir: Some("/gone".to_owned()),
            allow_fallback_cwd: false,
        };
        let plan = decide_plan("agy", &[], &req, false);
        assert!(
            matches!(plan, ResumePlan::WorkspaceMissing { missing_dir, .. } if missing_dir == "/gone")
        );

        req.allow_fallback_cwd = true;
        let plan = decide_plan("agy", &[], &req, false);
        assert!(matches!(plan, ResumePlan::Ready { command } if command.cwd.is_none()));
    }
}
