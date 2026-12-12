//! 真实进程端到端测试（包含 CLI 参数校验与 Python PTY 伪终端全链路交互验证）。

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::fs::{self, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use rusqlite::Connection;

static BIN_LOCK: Mutex<()> = Mutex::new(());
static BIN_PATH: OnceLock<PathBuf> = OnceLock::new();

fn build_agys_bin() -> PathBuf {
    let _guard = BIN_LOCK.lock().unwrap();
    BIN_PATH
        .get_or_init(|| {
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
            let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let status = Command::new(&cargo)
                .args(["build", "-q", "--locked", "-p", "agys"])
                .current_dir(&workspace)
                .status()
                .expect("构建 agys 二进制");
            assert!(status.success(), "cargo build -p agys 失败");
            workspace.join("target/debug/agys")
        })
        .clone()
}

struct Fixture {
    _dir: tempfile::TempDir,
    agy_data: PathBuf,
    xdg_data: PathBuf,
    ws_alpha: PathBuf,
    ws_beta: PathBuf,
    fake_bin: PathBuf,
    handoff_log: PathBuf,
    _lock_holder: fs::File,
}

fn setup_fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let agy_data = dir.path().join("agy-data");
    let xdg_data = dir.path().join("xdg-data");
    let ws_alpha = dir.path().join("ws-alpha");
    let ws_beta = dir.path().join("ws-示例");
    let fake_bin = dir.path().join("fake-bin");
    let handoff_log = dir.path().join("fake-agy.log");

    for d in [
        &agy_data,
        &xdg_data,
        &ws_alpha,
        &ws_beta,
        &fake_bin,
        &agy_data.join("conversations"),
        &agy_data.join("presence"),
        &agy_data.join("brain/s-alpha/.system_generated/logs"),
        &agy_data.join("brain/s-beta/.system_generated/logs"),
        &agy_data.join("brain/sub-1/.system_generated/logs"),
    ] {
        fs::create_dir_all(d).unwrap();
    }

    // 构造假 agy 脚本：记录工作目录与全部参数
    let fake_agy = fake_bin.join("agy");
    let script = format!(
        "#!/bin/sh\nprintf 'PWD=%s\\nARGS=%s\\n' \"$PWD\" \"$*\" >> '{}'\nexit 0\n",
        handoff_log.display()
    );
    fs::write(&fake_agy, script).unwrap();
    fs::set_permissions(&fake_agy, fs::Permissions::from_mode(0o755)).unwrap();

    // 构造真实结构的 conversation_summaries.db（含 FTS5）
    let db_path = agy_data.join("conversation_summaries.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id text PRIMARY KEY,
            title text NOT NULL DEFAULT '',
            preview text NOT NULL DEFAULT '',
            step_count integer NOT NULL DEFAULT 0,
            last_modified_time datetime NOT NULL,
            workspace_uris text NOT NULL,
            status text NOT NULL DEFAULT '',
            source text NOT NULL DEFAULT '',
            project_id text NOT NULL DEFAULT '',
            agent_name text NOT NULL DEFAULT '',
            parent_conversation_id text NOT NULL DEFAULT '',
            nesting_depth integer NOT NULL DEFAULT 0
        );
        CREATE VIRTUAL TABLE conversations_fts USING fts5(
            conversation_id UNINDEXED,
            title,
            workspace,
            user_body,
            agent_body
        );",
    )
    .unwrap();

    let ws_alpha_uri = format!("[\"file://{}\"]", ws_alpha.display());
    // 演示 UTF-8 百分号编码的中文路径（示例 = %E7%A4%BA%E4%BE%8B）
    let ws_beta_encoded = format!(
        "[\"file://{}/ws-%E7%A4%BA%E4%BE%8B\"]",
        dir.path().display()
    );

    conn.execute(
        "INSERT INTO conversation_summaries VALUES (?1,?2,?3,?4,?5,?6,'CASCADE_RUN_STATUS_IDLE','','default',?7,?8,?9)",
        ("s-alpha", "排查定时任务故障", "", 42_i64, "2026-12-11 10:00:00+00:00", &ws_alpha_uri, "", "", 0_i64),
    ).unwrap();
    conn.execute(
        "INSERT INTO conversation_summaries VALUES (?1,?2,?3,?4,?5,?6,'CASCADE_RUN_STATUS_IDLE','','default',?7,?8,?9)",
        ("s-beta", "中文目录视频脚本", "", 18_i64, "2026-12-11 09:00:00+00:00", &ws_beta_encoded, "", "", 0_i64),
    ).unwrap();
    conn.execute(
        "INSERT INTO conversation_summaries VALUES (?1,?2,?3,?4,?5,?6,'CASCADE_RUN_STATUS_IDLE','','default',?7,?8,?9)",
        ("sub-1", "", "", 15_i64, "2026-12-11 09:50:00+00:00", &ws_alpha_uri, "research", "s-alpha", 1_i64),
    ).unwrap();
    conn.execute(
        "INSERT INTO conversation_summaries VALUES (?1,?2,?3,?4,?5,?6,'CASCADE_RUN_STATUS_IDLE','','default',?7,?8,?9)",
        ("empty-1", "", "", 0_i64, "0001-01-01 00:00:00+00:00", &ws_alpha_uri, "", "", 0_i64),
    ).unwrap();

    conn.execute(
        "INSERT INTO conversations_fts VALUES ('s-beta', '中文目录视频脚本', 'ws-示例', '请帮我优化旁白节奏', '已生成三段旁白方案')",
        [],
    ).unwrap();

    // 写入会话 .db 占位文件（体积统计）与 transcript.jsonl（预览）
    fs::write(agy_data.join("conversations/s-alpha.db"), vec![0u8; 4096]).unwrap();
    fs::write(agy_data.join("conversations/s-beta.db"), vec![0u8; 8192]).unwrap();
    fs::write(agy_data.join("conversations/sub-1.db"), vec![0u8; 2048]).unwrap();
    fs::write(agy_data.join("conversations/empty-1.db"), vec![0u8; 512]).unwrap();

    fs::write(
        agy_data.join("brain/s-alpha/.system_generated/logs/transcript.jsonl"),
        concat!(
            r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-11T10:00:00Z","content":"<USER_REQUEST>\n帮我看看为什么 cron 没跑\n</USER_REQUEST>"}"#,
            "\n",
            r#"{"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-11T10:00:05Z","content":"定时服务配置缺少执行权限。"}"#,
            "\n"
        ),
    )
    .unwrap();
    fs::write(
        agy_data.join("brain/sub-1/.system_generated/logs/transcript.jsonl"),
        r#"{"source":"SYSTEM","type":"SYSTEM_MESSAGE","created_at":"2026-12-11T09:50:00Z","content":"<SYSTEM_MESSAGE>检索系统日志</SYSTEM_MESSAGE>"}"#,
    )
    .unwrap();

    // 给 s-alpha 加上真实文件锁，验证 active 标记
    let lock_path = agy_data.join("presence/s-alpha.lock");
    fs::write(&lock_path, b"").unwrap();
    let lock_holder = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap();
    lock_holder.try_lock().unwrap();

    Fixture {
        _dir: dir,
        agy_data,
        xdg_data,
        ws_alpha,
        ws_beta,
        fake_bin,
        handoff_log,
        _lock_holder: lock_holder,
    }
}

