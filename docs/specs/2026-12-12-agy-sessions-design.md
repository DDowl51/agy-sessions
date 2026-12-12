# agy-sessions 设计

- 日期：2026-12-12
- 状态：已确认

## 1. 背景和目标

`agy conversations list` 仅输出纯文本表格，默认按体积排序，且未过滤 subagent 子会话和空会话，导致大量 `(untitled)` 混在顶层会话中；同时 `agy --resume` 必须提供会话 ID，不支持交互式选择。

目标：

1. 提供独立命令 `agys`，打开类似 `claude --resume` 手感的交互式 TUI，默认过滤 subagent 子会话与空会话、按修改时间倒序展示当前目录的会话（当前目录无会话时自动切到全部目录）。
2. 支持实时模糊过滤、FTS5 全文搜索、双栏对话预览、下钻查看子会话、自定义重命名、安全删除/清理以及选中后自动切到原 `workspace` 目录并启动 `agy --resume <id>`。
3. 严守微内核架构规范，组件边界按完整范围划分，业务与基础设施解耦，核心逻辑可脱离终端和文件系统测试。

### 不做的事

- 不直接写入或修改 `agy` 自己的 `conversation_summaries.db` 与 `conversations/*.db`。
- 不包装或接管 `agy` 命令本身。
- 不做常驻后台进程（daemon）。
- 不修改共享仓库 `../mk-kit` 的现有契约与实现（本仓库新增的通用系统服务先留在本地，待第二个项目复用时再迁移）。

## 2. 档位和配套

| | 选择 | 理由 |
|---|---|---|
| 档位 | 中等 | 规划为完整会话管理器，包含浏览、预览、FTS5 检索、子会话查看、改标题、删除清理等多个应用功能，后续持续演进并预留 CLI 入口，满足中等档条件。 |
| 配套 | 数据应用、命令行 | 本工具自有侧车 SQLite 库用于保存自定义标题（数据应用）；命令行/TUI 入口并预留纯文本子命令（命令行）。 |

预计什么情况下升档：当需要运行第三方或其他语言编写的外部扩展，或需要将重型组件隔离到独立进程时，升到复杂档。

用到的例外（共享数据面 / 界面插槽）：无。所有契约和扩展点均只传递可序列化的纯数据。

## 3. 架构

### 3.1 技术选型

| 方面 | 选型 |
|---|---|
| 语言 / 运行时 | Rust (edition 2024) + Tokio |
| 仓库 | Cargo workspace，复用 `../mk-kit` 的 kernel、boot、boot-build、config-doc、testkit |
| 测试 | 单元测试（core 纯逻辑）、契约测试、组件集成测试（testkit）、架构规则测试（arch）、配置文档核对（config-doc）、PTY 端到端测试 |
| 规范 | `unsafe_code = "forbid"`、`unwrap_used`/`expect_used`/`print_stdout`/`print_stderr` deny、rustfmt + clippy `-D warnings` |

### 3.2 仓库结构

```text
agy-sessions/
  Cargo.toml
  clippy.toml
  rustfmt.toml
  scripts/check.sh
  docs/
    specs/2026-12-12-agy-sessions-design.md
    plans/2026-12-12-agy-sessions-plan.md
    plans/PROGRESS.md
    configuration.md
  contracts/
    sqlite-ro/
    lock-probe/
    interactive-exec/
    picker-tui/
  services/
    sqlite-ro/
    lock-probe-flock/
    interactive-exec-unix/
    picker-tui-ratatui/
  features/
    aliases/{contracts,component}
    preview/{contracts,core,component}
    catalog/{contracts,core,component}
    launcher/{contracts,core,component}
    maintenance/{contracts,core,component}
    browser/{core,component}
  apps/
    agys/
  tests/
    arch/
    config-doc/
    e2e/
```

### 3.3 组件清单（按最终完整范围）

系统服务（全部不含业务名词，不依赖应用功能）：

| 组件 | 一句话职责 | 提供的契约 | 需要的契约 | 第一个实现用什么 | v1 做不做 |
|---|---|---|---|---|---|
| `clock-system` | 提供当前时刻与本地时区偏移 | `clock` | 无 | 复用 `mk-kit` | 做 |
| `log-stderr` | 按级别把结构化日志写到 stderr | `log` | 无 | 复用 `mk-kit` | 做 |
| `files-std` | 在根目录内读写和列举文本/文件信息 | `files` | 无 | 复用 `mk-kit` | 做 |
| `exec-tokio` | 运行短命外部命令并捕获输出与退出码 | `exec` | 无 | 复用 `mk-kit` | 做 |
| `storage-sqlite` | 读写本工具自有侧车 SQLite 数据库并执行迁移 | `sql`、`sql.migrations` | 无 | 复用 `mk-kit` | 做 |
| `sqlite-ro` | 以只读模式查询外部 SQLite 文件（含 FTS5） | `sqlite-ro` | 无 | `rusqlite` 只读打开 | 做 |
| `lock-probe-flock` | 非阻塞探测指定路径上的操作系统文件锁占用状态 | `lock-probe` | 无 | 标准库 `File::try_lock` | 做 |
| `interactive-exec-unix` | 校验工作目录并在前台接管 TTY 运行交互式外部命令 | `interactive-exec` | 无 | `std::process::Command` | 做 |
| `picker-tui-ratatui` | 渲染双栏交互式选择界面并在确认后交接终端 | `picker-tui`、`picker.source` | 可选 `interactive-exec`、`log` | `ratatui` 0.30 | 做 |
| `cli-clap` | 解析命令行参数并分发子命令 | `cli`、`cli.commands` | 无 | 复用 `mk-kit` | 不做（v2） |

