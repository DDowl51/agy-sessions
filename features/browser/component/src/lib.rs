//! 应用功能 `browser`：登记 `picker.source`，向终端选择器提供会话列表、预览与管理动作。

use std::sync::{Arc, Mutex, PoisonError};

use aliases_contracts::{ALIASES, Aliases};
use browser_core::{
    BrowseScope, HeaderBuildInput, KEY_CLEAN_EMPTY, KEY_DELETE_SESSION, KEY_FALLBACK_RESUME,
    KEY_RENAME, build_child_item, build_header, build_preview, build_top_item, format_bytes,
};
use catalog_contracts::{CATALOG, Catalog, CatalogQuery};
use clock_contract::{CLOCK, Clock};
use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait, register_component,
};
use launcher_contracts::{LAUNCHER, Launcher, ResumePlan, ResumeRequest};
use log_contract::{LOG, Logger};
use maintenance_contracts::{MAINTENANCE, Maintenance};
use picker_tui_contract::{
    ActionInput, ActionOutcome, ConfirmSpec, ListQuery, ListView, PICKER_SOURCE, PickerSource,
    PreviewContent, PromptSpec, StyleTone, TextLine,
};
use preview_contracts::{PREVIEW, Preview};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
struct Config {
    /// 启动默认筛选范围：`"cwd"`（仅当前目录）或 `"all"`（全部目录）。
    default_scope: String,
    /// 当前目录无会话时是否自动回退到全部目录。
    fallback_all_when_empty: bool,
    /// 启动时默认是否显示 `step_count == 0` 的空会话。
    show_empty: bool,
    /// 覆盖「当前工作目录」（留空时在启动时读取进程 cwd）。
    cwd: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_scope: "cwd".to_owned(),
            fallback_all_when_empty: true,
            show_empty: false,
            cwd: None,
        }
    }
}

#[derive(Debug, Clone)]
struct Subview {
    parent_id: String,
    parent_title: String,
}

struct ViewState {
    scope: BrowseScope,
    fallback_all_when_empty: bool,
    show_empty: bool,
    full_text: bool,
    subview: Option<Subview>,
}

struct Source {
    catalog: Arc<dyn Catalog>,
    launcher: Arc<dyn Launcher>,
    preview: Option<Arc<dyn Preview>>,
    aliases: Option<Arc<dyn Aliases>>,
    maintenance: Option<Arc<dyn Maintenance>>,
    clock: Arc<dyn Clock>,
    log: Logger,
    cwd: String,
    home: Option<String>,
    state: Mutex<ViewState>,
}

impl Source {
    fn snapshot(&self) -> (BrowseScope, bool, bool, bool, Option<Subview>) {
        let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (
            st.scope,
            st.fallback_all_when_empty,
            st.show_empty,
            st.full_text,
            st.subview.clone(),
        )
    }

    async fn try_resume(
        &self,
        session_id: String,
        allow_fallback_cwd: bool,
    ) -> Result<ActionOutcome, AppError> {
        let session = self
            .catalog
            .get(session_id.clone())
            .await?
            .ok_or_else(|| AppError::not_found(format!("找不到会话：{session_id}")))?;
        let plan = self
            .launcher
            .prepare_resume(ResumeRequest {
                session_id: session.id.clone(),
                workspace_dir: session.workspace_dir.clone(),
                allow_fallback_cwd,
            })
            .await?;
        match plan {
            ResumePlan::Ready { command } => {
                self.log
                    .info(format!(
                        "交接恢复会话 {} (cwd={:?})",
                        session.id, command.cwd
                    ))
                    .await;
                Ok(ActionOutcome::Handoff { command })
            }
            ResumePlan::WorkspaceMissing { missing_dir, .. } => Ok(ActionOutcome::Confirm {
                key: KEY_FALLBACK_RESUME,
                selected: Some(session.id),
                spec: ConfirmSpec {
                    title: "原工作目录不存在".to_owned(),
                    lines: vec![
                        TextLine::plain(
                            format!("原目录已不存在：{missing_dir}"),
                            StyleTone::Warning,
                        ),
                        TextLine::plain(
                            format!("是否改为在当前目录 ({}) 恢复该会话？", self.cwd),
                            StyleTone::Normal,
                        ),
                    ],
                    confirm_label: "在当前目录恢复".to_owned(),
                    danger: false,
                },
            }),
        }
    }