#[test]
fn help_and_usage_errors_work_without_tty() {
    let bin = build_agys_bin();
    let help = Command::new(&bin).arg("--help").output().unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("用法：agys"));
    assert!(help.stderr.is_empty());

    let bad = Command::new(&bin).arg("--no-such-flag").output().unwrap();
    assert_eq!(bad.status.code(), Some(64));
    assert!(bad.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("不认识的参数"));
}

#[test]
fn non_tty_invocation_fails_cleanly_on_stderr() {
    let bin = build_agys_bin();
    let fx = setup_fixture();
    let out = Command::new(&bin)
        .env("AGY_DATA_DIR", &fx.agy_data)
        .env("XDG_DATA_HOME", &fx.xdg_data)
        .env("XDG_CONFIG_HOME", fx.xdg_data.join("cfg"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("交互式终端"));
}

#[test]
fn pty_end_to_end_browse_rename_clean_and_resume_handoff() {
    let bin = build_agys_bin();
    let fx = setup_fixture();

    let path_env = format!(
        "{}:{}",
        fx.fake_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    // 场景 1：在 ws_alpha 启动，默认仅显示 ws_alpha（隐藏子会话 sub-1 和空会话 empty-1），
    // 验证预览、改名持久化、清空会话、切全部目录、选中 ws_beta 回车自动切中文目录并执行 agy --resume s-beta
    let py = r#"
import fcntl, os, pty, re, select, struct, sys, termios, time

bin_path = sys.argv[1]
cwd_arg = sys.argv[2]

pid, master = pty.fork()
if pid == 0:
    os.execvp(bin_path, [bin_path, "--cwd", cwd_arg])

# 设置 120x30 伪终端尺寸并通知子进程，确保双栏预览展开
fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 120, 0, 0))

ansi_re = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]|\x1b\][^\x07]*\x07")
buf = []

def strip_ansi(text):
    return ansi_re.sub("", text)

def has(out, needle):
    return needle.replace(" ", "") in out.replace(" ", "")