应用功能：

| 组件 | 一句话职责 | 提供的契约 | 需要的契约 | 可选需要 | v1 做不做 |
|---|---|---|---|---|---|
| `aliases` | 在侧车库中存取会话自定义标题 | `aliases` | `sql`、`sql.migrations`、`clock`、`log` | 无 | 做 |
| `preview` | 解析 `transcript.jsonl` 提取对话元信息与最近轮次 | `preview` | `files`、`log` | 无 | 做 |
| `catalog` | 聚合会话元数据、子会话关系、FTS5 检索、体积与活跃状态 | `catalog` | `sqlite-ro`、`files`、`log` | `aliases`、`lock-probe` | 做 |
| `launcher` | 校验目标工作目录并构造恢复命令 | `launcher` | `interactive-exec`、`log` | 无 | 做 |
| `maintenance` | 调用 `agy conversations clean` 删除指定会话或清理空会话 | `maintenance` | `exec`、`catalog`、`log` | `aliases` | 做 |
| `browser` | 登记 `picker.source` 编排交互式会话浏览、搜索、预览与管理 | 无 | `picker.source`、`catalog`、`launcher`、`clock`、`log` | `preview`、`aliases`、`maintenance` | 做 |
| `cli-commands` | 登记 `cli.commands` 提供管道友好的文本/JSONL 会话管理子命令 | 无 | `cli.commands`、`catalog`、`log` | `aliases`、`maintenance` | 不做（v2） |

### 3.4 依赖图

```text
应用功能层：
  browser ──→ catalog, launcher, picker.source, clock, log
          ..→ preview, aliases, maintenance
  cli-commands(v2) ──→ catalog, cli.commands, log
                   ..→ aliases, maintenance
  maintenance ──→ catalog, exec, log
              ..→ aliases
  catalog ──→ sqlite-ro, files, log
          ..→ aliases, lock-probe
  preview ──→ files, log
  aliases ──→ sql, sql.migrations, clock, log
  launcher ──→ interactive-exec, log

系统服务层：
  picker-tui-ratatui ..→ interactive-exec, log
  其余系统服务互不依赖。
```

依赖严格有向无环，无需额外消环。扩展点 `picker.source`（由 `picker-tui-ratatui` 声明、`browser` 登记）使终端界面外壳完全不认识任何业务概念。

### 3.5 通信

| 提供方 | 使用方 | 原语 | 契约名 |
|---|---|---|---|
| `picker-tui-ratatui` | `apps/agys` | 请求/响应 | `picker-tui` (v1) |
| `browser` | `picker-tui-ratatui` | 扩展点 | `picker.source` (v1) |
| `interactive-exec-unix` | `picker-tui-ratatui`、`launcher` | 请求/响应 | `interactive-exec` (v1) |
| `sqlite-ro` | `catalog` | 请求/响应 | `sqlite-ro` (v1) |
| `lock-probe-flock` | `catalog` | 请求/响应 | `lock-probe` (v1) |
| `files-std` | `catalog`、`preview` | 请求/响应 | `files` (v1) |
| `exec-tokio` | `maintenance` | 请求/响应 | `exec` (v1) |
| `storage-sqlite` | `aliases` | 请求/响应 + 扩展点 | `sql` (v1)、`sql.migrations` (v1) |
| `aliases` | `catalog`、`maintenance`、`browser` | 请求/响应 | `aliases` (v1) |
| `catalog` | `maintenance`、`browser` | 请求/响应 | `catalog` (v1) |
| `preview` | `browser` | 请求/响应 | `preview` (v1) |
| `launcher` | `browser` | 请求/响应 | `launcher` (v1) |
| `maintenance` | `browser` | 请求/响应 | `maintenance` (v1) |

### 3.6 契约和可替换性

