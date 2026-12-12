# 参与开发

## 准备

本仓库与共享微内核基础库 [mk-kit](https://github.com/DDowl51/mk-kit) 采用同级目录 path 依赖，先将两个仓库克隆到同一目录下：

```bash
git clone https://github.com/DDowl51/mk-kit.git mk-kit
git clone https://github.com/DDowl51/agy-sessions.git agy-sessions
cd agy-sessions
lefthook install          # 可选：提交前自动跑全量检查
./scripts/check.sh        # 格式、clippy、架构规则、配置核对、全部测试
```

需要 stable Rust（edition 2024）和 `python3`（用于 `tests/e2e` 伪终端 PTY 测试）。端到端测试均在临时目录中使用假 `agy` 脚本与临时 SQLite 库运行，不会触碰你真实的 `~/.gemini/antigravity-cli` 数据。

## 先读这几份文档

- [架构说明](docs/architecture.md)：分层边界、组件清单、依赖方向与契约可替换性。
- [设计文档](docs/specs/2026-12-12-agy-sessions-design.md)：背景、组件划分与 §11「实现中的调整」。
- [配置参考](docs/configuration.md)：全部组件配置项与默认值。
- [当前进度](docs/plans/PROGRESS.md)：已完成阶段与后续规划。

## 改动放在哪

| 想做的事 | 放在哪 |
|---|---|
| 新增会话相关业务能力（如标签、导出、CLI 子命令） | 新增应用功能 `features/<id>/{contracts,core,component}` |
| 替换基础设施实现（换 TUI 外壳、换只读存储、换锁探测） | 新增系统服务 `services/<id>/`，实现 `contracts/<名>` 契约并通过契约测试 |
| 扩展通用系统服务契约 | 改 `contracts/<名>/`，同步更新假实现与契约测试 |
| 修改纯解析、排版、过滤规则 | 放在对应功能的 `core` 包，保持零 IO 与零运行时依赖 |

**系统服务（`contracts/`、`services/`）中不允许出现业务名词**（如 `agy`、`conversation`、`subagent`、`transcript`、`会话`、`子代理`），`tests/arch` 会自动拦截违规依赖与禁词。

## 提交前的要求

- **测试**：`core` 纯逻辑有单元测试；`component` 用 `testkit` 配合假实现测接线与可选组件降级；系统服务实现必须通过对应的契约测试。
- **配置**：增改任何配置项时同步更新 `config_defaults()` 与 [docs/configuration.md](docs/configuration.md)，`tests/config-doc` 会核对一致性。
- **错误处理**：预期失败一律返回 `kernel_api::AppError`，不出现 `unwrap()` / `expect()`，不直接打印到标准流。
- **代码风格**：用户可见文案与注释用简体中文，标识符用英文；提交前确保 `./scripts/check.sh` 全绿通过。

## 提交信息

使用 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/)，scope 写组件 id 或模块名：

```text
feat(browser): 支持按步数排序
fix(catalog): 修复含空格目录 URI 解码
docs: 补充安装说明
```

行为有变化时请在 [CHANGELOG.md](CHANGELOG.md) 的「未发布」一节补充条目。

## 许可证

除非另有说明，提交给本项目的贡献均按 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双许可证发布。

## 隐私

本工具读取本地对话历史元数据。提交 Issue、贴日志或编写测试时：

- 测试一律使用虚构示例数据，不要包含真实会话标题、本地用户名或私有项目路径；
- 分享 `--trace` 日志前请检查并剔除其中的私有路径和敏感内容。
