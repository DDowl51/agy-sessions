# 安装

## 前置条件

- Linux（支持 POSIX `flock` 与标准 TTY）
- stable Rust 工具链（支持 `edition = "2024"`，建议使用 `rustup` 最新稳定版）
- `agy` CLI（仅在恢复与删除会话时调用；只读浏览和预览不强制要求）
- `python3`（可选，仅运行 `./scripts/check.sh` 中的 PTY 端到端测试时需要）

## 从源码构建安装

本仓库通过相对路径依赖共享微内核库 [mk-kit](https://github.com/DDowl51/mk-kit)，需要将两个仓库放在同一父目录下：

```bash
git clone https://github.com/DDowl51/mk-kit.git mk-kit
git clone https://github.com/DDowl51/agy-sessions.git agy-sessions
cd agy-sessions
./scripts/install.sh
```

`scripts/install.sh` 会以 `--locked --release` 编译并将二进制安装到 `~/.local/bin/agys`。确保 `~/.local/bin` 在你的 `PATH` 中；如需安装到其他目录，可覆盖 `BIN_DIR`：

```bash
BIN_DIR=/usr/local/bin ./scripts/install.sh
```

## 环境变量与数据路径

| 变量 / 路径 | 默认值 | 说明 |
|---|---|---|
| `AGY_DATA_DIR` | `~/.gemini/antigravity-cli` | `agy` 数据目录（只读读取 `conversation_summaries.db`、`conversations/*.db`、`presence/*.lock`、`brain/*/transcript.jsonl`） |
| `AGYS_CONFIG` | `~/.config/agys/config.toml` | 配置文件路径（也可通过 `--config` 指定） |
| `$XDG_DATA_HOME/agys/data.db` | `~/.local/share/agys/data.db` | 本工具自有侧车数据库，仅存放自定义标题 |
| `NO_COLOR` | 未设置 | 设置后禁用终端彩色输出 |

## 卸载

```bash
rm -f ~/.local/bin/agys
# 如需一并删除配置与自定义标题侧车库：
rm -rf ~/.config/agys ~/.local/share/agys
```
