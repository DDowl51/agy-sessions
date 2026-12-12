# agy-sessions 实现计划

- 日期：2026-12-12
- 对应设计：[2026-12-12-agy-sessions-design.md](../specs/2026-12-12-agy-sessions-design.md)

## 阶段 0：脚手架、文档与架构检查

- **涉及**：根 `Cargo.toml`、`clippy.toml`、`rustfmt.toml`、`scripts/check.sh`、`tests/arch`、设计文档、实现计划、`PROGRESS.md`。
- **验收**：`./scripts/check.sh` 通过（`tests/arch` 通过且 fmt/clippy 零警告）。

## 阶段 1：四个新系统服务与契约测试

- **涉及**：
  - `contracts/sqlite-ro` + `services/sqlite-ro`
  - `contracts/lock-probe` + `services/lock-probe-flock`
  - `contracts/interactive-exec` + `services/interactive-exec-unix`
  - `contracts/picker-tui` + `services/picker-tui-ratatui`
- **要点**：
  - 全部契约仅含纯数据，带 `testing` feature 下的假实现与共享契约测试函数。
  - 系统服务代码与文档不出现任何业务名词（由 `tests/arch` 检查）。
  - `picker-tui-ratatui` 内部分离纯状态机/渲染排版与终端 IO 循环，状态机具备完整单元测试。
- **验收**：`./scripts/check.sh` 全部通过，4 个系统服务的契约测试与单元测试全绿。

## 阶段 2：浏览、预览、子会话与恢复闭环

- **涉及**：
  - `features/preview/{contracts,core,component}`
  - `features/catalog/{contracts,core,component}`（含 FTS5 检索、过滤规则、相对时间、活跃态、子会话）
  - `features/launcher/{contracts,core,component}`
  - `features/browser/{core,component}`
  - `apps/agys`（含 `build.rs`、`every_linked_component_is_registered` 测试）
- **验收**：`./scripts/check.sh` 全部通过；`testkit` 组件测试覆盖默认当前目录、空回退全部、模糊过滤、子会话下钻、预览、目录缺失确认与回车交接命令生成。

## 阶段 3：自定义标题、清理删除、文档核对与端到端验收

- **涉及**：
  - `features/aliases/{contracts,component}`（侧车 SQLite 表 `aliases_titles`）
  - `features/maintenance/{contracts,core,component}`（调用 `agy conversations clean` 删除与清理空会话）
  - 接入 `browser` 与 `apps/agys`
  - `docs/configuration.md` + `tests/config-doc`
  - `tests/e2e`（真实二进制 + 伪数据目录 + Python `pty` 交互测试）
  - `README.md`
  - `cargo build --release -p agys` 并安装到 `~/.local/bin/agys`
- **验收**：`./scripts/check.sh` 全部通过；`~/.local/bin/agys` 可在真实宿主数据上列出 20 条顶层会话并正常操作。
