#!/usr/bin/env bash
# 编译 release 版本并安装 agys 到 ~/.local/bin/agys（可通过 BIN_DIR 覆盖）。
# 可重复运行，升级时重新执行即可。
set -euo pipefail
cd "$(dirname "$0")/.."

bin_dir="${BIN_DIR:-$HOME/.local/bin}"

cargo build --locked --release -p agys
install -Dm755 target/release/agys "$bin_dir/agys"

if ! command -v agy >/dev/null 2>&1; then
    echo "提醒：PATH 中找不到 agy，浏览和预览不受影响，但恢复/删除会话需要 agy。" >&2
fi

cat <<MSG

已安装：$bin_dir/agys

快速开始：
    agys            # 浏览当前目录的 agy 历史会话
    agys --all      # 浏览全部目录的历史会话
    agys --help     # 查看全部选项

MSG
