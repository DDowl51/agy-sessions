新会话从这里接着做，不要从对话历史重建。最后更新：2026-12-12。

## 现状

v1 全部阶段已完成并验收通过，`agys` 已编译安装至 `~/.local/bin/agys`。

## 必读文件

| 文件 | 用途 |
|---|---|
| `docs/specs/2026-12-12-agy-sessions-design.md` | 完整设计、组件清单、依赖图、界面规格与实现中的调整 |
| `docs/plans/2026-12-12-agy-sessions-plan.md` | 分阶段实现计划与验收标准 |
| `docs/configuration.md` | 全部组件配置项与默认值（由 `tests/config-doc` 校验） |

## 进度

| 阶段 | 内容 | 状态 |
|---|---|---|
| 阶段 0 | 脚手架、文档与 `tests/arch` | 完成 |
| 阶段 1 | 4 个新系统服务与契约测试 | 完成 |
| 阶段 2 | `preview`、`catalog`、`launcher`、`browser`、`apps/agys` 闭环 | 完成 |
| 阶段 3 | `aliases`、`maintenance`、CJK 全文检索、`config-doc`、PTY e2e、`README` 与安装 | 完成 |

## 待用户决定

无。

## 下一步

按需规划 v2：在预留边界内新增 `cli-commands` 组件与 `cli-clap` 提供管道友好的纯文本/JSONL 子命令。
