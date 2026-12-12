<div align="center">

# agy-sessions (`agys`)

**`agy` 历史会话的交互式终端选择与管理工具（Rust + ratatui）。**

默认隐藏 subagent 子会话与空会话，支持按目录筛选、实时过滤与全文检索、双栏对话预览、下钻子会话、侧车改名与安全清理，回车后自动切到原工作目录恢复会话。

[安装](docs/installation.md) · [使用](docs/usage.md) · [配置](docs/configuration.md) · [架构](docs/architecture.md) · [参与开发](CONTRIBUTING.md)

</div>

---

运行 `agys` 后的终端界面示意：

```text
agys · 当前目录 ~/code/demo-app                                      5/20 条 · 空:1(隐)
[过滤] > 按 / 搜索标题、目录或 ID…
───────────────────────────────────────────────────────────────────────────────────────
▌ ● 排查定时任务故障 [3 sub]             │ 排查定时任务故障
▌ 刚刚 · ~/code/demo-app · 42 步 · 4 KB  │ 目录: ~/code/demo-app
  重构配置加载逻辑 *                     │ 时间: 2026-12-11 18:00   状态: 运行中 (active)
  2小时前 · ~/code/demo-app · 18 步 · 2M │ 规模: 42 步 · 4 KB · 3 子代理 (6.1 MB)
                                         │ ID:   00000000-0000-0000-0000-000000000001
                                         │ ────────────────────────────────────────────
                                         │ ▸ You
                                         │ 帮我看看为什么定时任务没有触发
                                         │
                                         │ ▸ AI
                                         │ 定时脚本缺少可执行权限，补充后已恢复。
↑↓ 移动  Enter 打开  / 搜索  a 全目录  f FTS全文  s 子会话  e 显空  r 改名  d 删除  q 退出
```

## 为什么做这个工具

- `agy conversations list` 输出纯文本表格，默认按体积排序，且会把所有 subagent 子会话和未发过消息的空会话一并列出，导致列表被大量 `(untitled)` 淹没。
- `agy --resume` 必须手动传入会话 UUID，缺少类似 `claude --resume` 的交互式选择界面。

## 功能

| 功能 | 组件 | 说明 |
|---|---|---|
| 会话目录与检索 | `catalog` | 只读聚合 `conversation_summaries.db`、`.db` 体积、`presence/*.lock` 活跃态；支持本地模糊过滤与全文检索（ASCII 走 FTS5 索引，中文自动走分组子串匹配） |
| 对话预览 | `preview` | 从 `transcript.jsonl` 清洗剥离系统包装标签，展示最近对话轮次 |
| 交互式浏览器 | `browser` | 默认当前目录（为空时自动回退全部），双栏自适应列表 + 预览，支持下钻查看父会话下的 subagent 列表 |
| 跨目录恢复 | `launcher` | 校验原 `workspace` 目录存在性（已删除时弹窗询问是否回退当前目录），退出全屏后自动切目录运行 `agy --resume <id>` |
| 自定义标题 | `aliases` | 持久化到本工具自有侧车库（`~/.local/share/agys/data.db`），不改动 `agy` 自身数据库 |
| 删除与清理 | `maintenance` | 二次确认删除单条会话（运行中会话额外警示）或批量清理空会话，统一通过 `agy conversations clean --yes` 执行 |

## 快速开始

需要 Linux、stable Rust（edition 2024），以及与本仓库放在同一父目录下的共享库 [mk-kit](https://github.com/DDowl51/mk-kit)：

```bash
git clone https://github.com/DDowl51/mk-kit.git mk-kit
git clone https://github.com/DDowl51/agy-sessions.git agy-sessions
cd agy-sessions
./scripts/install.sh     # 编译 release 并安装到 ~/.local/bin/agys
```

运行：

```bash
agys            # 浏览当前目录的 agy 历史会话
agys --all      # 直接浏览全部目录
agys --help     # 查看全部命令行选项
```

完整安装选项见 [docs/installation.md](docs/installation.md)，快捷键与场景说明见 [docs/usage.md](docs/usage.md)。

## 开发与检查

```bash
./scripts/check.sh   # 格式、clippy -D warnings、架构规则、配置一致性、单元/契约/PTY 端到端测试
lefthook install     # 可选：提交前自动跑全量检查
```

模块边界与扩展指南见 [docs/architecture.md](docs/architecture.md) 与 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 许可证

采用 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双许可证发布，任选其一。