    async fn prompt_rename(&self, selected: Option<String>) -> Result<ActionOutcome, AppError> {
        if self.aliases.is_none() {
            return Ok(ActionOutcome::Notify {
                message: "自定义标题组件（aliases）未启用".to_owned(),
                tone: StyleTone::Warning,
            });
        }
        let Some(id) = selected else {
            return Ok(ActionOutcome::Noop);
        };
        let Some(session) = self.catalog.get(id.clone()).await? else {
            return Ok(ActionOutcome::Notify {
                message: "未找到选中会话".to_owned(),
                tone: StyleTone::Warning,
            });
        };
        let initial = session
            .custom_title
            .unwrap_or_else(|| session.native_title.clone());
        Ok(ActionOutcome::Prompt {
            key: KEY_RENAME,
            selected: Some(id),
            spec: PromptSpec {
                title: "重命名会话标题".to_owned(),
                initial,
                hint: "输入自定义标题并回车保存；清空后回车恢复 agy 原标题".to_owned(),
            },
        })
    }

    async fn confirm_delete(&self, selected: Option<String>) -> Result<ActionOutcome, AppError> {
        if self.maintenance.is_none() {
            return Ok(ActionOutcome::Notify {
                message: "清理维护组件（maintenance）未启用".to_owned(),
                tone: StyleTone::Warning,
            });
        }
        let Some(id) = selected else {
            return Ok(ActionOutcome::Noop);
        };
        let Some(session) = self.catalog.get(id.clone()).await? else {
            return Ok(ActionOutcome::Notify {
                message: "未找到选中会话".to_owned(),
                tone: StyleTone::Warning,
            });
        };
        let mut lines = vec![
            TextLine::plain(
                format!("标题：{}", session.display_title),
                StyleTone::Strong,
            ),
            TextLine::plain(
                format!(
                    "ID：{}   体积：{}",
                    session.id,
                    format_bytes(session.size_bytes)
                ),
                StyleTone::Dim,
            ),
        ];
        if session.subagent_count > 0 {
            lines.push(TextLine::plain(
                format!(
                    "注意：该会话关联 {} 个子代理记录（{}）",
                    session.subagent_count,
                    format_bytes(session.subagent_size_bytes)
                ),
                StyleTone::Warning,
            ));
        }
        if session.is_active {
            lines.push(TextLine::plain(
                "警告：该会话当前正处于运行中状态 (active)，删除可能影响正在运行的 agy 进程！",
                StyleTone::Danger,
            ));
        }
        Ok(ActionOutcome::Confirm {
            key: KEY_DELETE_SESSION,
            selected: Some(id),
            spec: ConfirmSpec {
                title: "确认删除会话".to_owned(),
                lines,
                confirm_label: "永久删除".to_owned(),
                danger: true,
            },
        })
    }

    async fn confirm_clean_empty(&self) -> Result<ActionOutcome, AppError> {
        let Some(ref maint) = self.maintenance else {
            return Ok(ActionOutcome::Notify {
                message: "清理维护组件（maintenance）未启用".to_owned(),
                tone: StyleTone::Warning,
            });
        };
        let plan = maint.plan_empty_cleanup().await?;
        if plan.ids.is_empty() {
            return Ok(ActionOutcome::Notify {
                message: "当前没有可清理的空会话".to_owned(),
                tone: StyleTone::Dim,
            });
        }
        Ok(ActionOutcome::Confirm {
            key: KEY_CLEAN_EMPTY,
            selected: None,
            spec: ConfirmSpec {
                title: "批量清理空会话".to_owned(),
                lines: vec![
                    TextLine::plain(
                        format!(
                            "将通过 agy conversations clean 删除 {} 条空会话（约 {}）。",
                            plan.ids.len(),
                            format_bytes(plan.total_size_bytes)
                        ),
                        StyleTone::Normal,
                    ),
                    TextLine::plain("空会话均无任何用户消息（step_count = 0）。", StyleTone::Dim),
                ],
                confirm_label: "确认清理".to_owned(),
                danger: true,
            },
        })
    }
}