| 契约 | 现有实现 | 契约测试 | 独立成包？ |
|---|---|---|---|
| `sqlite-ro` | `sqlite-ro` + `FakeSqliteRo` | 有（`sqlite_ro_contract`） | 是（`contracts/sqlite-ro`） |
| `lock-probe` | `lock-probe-flock` + `FakeLockProbe` | 有（`lock_probe_contract`） | 是（`contracts/lock-probe`） |
| `interactive-exec` | `interactive-exec-unix` + `FakeInteractiveExec` | 有（`interactive_exec_contract`） | 是（`contracts/interactive-exec`） |
| `picker-tui` / `picker.source` | `picker-tui-ratatui` + `FakePickerTui` | 有（`picker_tui_contract`） | 是（`contracts/picker-tui`） |
| `aliases` | `aliases` + `FakeAliases` | 单元测试 + 组件测试 | 是（`features/aliases/contracts`） |
| `preview` | `preview` + `FakePreview` | 单元测试 + 组件测试 | 是（`features/preview/contracts`） |
| `catalog` | `catalog` + `FakeCatalog` | 单元测试 + 组件测试 | 是（`features/catalog/contracts`） |
| `launcher` | `launcher` + `FakeLauncher` | 单元测试 + 组件测试 | 是（`features/launcher/contracts`） |
| `maintenance` | `maintenance` + `FakeMaintenance` | 单元测试 + 组件测试 | 是（`features/maintenance/contracts`） |

### 3.7 配置

每个组件在 `~/.config/agys/config.toml` 中拥有独立的 `[components.<id>]` 段和 `enabled = true/false` 开关，全部键和默认值在 `docs/configuration.md` 中声明并由 `tests/config-doc` 强制核对。

策略全部放在配置中：
- `sqlite-ro`：`path`（默认 `~/.gemini/antigravity-cli/conversation_summaries.db`）、`busy_timeout_ms`（默认 3000）
- `files-std`：`root`（默认 `~/.gemini/antigravity-cli`）
- `storage-sqlite`：`path`（默认 `$XDG_DATA_HOME/agys/data.db`）
- `lock-probe-flock`：`root`（默认 `~/.gemini/antigravity-cli`）
- `picker-tui-ratatui`：`preview_min_width`（默认 100）、`show_preview`（默认 true）
- `preview`：`max_turns`（默认 12）、`max_chars_per_message`（默认 600）
- `launcher`：`program`（默认 `"agy"`）、`extra_args`（默认 `[]`）
- `maintenance`：`program`（默认 `"agy"`）、`timeout_ms`（默认 15000）
- `browser`：`default_scope`（`"cwd"` / `"all"`，默认 `"cwd"`）、`fallback_all_when_empty`（默认 true）、`show_empty`（默认 false）

### 3.8 kernel 和启动器

复用 `mk-kit` 的中等档 `kernel` 和 `boot`。

v1 仅有一个启动器 `apps/agys`（二进制名 `agys`）：
1. 解析 `--config`、`--trace`、`-h/--help`、`--all`（本次强制以全部目录启动）、`--cwd <dir>`（覆盖当前目录，便于测试与脚本调用）。
2. 通过 `boot::start` 设置各系统服务默认路径（`sqlite-ro.path`、`files-std.root`、`lock-probe-flock.root`、`storage-sqlite.path`、`log-stderr.level = "error"`）。
3. 解析 `PICKER_TUI` 并调用 `run().await`，结束后 `running.stop().await` 并按错误种类映射退出码。

## 4. 数据设计

### 4.1 外部只读数据源（`agy`）

- `~/.gemini/antigravity-cli/conversation_summaries.db`（只读查询）：
  - `conversation_summaries` 表：读取 `conversation_id`、`title`、`preview`、`step_count`、`last_modified_time`、`workspace_uris`、`status`、`agent_name`、`parent_conversation_id`、`nesting_depth`。
  - `conversations_fts` 虚拟表：FTS5 全文检索 `user_body`、`agent_body`、`title`、`workspace`。
- `~/.gemini/antigravity-cli/conversations/<id>.db`：通过 `files.list("conversations", ".db")` 读取文件体积。
- `~/.gemini/antigravity-cli/presence/<id>.lock`：通过 `lock-probe` 非阻塞检测 `flock` 占用状态判断 `active` / `idle`。
- `~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl`：通过 `files.read` 解析最近对话轮次。

### 4.2 本工具自有侧车库（`storage-sqlite`）

组件 `aliases` 登记迁移 v1，表名以组件 id `aliases_` 开头：

```sql
CREATE TABLE aliases_titles (
    conversation_id TEXT PRIMARY KEY,
    custom_title TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
```

自定义标题与 `agy` 自身数据库完全隔离，不会被 `agy` 刷新覆盖。

## 5. 对外接口

命令行调用：

```text
agys [--all] [--cwd <目录>] [--config <文件>] [--trace] [-h|--help]
```