def drain(wait_s=0.35):
    end = time.time() + wait_s
    while time.time() < end:
        r, _, _ = select.select([master], [], [], 0.05)
        if not r:
            continue
        try:
            chunk = os.read(master, 65536)
            if not chunk:
                break
            buf.append(chunk.decode("utf-8", errors="replace"))
        except OSError:
            break
    return strip_ansi("".join(buf))

def send(data, wait_s=0.30):
    os.write(master, data.encode("utf-8"))
    return drain(wait_s)

# 1. 首屏应看到 s-alpha 及其对话预览，且默认隐藏 (untitled) 子会话和空会话
out = drain(0.6)
assert has(out, "排查定时任务故障"), f"missing alpha title:\n{out[-1500:]}"
assert has(out, "帮我看看为什么 cron 没跑"), f"missing preview:\n{out[-1500:]}"
assert has(out, "[1 sub]"), f"missing subagent badge:\n{out[-1500:]}"

# 2. 按 s 下钻子会话，再按 Esc 返回
buf.clear()
out = send("s", 0.35)
assert has(out, "[research]"), f"missing subagent row:\n{out[-1500:]}"
buf.clear()
out = send("\x1b", 0.35)
assert has(out, "排查定时任务故障"), f"did not return from subview:\n{out[-1500:]}"

# 3. 按 r 重命名为 "自定义标题A" 并回车保存
buf.clear()
send("r", 0.25)
send("\x15", 0.15) # Ctrl+U 清空原内容
out = send("自定义标题A\r", 0.4)
assert has(out, "自定义标题A"), f"rename not reflected:\n{out[-1500:]}"

# 4. 按 C 批量清理空会话并按 y 确认
buf.clear()
out = send("C", 0.3)
assert has(out, "批量清理空会话"), f"missing clean confirm modal:\n{out[-1500:]}"
buf.clear()
out = send("y", 0.4)
assert has(out, "已清理 1 条空会话"), f"clean failed:\n{out[-1500:]}"

# 5. 按 a 切换到全部目录，按 f 切到 FTS 全文搜索，搜 "旁白" 命中 s-beta，回车恢复
send("a", 0.3)
send("f", 0.25)
buf.clear()
send("/旁白", 0.45)
out = drain(0.25)
assert has(out, "中文目录视频脚本"), f"FTS search did not hit s-beta:\n{out[-1500:]}"
buf.clear()
out_after_enter = send("\r", 0.5)

deadline = time.time() + 5.0
status = None
while time.time() < deadline:
    wpid, st = os.waitpid(pid, os.WNOHANG)
    if wpid == pid:
        status = st
        break
    out_after_enter += drain(0.1)
if status is None:
    os.kill(pid, 9)
    os.waitpid(pid, 0)
    os.close(master)
    raise AssertionError(f"agys did not exit after Enter; last screen:\n{out_after_enter[-2000:]}")
os.close(master)
code = os.waitstatus_to_exitcode(status)
assert code == 0, f"expected exit 0, got {code}; screen:\n{out_after_enter[-1500:]}"
"#;

    let status = Command::new("python3")
        .args(["-c", py])
        .arg(&bin)
        .arg(&fx.ws_alpha)
        .env("AGY_DATA_DIR", &fx.agy_data)
        .env("XDG_DATA_HOME", &fx.xdg_data)
        .env("XDG_CONFIG_HOME", fx.xdg_data.join("cfg"))
        .env("PATH", &path_env)
        .env("NO_COLOR", "1")
        .output()
        .expect("运行 python3 PTY 端到端测试");

    assert!(
        status.status.success(),
        "PTY 测试失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&status.stdout),
        String::from_utf8_lossy(&status.stderr)
    );

    // 验证 fake agy 收到了一次清理空会话调用 + 一次切到中文目录的恢复调用
    let log = fs::read_to_string(&fx.handoff_log).expect("fake agy 应写下调用日志");
    assert!(
        log.contains("ARGS=conversations clean --yes empty-1"),
        "未记录清理空会话调用：\n{log}"
    );
    assert!(
        log.contains(&format!("PWD={}", fx.ws_beta.display())),
        "未自动切换到解码后的中文工作目录：\n{log}"
    );
    assert!(
        log.contains("ARGS=--resume s-beta"),
        "未以 --resume s-beta 恢复：\n{log}"
    );

    // 验证自定义标题已持久化到侧车库 data.db
    let sidecar = Connection::open(fx.xdg_data.join("agys/data.db")).unwrap();
    let title: String = sidecar
        .query_row(
            "SELECT custom_title FROM aliases_titles WHERE conversation_id = 's-alpha'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(title, "自定义标题A");
}