#[async_trait]
impl PickerSource for Source {
    async fn list(&self, request: ListQuery) -> Result<ListView, AppError> {
        let now = self.clock.now().await?;
        let (scope, fallback_all_when_empty, show_empty, full_text, subview) = self.snapshot();

        if let Some(sub) = subview {
            let children = self.catalog.list_children(sub.parent_id).await?;
            let q = request.query.trim().to_lowercase();
            let filtered: Vec<_> = children
                .into_iter()
                .filter(|c| {
                    q.is_empty()
                        || c.agent_name.to_lowercase().contains(&q)
                        || c.display_title.to_lowercase().contains(&q)
                        || c.id.to_lowercase().contains(&q)
                })
                .collect();
            let items: Vec<_> = filtered.iter().map(|c| build_child_item(c, now)).collect();
            let header = build_header(&HeaderBuildInput {
                scope,
                cwd: &self.cwd,
                home: self.home.as_deref(),
                fell_back_to_all: false,
                full_text: false,
                show_empty,
                shown: items.len(),
                total_top_level: items.len(),
                empty_count: 0,
                subview_parent_title: Some(&sub.parent_title),
                has_aliases: false,
                has_maintenance: self.maintenance.is_some(),
            });
            return Ok(ListView {
                header,
                items,
                empty_message: "没有匹配的子代理会话".to_owned(),
            });
        }

        let workspace_filter = match scope {
            BrowseScope::Cwd => Some(self.cwd.clone()),
            BrowseScope::All => None,
        };
        let listed = self
            .catalog
            .list(CatalogQuery {
                workspace_filter,
                fallback_all_when_empty,
                include_empty: show_empty,
                search: request.query,
                full_text,
            })
            .await?;

        let items: Vec<_> = listed
            .sessions
            .iter()
            .map(|s| build_top_item(s, now, self.home.as_deref()))
            .collect();
        let header = build_header(&HeaderBuildInput {
            scope,
            cwd: &self.cwd,
            home: self.home.as_deref(),
            fell_back_to_all: listed.fell_back_to_all,
            full_text,
            show_empty,
            shown: items.len(),
            total_top_level: listed.total_top_level,
            empty_count: listed.empty_count,
            subview_parent_title: None,
            has_aliases: self.aliases.is_some(),
            has_maintenance: self.maintenance.is_some(),
        });
        let empty_message = if listed.total_top_level == 0 {
            "暂无已保存的 agy 会话".to_owned()
        } else {
            "当前筛选条件下无匹配会话（按 a 切换全部目录，或按 Esc 清空搜索）".to_owned()
        };
        Ok(ListView {
            header,
            items,
            empty_message,
        })
    }

    async fn preview(&self, id: String, _width: u16) -> Result<PreviewContent, AppError> {
        let now = self.clock.now().await?;
        let Some(session) = self.catalog.get(id.clone()).await? else {
            return Ok(PreviewContent {
                title: id,
                meta_lines: vec![],
                body_lines: vec![TextLine::plain("未找到该会话记录", StyleTone::Dim)],
            });
        };
        let loaded = match &self.preview {
            Some(p) => Some(p.load(id).await?),
            None => None,
        };
        Ok(build_preview(
            &session,
            loaded.as_ref(),
            now,
            self.home.as_deref(),
        ))
    }

