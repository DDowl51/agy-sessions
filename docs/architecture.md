# 架构说明

本项目遵循微内核架构规范（中等档），复用 [mk-kit](https://github.com/DDowl51/mk-kit) 的 `kernel`、`boot`、`boot-build`、`config-doc`、`testkit` 与通用系统服务，并按 Cargo workspace 的 crate 依赖图强制隔离边界。

## 核心分层

```text
apps/agys               薄启动器：解析 CLI 参数、设置系统服务默认路径、启动 kernel、移交终端
  │
  ├── features/*        应用功能：每个功能按 contracts / core / component 拆分
  │     ├── core        纯业务逻辑，不依赖任何 IO crate 或 tokio 运行时
  │     └── component   适配层，通过契约调用系统服务与其他应用功能
  │
  ├── contracts/*       本仓库新增的通用系统服务契约（仅含纯数据、trait 与测试假实现）
  └── services/*        本仓库新增的通用系统服务实现（不含业务名词，不依赖 features/*）
```

## 组件清单

### 系统服务（与业务无关）

| 组件 | 提供的契约 | 来源 | 职责 |
|---|---|---|---|
| `clock-system` | `clock` | `mk-kit` | 提供当前时刻与本地时区偏移 |
| `log-stderr` | `log` | `mk-kit` | 按日志级别写 stderr |
| `files-std` | `files` | `mk-kit` | 在根目录内读写文件与列举文件信息 |
| `exec-tokio` | `exec` | `mk-kit` | 运行短命外部命令并捕获输出与退出码 |
| `storage-sqlite` | `sql`、`sql.migrations` | `mk-kit` | 读写本工具自有侧车库并执行表前缀受控的迁移 |
| `sqlite-ro` | `sqlite-ro` | 本仓库 | 只读模式查询外部 SQLite 文件（含 FTS5） |
| `lock-probe-flock` | `lock-probe` | 本仓库 | 通过标准库 `File::try_lock_shared` 非阻塞探测文件锁 |
| `interactive-exec-unix` | `interactive-exec` | 本仓库 | 校验目录并在前台继承 TTY 运行交互式外部命令 |
| `picker-tui-ratatui` | `picker-tui`、`picker.source` | 本仓库 | 双栏交互式选择界面外壳与终端交接 |

### 应用功能（业务）

| 组件 | 提供契约 | 必需依赖 | 可选依赖 | 职责 |
|---|---|---|---|---|
| `aliases` | `aliases` | `sql`、`sql.migrations`、`clock`、`log` | 无 | 侧车库持久化会话自定义标题 |
| `preview` | `preview` | `files`、`log` | 无 | 解析 `transcript.jsonl` 清洗提取最近对话轮次 |
| `catalog` | `catalog` | `sqlite-ro`、`files`、`log` | `aliases`、`lock-probe` | 聚合元数据、子会话、FTS5/中文全文检索、体积与活跃态 |
| `launcher` | `launcher` | `interactive-exec`、`log` | 无 | 校验目标工作目录并构造 `agy --resume` 命令 |
| `maintenance` | `maintenance` | `exec`、`catalog`、`log` | `aliases` | 调用 `agy conversations clean` 删除或清理空会话 |
| `browser` | 无（登记 `picker.source`） | `picker.source`、`catalog`、`launcher`、`clock`、`log` | `preview`、`aliases`、`maintenance` | 编排交互式会话浏览、搜索、预览与管理动作 |

## 依赖图

```text
browser ──→ catalog, launcher, picker.source, clock, log
        ..→ preview, aliases, maintenance
maintenance ──→ catalog, exec, log
            ..→ aliases
catalog ──→ sqlite-ro, files, log
        ..→ aliases, lock-probe
preview ──→ files, log
aliases ──→ sql, sql.migrations, clock, log
launcher ──→ interactive-exec, log

picker-tui-ratatui ..→ interactive-exec, log
```

实线为必选依赖（`requires`），虚线为可选依赖（`optional_requires`，对应组件关闭后平滑降级）。依赖单向无环。

## 契约与可替换性

替换任何组件只需提供实现同一契约的新组件、通过对应契约测试并调整配置，无需修改调用方代码：

| 契约 | 现有实现 | 假实现（测试） | 契约测试 |
|---|---|---|---|
| `sqlite-ro` | `services/sqlite-ro` | `FakeSqliteRo` | `sqlite_ro_contract` |
| `lock-probe` | `services/lock-probe-flock` | `FakeLockProbe` | `lock_probe_contract` |
| `interactive-exec` | `services/interactive-exec-unix` | `FakeInteractiveExec` | `interactive_exec_contract` |
| `picker-tui` / `picker.source` | `services/picker-tui-ratatui` | `FakePickerTui` | `picker_data_roundtrip` + 状态机/渲染测试 |

## 自动化检查

运行 `./scripts/check.sh` 会依次执行：

1. `cargo fmt --all -- --check`：代码格式检查。
2. `cargo clippy --workspace --all-targets --all-features -- -D warnings`：含 `unsafe_code = "forbid"`、`unwrap_used`/`expect_used`/`print_stdout`/`print_stderr` deny。
3. `cargo test -q -p arch`：解析 `cargo metadata` 检查全部依赖方向规则，并扫描 `contracts/`、`services/` 禁止出现业务名词。
4. `cargo test -q --workspace --all-features`：包含全部单元、契约、组件测试、`tests/config-doc` 配置文档一致性测试以及 `tests/e2e` 真实 PTY 伪终端端到端测试。
