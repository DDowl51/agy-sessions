# 配置

本文档列出全部组件的配置项、默认值与说明。`tests/config-doc` 会在 `./scripts/check.sh` 中自动校验每个 TOML 块是否与代码里的默认值一致。

## 文件位置

- 按顺序查找：`$AGYS_CONFIG` → `$XDG_CONFIG_HOME/agys/config.toml` → `~/.config/agys/config.toml`，也可用 `--config <文件>` 覆盖。
- 文件可以不存在，全部键取下方默认值；只需填写需要改动的键。
- 每个组件均支持 `enabled = false` 单独停用；可选组件停用后界面会自动隐藏对应能力，不影响其余功能。

## kernel

```toml
[kernel]
queue_capacity = 1024
stop_timeout_secs = 5
```

| 键 | 说明 |
|---|---|
| `queue_capacity` | 内核事件队列容量 |
| `stop_timeout_secs` | 退出时等待各组件收尾的超时秒数 |

## 应用功能组件

### browser

交互式会话浏览器页面（登记 `picker.source`）。

```toml
[components.browser]
default_scope = "cwd"
fallback_all_when_empty = true
show_empty = false
# cwd = "/home/user/project"
```

| 键 | 说明 |
|---|---|
| `default_scope` | 启动默认目录范围：`"cwd"`（当前目录）或 `"all"`（全部目录）；命令行 `--all` 会覆盖此项 |
| `fallback_all_when_empty` | 当 `default_scope = "cwd"` 且当前目录无会话时，自动切到全部目录展示 |
| `show_empty` | 启动时是否展示 `step_count = 0` 的空会话 |
| `cwd` | 覆盖当前目录；留空时使用进程当前工作目录，命令行 `--cwd` 会覆盖此项 |

### catalog

聚合只读会话摘要、子会话、磁盘体积、活跃状态与 FTS5 检索。无配置项。

```toml
[components.catalog]
```

### preview

解析会话的 `transcript.jsonl`，提取清洗后的最近对话轮次。

```toml
[components.preview]
max_turns = 12
max_chars_per_message = 600
```

| 键 | 说明 |
|---|---|
| `max_turns` | 预览面板最多展示的最近对话轮次数 |
| `max_chars_per_message` | 单条消息展示的最大字符数，超出截断 |

### aliases

在自有侧车 SQLite 数据库中保存会话自定义标题。无配置项。

```toml
[components.aliases]
```

### launcher

校验会话原工作目录并生成 `agy --resume` 交接命令。

```toml
[components.launcher]
program = "agy"
extra_args = []
```

| 键 | 说明 |
|---|---|
| `program` | 恢复会话时调用的命令名或路径 |
| `extra_args` | 插入在 `--resume <id>` 之前的额外命令行参数 |

### maintenance

调用 `agy conversations clean` 删除指定会话或批量清理空会话。

```toml
[components.maintenance]
program = "agy"
timeout_ms = 15000
```

| 键 | 说明 |
|---|---|
| `program` | 执行清理命令的程序名或路径 |
| `timeout_ms` | 单次清理命令超时毫秒数 |

## 系统服务组件

### picker-tui-ratatui

双栏交互式终端选择器外壳。

```toml
[components.picker-tui-ratatui]
preview_min_width = 100
show_preview = true
```

| 键 | 说明 |
|---|---|
| `preview_min_width` | 终端宽度大于等于该列数时启用左右双栏，否则自动折叠为单栏 |
| `show_preview` | 启动时是否默认开启右侧预览面板（运行中可按 `p` 切换） |

### sqlite-ro

以只读模式查询外部 SQLite 文件（含 FTS5）。

```toml
[components.sqlite-ro]
# path = "~/.gemini/antigravity-cli/conversation_summaries.db"
busy_timeout_ms = 3000
```

| 键 | 说明 |
|---|---|
| `path` | 目标只读数据库路径；留空时由启动器设为 `$AGY_DATA_DIR/conversation_summaries.db`（默认 `~/.gemini/antigravity-cli/conversation_summaries.db`） |
| `busy_timeout_ms` | 数据库遇锁最大等待毫秒数 |

### lock-probe-flock

非阻塞探测文件锁占用状态。

```toml
[components.lock-probe-flock]
# root = "~/.gemini/antigravity-cli"
```

| 键 | 说明 |
|---|---|
| `root` | 探测根目录；留空时由启动器设为 `$AGY_DATA_DIR`（默认 `~/.gemini/antigravity-cli`） |

### interactive-exec-unix

校验目录并在前台接管 TTY 执行交互式命令。无配置项。

```toml
[components.interactive-exec-unix]
```

### files-std

读写根目录下的文件与文件列表。

```toml
[components.files-std]
# root = "~/.gemini/antigravity-cli"
```

| 键 | 说明 |
|---|---|
| `root` | 文件根目录；留空时由启动器设为 `$AGY_DATA_DIR`（默认 `~/.gemini/antigravity-cli`） |

### storage-sqlite

本工具自有的可读写侧车 SQLite 数据库（存放自定义标题等）。

```toml
[components.storage-sqlite]
# path = "~/.local/share/agys/data.db"
read_only = false
busy_timeout_ms = 5000
```

| 键 | 说明 |
|---|---|
| `path` | 数据库文件路径；留空时由启动器设为 `$XDG_DATA_HOME/agys/data.db` |
| `read_only` | 是否只读打开 |
| `busy_timeout_ms` | 遇锁最大等待毫秒数 |

### exec-tokio

运行短命外部命令并捕获输出。无配置项。

```toml
[components.exec-tokio]
```

### clock-system

系统时钟与本地时区偏移。无配置项。

```toml
[components.clock-system]
```

### log-stderr

结构化日志输出到 stderr。

```toml
[components.log-stderr]
level = "info"
```

| 键 | 说明 |
|---|---|
| `level` | 日志门槛：`debug`、`info`、`warn`、`error`（`agys` 启动器默认设为 `error` 以免干扰终端界面） |