    async fn handle(&self, input: ActionInput) -> Result<ActionOutcome, AppError> {
        match input {
            ActionInput::ConfirmItem { id } => self.try_resume(id, false).await,
            ActionInput::AcceptConfirm {
                key: KEY_FALLBACK_RESUME,
                selected: Some(id),
            } => self.try_resume(id, true).await,
            ActionInput::SubmitPrompt {
                key: KEY_RENAME,
                selected: Some(id),
                text,
            } => {
                let Some(ref aliases) = self.aliases else {
                    return Ok(ActionOutcome::Noop);
                };
                let cleared = text.trim().is_empty();
                aliases.set(id.clone(), text).await?;
                let msg = if cleared {
                    "已恢复 agy 原标题"
                } else {
                    "已保存自定义标题"
                };
                Ok(ActionOutcome::Refresh {
                    message: Some(msg.to_owned()),
                    tone: StyleTone::Success,
                    select: Some(id),
                    clear_query: false,
                })
            }
            ActionInput::AcceptConfirm {
                key: KEY_DELETE_SESSION,
                selected: Some(id),
            } => {
                let Some(ref maint) = self.maintenance else {
                    return Ok(ActionOutcome::Noop);
                };
                let res = maint.delete_sessions(vec![id]).await?;
                Ok(ActionOutcome::Refresh {
                    message: Some(format!(
                        "已删除 {} 条会话（约 {}）",
                        res.deleted,
                        format_bytes(res.freed_bytes)
                    )),
                    tone: StyleTone::Success,
                    select: None,
                    clear_query: false,
                })
            }
            ActionInput::AcceptConfirm {
                key: KEY_CLEAN_EMPTY,
                ..
            } => {
                let Some(ref maint) = self.maintenance else {
                    return Ok(ActionOutcome::Noop);
                };
                let res = maint.clean_empty().await?;
                Ok(ActionOutcome::Refresh {
                    message: Some(format!(
                        "已清理 {} 条空会话（约 {}）",
                        res.deleted,
                        format_bytes(res.freed_bytes)
                    )),
                    tone: StyleTone::Success,
                    select: None,
                    clear_query: false,
                })
            }
            ActionInput::GoBack => {
                let parent_id = {
                    let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.subview.take().map(|s| s.parent_id)
                };
                if let Some(pid) = parent_id {
                    Ok(ActionOutcome::Refresh {
                        message: None,
                        tone: StyleTone::Normal,
                        select: Some(pid),
                        clear_query: true,
                    })
                } else {
                    Ok(ActionOutcome::Noop)
                }
            }
            ActionInput::Trigger { key, selected } => match key {
                'a' => {
                    let next_label = {
                        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                        st.scope = match st.scope {
                            BrowseScope::Cwd => BrowseScope::All,
                            BrowseScope::All => BrowseScope::Cwd,
                        };
                        match st.scope {
                            BrowseScope::Cwd => "已切到当前目录",
                            BrowseScope::All => "已切到全部目录",
                        }
                    };
                    Ok(ActionOutcome::Refresh {
                        message: Some(next_label.to_owned()),
                        tone: StyleTone::Dim,
                        select: None,
                        clear_query: false,
                    })
                }
                'f' => {
                    let msg = {
                        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                        st.full_text = !st.full_text;
                        if st.full_text {
                            "已切换到 FTS5 全文搜索模式"
                        } else {
                            "已切换到标题/路径过滤模式"
                        }
                    };
                    Ok(ActionOutcome::Refresh {
                        message: Some(msg.to_owned()),
                        tone: StyleTone::Dim,
                        select: None,
                        clear_query: false,
                    })
                }
                'e' => {
                    let msg = {
                        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                        st.show_empty = !st.show_empty;
                        if st.show_empty {
                            "已显示空会话"
                        } else {
                            "已隐藏空会话"
                        }
                    };
                    Ok(ActionOutcome::Refresh {
                        message: Some(msg.to_owned()),
                        tone: StyleTone::Dim,
                        select: None,
                        clear_query: false,
                    })
                }
                's' => {
                    let Some(id) = selected else {
                        return Ok(ActionOutcome::Noop);
                    };
                    let Some(session) = self.catalog.get(id).await? else {
                        return Ok(ActionOutcome::Notify {
                            message: "未找到选中会话".to_owned(),
                            tone: StyleTone::Warning,
                        });
                    };
                    if session.subagent_count == 0 {
                        return Ok(ActionOutcome::Notify {
                            message: "该会话下没有子代理会话".to_owned(),
                            tone: StyleTone::Dim,
                        });
                    }
                    {
                        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                        st.subview = Some(Subview {
                            parent_id: session.id,
                            parent_title: session.display_title,
                        });
                    }
                    Ok(ActionOutcome::Refresh {
                        message: None,
                        tone: StyleTone::Normal,
                        select: None,
                        clear_query: true,
                    })
                }
                KEY_RENAME => self.prompt_rename(selected).await,
                KEY_DELETE_SESSION => self.confirm_delete(selected).await,
                KEY_CLEAN_EMPTY => self.confirm_clean_empty().await,
                _ => Ok(ActionOutcome::Noop),
            },
            _ => Ok(ActionOutcome::Noop),
        }
    }
}

