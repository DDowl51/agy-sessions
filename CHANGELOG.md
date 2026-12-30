# 更新记录

格式参照 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [未发布]

按 MIT 或 Apache-2.0 双许可证发布。

### 修复

- 修复右侧预览面板在奇数终端宽度下因 `ratatui` `WordWrapper` 溢出导致 2 列宽中文字符落在最右列并触发终端自动换行覆盖左栏第 0 列的问题，改用按显示宽度严格折行并保留 1 列右留白。

### 新增

- **交互式双栏 TUI（`agys`）**：
  - 默认隐藏 subagent 子会话与 `step_count = 0` 的空会话，按修改时间倒序呈现顶层会话。
  - 默认筛选当前工作目录（当前目录无会话时自动展示全部目录），`a` 键随时切换。
  - 右侧实时预览面板，自动清洗 `transcript.jsonl` 中的 `<USER_REQUEST>` 与系统元数据包装，支持 `Ctrl+D`/`Ctrl+U` 滚动与 `p` 开关，窄于 100 列自动折叠单栏。
  - 通过 `presence/*.lock` 的非阻塞文件锁探测标注运行中会话（`●`）。
  - 实时搜索过滤（`/`），`f` 键切换标题/路径过滤与全文检索（纯 ASCII 走 FTS5 `MATCH`，中文及词中子串自动走 `conversations_fts` 分组子串检索）。
  - `s` 键下钻查看某会话关联的全部子代理（subagent）列表及任务预览，`Esc` 返回。
  - `Enter` 退出全屏界面后自动切换到该会话原 `workspace` 目录（支持 percent-encoded 中文路径解码）并启动 `agy --resume <id>`；原目录已删除时在界面内弹窗询问是否回退当前目录。
- **侧车自定义标题（`aliases`）**：
  - `r` 键重命名会话标题，保存在本工具自有侧车库（`$XDG_DATA_HOME/agys/data.db`），不触碰 `agy` 自身数据库；清空即恢复原标题。
- **安全删除与清理（`maintenance`）**：
  - `d` 键二次确认删除指定会话（对运行中会话额外警示），`C` 键批量清理全部空会话，统一通过 `agy conversations clean --yes` 执行并同步清理侧车标题。
- **工程与架构**：
  - 中等档微内核架构（复用 `mk-kit`），15 个独立可配置组件，支持 `[components.<id>]` 独立启停。
  - 完整自动化验证链路：`scripts/check.sh` 覆盖格式化、clippy `-D warnings`、`tests/arch` 依赖与禁词检查、`tests/config-doc` 配置文档核对、契约测试与真实 PTY 端到端测试。
