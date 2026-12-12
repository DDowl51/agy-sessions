# 使用指南

## 启动命令

```bash
agys                 # 默认展示当前工作目录的会话（若当前目录无会话则自动回退到全部目录）
agys --all           # 直接展示全部目录的会话
agys --cwd /path     # 指定作为「当前目录」的路径
agys --config FILE   # 指定配置文件路径
agys --trace 2>t.log # 输出组件间请求追踪日志到 stderr（建议重定向以免干扰界面）
agys --help          # 显示帮助
```

## 默认过滤规则

`agy conversations list` 会把 subagent 子会话和未发过消息的空会话一起列出，产生大量 `(untitled)` 条目。`agys` 打开时默认执行两项过滤：

1. **排除子代理会话**：仅在顶层列表展示 `parent_conversation_id == ""` 且 `nesting_depth == 0` 的用户对话，并在父会话标题后以 `[N sub]` 显示关联子会话数量。
2. **隐藏空会话**：默认隐藏 `step_count == 0` 的空壳会话，并在顶栏以 `空:N(隐)` 提示数量；可按 `e` 临时显隐，或按 `C` 批量清理。
3. **按修改时间倒序**：最近活跃的会话排在最前，并通过 `presence/*.lock` 实时探测标注运行中会话（`●`）。

## 快捷键一览

### 导航与恢复

| 按键 | 作用 |
|---|---|
| `↑` / `↓`、`j` / `k`、`Ctrl+P` / `Ctrl+N` | 上下移动选中项 |
| `PageUp` / `PageDown`、`g` / `G` | 翻页、跳转首尾 |
| `Enter` | 退出 TUI，自动切换到该会话记录的 `workspace` 目录并运行 `agy --resume <id>` |
| `p` | 开关右侧预览面板（终端宽度小于 100 列时自动折叠为单栏） |
| `Ctrl+D` / `Ctrl+U` | 向下 / 向上滚动右侧对话预览 |
| `q` / `Ctrl+C` | 退出 |
| `Esc` | 依次执行：退出搜索输入 → 清空搜索词 → 从子会话视图返回 → 退出程序 |

若选中会话原来的工作目录已被删除，按 `Enter` 不会直接报错退出，而是在界面内弹窗提示并允许确认「在当前目录恢复」或取消。

### 搜索与筛选

| 按键 | 作用 |
|---|---|
| `/` | 进入实时搜索输入（输入时实时刷新，支持 `↑`/`↓` 移动并直接 `Enter` 打开，`Ctrl+U` 清空） |
| `f` | 在「本地过滤（标题、原题、目录、ID）」与「FTS 全文搜索（对话正文）」间切换 |
| `a` | 在「当前目录」与「全部目录」间切换 |
| `s` | 下钻查看当前选中会话下的全部 subagent 子会话及任务预览，`Esc` 或 `Backspace` 返回 |
| `e` | 切换是否显示 `step_count = 0` 的空会话 |

### 管理操作

| 按键 | 作用 |
|---|---|
| `r` | 重命名当前会话标题（保存到自有侧车库，标题后显示 `*`；清空后回车恢复 agy 原标题） |
| `d` | 删除当前会话（二次确认，显示标题与磁盘占用；对 `active` 运行中会话额外给出红色警示） |
| `C` | 批量清理全部空会话（先展示待删数量与合计体积，确认后调用 `agy conversations clean --yes`） |

## 常见配置示例

只读模式（禁用改名与删除，防止误操作）：

```toml
[components.aliases]
enabled = false

[components.maintenance]
enabled = false
```

默认打开全部目录且收窄双栏阈值：

```toml
[components.browser]
default_scope = "all"

[components.picker-tui-ratatui]
preview_min_width = 90
```

全部配置项见 [配置参考](configuration.md)。