/// 应用功能组件：`browser`。
pub struct BrowserComponent;

impl Component for BrowserComponent {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "browser",
            kind: Kind::Feature,
            summary: "登记 picker.source 编排交互式会话列表、预览、子会话查看与管理",
            provides: vec![],
            requires: vec![
                PICKER_SOURCE.id(),
                CATALOG.id(),
                LAUNCHER.id(),
                CLOCK.id(),
                LOG.id(),
            ],
            optional_requires: vec![PREVIEW.id(), ALIASES.id(), MAINTENANCE.id()],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let cfg: Config = config.parse()?;
        let scope = match cfg.default_scope.as_str() {
            "cwd" => BrowseScope::Cwd,
            "all" => BrowseScope::All,
            other => {
                return Err(AppError::config(format!(
                    "browser.default_scope 只能是 \"cwd\" 或 \"all\"，实际是 {other:?}"
                )));
            }
        };
        let cwd = match cfg.cwd {
            Some(c) if !c.trim().is_empty() => c,
            _ => std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "/".to_owned()),
        };
        let home = std::env::var("HOME").ok();

        let catalog = host.resolve(&CATALOG)?;
        let launcher = host.resolve(&LAUNCHER)?;
        let preview = host.try_resolve(&PREVIEW)?;
        let aliases = host.try_resolve(&ALIASES)?;
        let maintenance = host.try_resolve(&MAINTENANCE)?;
        let clock = host.resolve(&CLOCK)?;
        let log = Logger::new(host.resolve(&LOG)?, "browser");

        host.contribute(
            &PICKER_SOURCE,
            Arc::new(Source {
                catalog,
                launcher,
                preview,
                aliases,
                maintenance,
                clock,
                log,
                cwd,
                home,
                state: Mutex::new(ViewState {
                    scope,
                    fallback_all_when_empty: cfg.fallback_all_when_empty,
                    show_empty: cfg.show_empty,
                    full_text: false,
                    subview: None,
                }),
            }),
        )
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<Config>()
    }
}

register_component!(BrowserComponent);

#[cfg(test)]
mod tests {
    use super::*;
    use aliases_contracts::testing::FakeAliases;
    use catalog_contracts::{SessionSummary, testing::FakeCatalog};
    use clock_contract::testing::FakeClock;
    use launcher_contracts::testing::FakeLauncher;
    use log_contract::testing::MemoryLog;
    use maintenance_contracts::{CleanPlan, testing::FakeMaintenance};
    use picker_tui_contract::testing::FakePickerTui;
    use preview_contracts::testing::FakePreview;

    fn mk_session(id: &str, title: &str, ws: &str, sub_cnt: usize) -> SessionSummary {
        SessionSummary {
            id: id.to_owned(),
            display_title: title.to_owned(),
            native_title: title.to_owned(),
            custom_title: None,
            workspace_dir: Some(ws.to_owned()),
            workspace_dirs: vec![ws.to_owned()],
            modified_ms: 1_700_000_000_000,
            step_count: 10,
            size_bytes: 2048,
            is_active: false,
            parent_id: None,
            nesting_depth: 0,
            agent_name: String::new(),
            subagent_count: sub_cnt,
            subagent_size_bytes: 0,
        }
    }