- 正常操作无额外 stdout 输出；错误与日志走 stderr；退出码遵循 `cli_contract::exit_code`（恢复会话结束后透传 `agy` 的退出码）。

## 6. 界面

TUI 布局与交互按键：

- **顶栏**：当前范围（`当前目录` / `全部目录`；若因当前目录为空而自动回退则标注）、搜索模式（`过滤` / `FTS`）、命中条数、是否处于子会话视图。
- **搜索栏**：输入关键词实时过滤；`f` 切换本地模糊过滤与 FTS5 全文检索。
- **主体双栏**（宽屏左右 50%/50%，宽度 `< preview_min_width` 自动折叠单栏，`p` 切换预览）：
  - 左栏紧凑两行卡片：第 1 行 `●` 活跃标记 + 标题（优先侧车自定义标题 → 原生 `title` → `preview` → `(untitled)`）+ 自定义标记 `*` + 子会话数 `[N sub]`；第 2 行相对时间、缩写路径、步数、体积。
  - 右栏预览：上方会话元信息（完整路径、ID、修改时间、体积、状态），下方最近对话轮次（`Ctrl+D`/`Ctrl+U` 滚动）。
- **快捷键**：
  - `↑`/`↓`、`j`/`k`、`Ctrl+P`/`Ctrl+N`：移动选择
  - `Enter`：切到原 `workspace` 并运行 `agy --resume <id>`；若原目录已不存在，弹窗询问是否在当前目录恢复
  - `/`：进入搜索输入（`Esc` 退出输入或清空关键词）
  - `f`：切换本地过滤 / FTS5 全文搜索
  - `a`：切换当前目录 / 全部目录
  - `s`：进入/返回当前选中会话的子会话列表
  - `e`：显隐空会话（`step_count == 0`）
  - `r`：重命名标题（留空恢复原标题）
  - `d`：删除当前会话（二次确认；对运行中会话额外警告）
  - `C`：清理全部空会话（二次确认，提示数量与体积）
  - `p`：开关预览；`q` / `Ctrl+C`：退出

## 7. 错误处理

使用 `kernel_api::AppError` 的固定错误种类（`Validation`、`Config`、`NotFound`、`Conflict`、`Unauthorized`、`Unavailable`、`TempFail`、`Internal`）。
- 边界上由启动器 `apps/agys` 用 `cli_contract::exit_code` 统一映射退出码，`boot::report` 输出到 stderr。
- TUI 运行期间的预期错误（如目录不存在、删除命令失败、FTS 语法无效）转为底栏错误提示或确认框，不直接崩溃退出终端。

## 8. 检查手段和测试

| 层 | 工具 | 重点 |
|---|---|---|
| 架构规则 | `tests/arch` | R1–R9 依赖方向、core/contracts 不碰 IO 与运行时、系统服务禁现业务名词 |
| 配置核对 | `tests/config-doc` | `docs/configuration.md` 与所有组件 `config_defaults()` 逐键核对 |
| 单元 | `cargo test` | `catalog-core`、`preview-core`、`launcher-core`、`maintenance-core`、`browser-core` 纯逻辑 |
| 契约 | 各 `contracts/*/testing` | `sqlite-ro`、`lock-probe`、`interactive-exec`、`picker-tui` 真假实现共跑 |
| 组件 | `testkit` | 各组件组合与单独停用降级测试 |
| 端到端 | `tests/e2e` + Python `pty` | 真实二进制 `agys` 在伪终端下的启动、过滤、切换、重命名、预览、退出交接 |

## 9. 交付顺序

1. 阶段 0：建仓、workspace 脚手架、设计文档、实现计划、`PROGRESS.md`、`tests/arch` 架构检查。
2. 阶段 1：4 个新系统服务（`sqlite-ro`、`lock-probe-flock`、`interactive-exec-unix`、`picker-tui-ratatui`）及其契约测试与假实现。
3. 阶段 2：浏览与恢复闭环（`catalog`、`preview`、`launcher`、`browser`、`apps/agys`）。
4. 阶段 3：管理与增强功能（`aliases`、`maintenance`、FTS5 全文检索、`tests/config-doc`、`tests/e2e` PTY 测试、`README.md`），编译安装到 `~/.local/bin/agys`。

## 10. 待决定

无（设计已于 2026-12-12 确认）。

## 11. 实现中的调整

| 方面 | 设计原文 | 实际 | 原因 |
|---|---|---|---|
| 全文搜索（FTS5） | 直接使用 `conversations_fts MATCH` | 纯 ASCII 优先走 `MATCH`，中文或词中子串回退到 `conversations_fts` 的 `GROUP BY conversation_id HAVING LIKE` | 实测 `agy` 的 `conversations_fts` 使用 `unicode61` 分词器且无中文切词，连续中文句中词无法被 `MATCH` 前缀命中 |