    #[tokio::test]
    async fn supports_rename_delete_clean_and_subagent_drilldown() {
        let mut child = mk_session("c1", "(untitled)", "/gone", 0);
        child.parent_id = Some("s1".to_owned());
        child.nesting_depth = 1;
        child.agent_name = "research".to_owned();

        let catalog = FakeCatalog::default();
        catalog.set_sessions(vec![mk_session("s1", "旧目录项目", "/gone", 1), child]);

        let launcher = FakeLauncher::default();
        launcher.mark_missing_dir("/gone");

        let aliases = FakeAliases::default();
        let maint = FakeMaintenance::default();
        maint.set_empty_plan(CleanPlan {
            ids: vec!["e1".to_owned()],
            total_size_bytes: 4096,
        });

        let tui = FakePickerTui::default();
        let app = testkit::app()
            .with(tui.clone())
            .with(catalog)
            .with(launcher)
            .with(FakePreview::default())
            .with(aliases.clone())
            .with(maint.clone())
            .with(FakeClock::at(1_700_000_120_000, 480))
            .with(MemoryLog::default())
            .with(BrowserComponent)
            .config("browser", serde_json::json!({ "cwd": "/home/user" }))
            .unwrap()
            .boot()
            .await
            .unwrap();

        let list = tui.list("", 120).await.unwrap();
        assert_eq!(list.items.len(), 1);
        assert!(list.header.actions.iter().any(|a| a.key == 'r'));
        assert!(list.header.actions.iter().any(|a| a.key == 'd'));

        // 重命名
        let prompt = tui
            .handle(ActionInput::Trigger {
                key: 'r',
                selected: Some("s1".to_owned()),
            })
            .await
            .unwrap();
        assert!(matches!(prompt, ActionOutcome::Prompt { .. }));
        let saved = tui
            .handle(ActionInput::SubmitPrompt {
                key: 'r',
                selected: Some("s1".to_owned()),
                text: "新标题".to_owned(),
            })
            .await
            .unwrap();
        assert!(matches!(saved, ActionOutcome::Refresh { .. }));
        assert_eq!(aliases.list_all().await.unwrap()[0].title, "新标题");

        // 删除确认 -> 执行
        let confirm = tui
            .handle(ActionInput::Trigger {
                key: 'd',
                selected: Some("s1".to_owned()),
            })
            .await
            .unwrap();
        assert!(matches!(confirm, ActionOutcome::Confirm { .. }));
        let deleted = tui
            .handle(ActionInput::AcceptConfirm {
                key: 'd',
                selected: Some("s1".to_owned()),
            })
            .await
            .unwrap();
        assert!(matches!(deleted, ActionOutcome::Refresh { .. }));
        assert_eq!(maint.deleted_ids(), vec!["s1"]);

        // 批量清理空会话
        let clean_confirm = tui
            .handle(ActionInput::Trigger {
                key: 'C',
                selected: None,
            })
            .await
            .unwrap();
        assert!(matches!(clean_confirm, ActionOutcome::Confirm { .. }));
        let cleaned = tui
            .handle(ActionInput::AcceptConfirm {
                key: 'C',
                selected: None,
            })
            .await
            .unwrap();
        assert!(matches!(cleaned, ActionOutcome::Refresh { .. }));
        assert_eq!(maint.deleted_ids(), vec!["s1", "e1"]);

        app.stop().await;
    }

    #[tokio::test]
    async fn degrades_gracefully_without_optional_components() {
        let catalog = FakeCatalog::default();
        catalog.set_sessions(vec![mk_session("s1", "只读会话", "/home/user", 0)]);
        let tui = FakePickerTui::default();
        let app = testkit::app()
            .with(tui.clone())
            .with(catalog)
            .with(FakeLauncher::default())
            .with(FakeClock::at(1_700_000_120_000, 480))
            .with(MemoryLog::default())
            .with(BrowserComponent)
            .config("browser", serde_json::json!({ "cwd": "/home/user" }))
            .unwrap()
            .boot()
            .await
            .unwrap();

        let list = tui.list("", 120).await.unwrap();
        assert!(!list.header.actions.iter().any(|a| a.key == 'r'));
        assert!(!list.header.actions.iter().any(|a| a.key == 'd'));
        app.stop().await;
    }
}
