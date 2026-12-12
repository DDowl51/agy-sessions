//! 系统服务 `picker-tui-ratatui`：双栏交互式列表选择器终端外壳。
//!
//! 不认识任何业务数据，列表、预览与动作均来自扩展点 `picker.source`；
//! 终端库仅限于本包内部，更换终端库只需替换本组件。

mod draw;
mod state;

use std::io::{self, IsTerminal};
use std::sync::Arc;
use std::time::Duration;

use interactive_exec_contract::{INTERACTIVE_EXEC, InteractiveExec};
use kernel_api::{
    AppError, Collector, Component, ConfigSection, Host, Kind, Manifest, async_trait,
    register_component,
};
use log_contract::{LOG, Logger};
use picker_tui_contract::{
    ListQuery, PICKER_SOURCE, PICKER_TUI, PickerSource, PickerTui, StyleTone,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use serde::{Deserialize, Serialize};

use crate::state::{Effect, KeyInput, OutcomeFollowup, PickerState};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
struct Config {
    /// 宽度大于等于此列数时自动展示双栏预览。
    preview_min_width: u16,
    /// 启动时默认是否开启右侧预览。
    show_preview: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            preview_min_width: 100,
            show_preview: true,
        }
    }
}

/// 终端状态 RAII 守卫：无论正常退出、交接外部命令还是异常返回，都确保恢复终端。
struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<io::Stdout>>,
}

impl TerminalGuard {
    fn enter() -> Result<Self, AppError> {
        enable_raw_mode().map_err(term_err)?;
        let mut stdout = io::stdout();
        if let Err(e) = execute!(stdout, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(term_err(e));
        }
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend).map_err(|e| {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), LeaveAlternateScreen);
            term_err(e)
        })?;
        Ok(Self { terminal })
    }

    fn width(&self) -> u16 {
        self.terminal.size().map(|s| s.width).unwrap_or(80)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

fn term_err(e: io::Error) -> AppError {
    AppError::unavailable(format!("终端操作失败：{e}"))
}

fn map_key(event: &KeyEvent) -> KeyInput {
    if event.modifiers.contains(KeyModifiers::CONTROL)
        && let KeyCode::Char(c) = event.code
    {
        return KeyInput::Ctrl(c.to_ascii_lowercase());
    }
    match event.code {
        KeyCode::Char(c) => KeyInput::Char(c),
        KeyCode::Up => KeyInput::Up,
        KeyCode::Down => KeyInput::Down,
        KeyCode::PageUp => KeyInput::PageUp,
        KeyCode::PageDown => KeyInput::PageDown,
        KeyCode::Home => KeyInput::Home,
        KeyCode::End => KeyInput::End,
        KeyCode::Enter => KeyInput::Enter,
        KeyCode::Esc => KeyInput::Esc,
        KeyCode::Backspace => KeyInput::Backspace,
        _ => KeyInput::Other,
    }
}

struct Service {
    sources: Collector<dyn PickerSource>,
    handoff: Option<Arc<dyn InteractiveExec>>,
    log: Option<Logger>,
    preview_min_width: u16,
    show_preview: bool,
}

impl Service {
    fn pick_source(&self) -> Result<Arc<dyn PickerSource>, AppError> {
        let all = self.sources.all();
        match all.as_slice() {
            [] => Err(AppError::config("没有组件向 picker.source 登记数据源")),
            [one] => Ok(one.clone()),
            _ => Err(AppError::config(format!(
                "picker.source 只能有一个数据源，当前登记了 {} 个",
                all.len()
            ))),
        }
    }

    async fn reload_preview(
        source: &Arc<dyn PickerSource>,
        state: &mut PickerState,
        term_width: u16,
    ) {
        if !state.is_preview_visible(term_width) {
            return;
        }
        let Some(id) = state.selected_id().map(str::to_owned) else {
            return;
        };
        let preview_w = term_width / 2;
        match source.preview(id.clone(), preview_w).await {
            Ok(content) => state.apply_preview(id, content),
            Err(e) => state.set_notice(format!("预览加载失败：{}", e.message), StyleTone::Warning),
        }
    }

    async fn reload_list(
        source: &Arc<dyn PickerSource>,
        state: &mut PickerState,
        term_width: u16,
        preferred_id: Option<&str>,
    ) {
        let query = ListQuery {
            query: state.query.clone(),
            width: term_width,
        };
        match source.list(query).await {
            Ok(view) => {
                if state.apply_list(view, preferred_id) {
                    Self::reload_preview(source, state, term_width).await;
                }
            }
            Err(e) => state.set_notice(format!("列表加载失败：{}", e.message), StyleTone::Danger),
        }
    }
}

#[async_trait]
impl PickerTui for Service {
    async fn run(&self) -> Result<u8, AppError> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(AppError::unavailable("picker-tui 需要在交互式终端中运行"));
        }

        let source = self.pick_source()?;
        let no_color = std::env::var_os("NO_COLOR").is_some();
        let mut guard = TerminalGuard::enter()?;
        let mut state = PickerState::new(self.show_preview, self.preview_min_width);

        let init_width = guard.width();
        Self::reload_list(&source, &mut state, init_width, None).await;
        Self::reload_preview(&source, &mut state, init_width).await;

        let handoff_cmd = loop {
            guard
                .terminal
                .draw(|f| draw::render(f, &mut state, no_color))
                .map_err(term_err)?;

            let polled = tokio::task::spawn_blocking(|| {
                if event::poll(Duration::from_millis(120)).map_err(term_err)? {
                    event::read().map(Some).map_err(term_err)
                } else {
                    Ok(None)
                }
            })
            .await
            .map_err(|e| AppError::unavailable(format!("终端事件读取失败：{e}")))??;

            let Some(ev) = polled else {
                continue;
            };

            match ev {
                Event::Resize(w, _) => {
                    if state.is_preview_visible(w)
                        && state.preview_for.as_deref() != state.selected_id()
                    {
                        Self::reload_preview(&source, &mut state, w).await;
                    }
                }
                Event::Key(key_ev) if key_ev.kind != KeyEventKind::Release => {
                    let width = guard.width();
                    match state.on_key(map_key(&key_ev)) {
                        Effect::None => {}
                        Effect::Quit(code) => {
                            drop(guard);
                            return Ok(code);
                        }
                        Effect::ReloadList => {
                            Self::reload_list(&source, &mut state, width, None).await;
                        }
                        Effect::ReloadPreview => {
                            Self::reload_preview(&source, &mut state, width).await;
                        }
                        Effect::Handle(input) => match source.handle(input).await {
                            Ok(outcome) => match state.apply_outcome(outcome) {
                                OutcomeFollowup::Stay => {}
                                OutcomeFollowup::ReloadList { select } => {
                                    Self::reload_list(
                                        &source,
                                        &mut state,
                                        width,
                                        select.as_deref(),
                                    )
                                    .await;
                                    Self::reload_preview(&source, &mut state, width).await;
                                }
                                OutcomeFollowup::Handoff(cmd) => break cmd,
                                OutcomeFollowup::Quit(code) => {
                                    drop(guard);
                                    return Ok(code);
                                }
                            },
                            Err(e) => {
                                if let Some(ref log) = self.log {
                                    log.warn(format!("动作执行失败：{}", e.message)).await;
                                }
                                state.set_notice(e.message, StyleTone::Danger);
                            }
                        },
                    }
                }
                _ => {}
            }
        };

        // 必须先释放全屏终端，再把 TTY 交接给外部交互命令
        drop(guard);

        let exec = self.handoff.as_ref().ok_or_else(|| {
            AppError::unavailable("未启用 interactive-exec 服务，无法交接执行外部命令")
        })?;
        exec.run(handoff_cmd).await
    }
}

/// 系统服务组件：`picker-tui-ratatui`。
pub struct PickerTuiRatatui;

impl Component for PickerTuiRatatui {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "picker-tui-ratatui",
            kind: Kind::Service,
            summary: "基于 ratatui 渲染双栏交互式选择界面并在确认后交接终端",
            provides: vec![PICKER_TUI.id(), PICKER_SOURCE.id()],
            requires: vec![],
            optional_requires: vec![INTERACTIVE_EXEC.id(), LOG.id()],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let cfg: Config = config.parse()?;
        let sources = host.collector(&PICKER_SOURCE)?;
        let handoff = host.try_resolve(&INTERACTIVE_EXEC)?;
        let log = host
            .try_resolve(&LOG)?
            .map(|l| Logger::new(l, "picker-tui-ratatui"));
        host.provide(
            &PICKER_TUI,
            Arc::new(Service {
                sources,
                handoff,
                log,
                preview_min_width: cfg.preview_min_width,
                show_preview: cfg.show_preview,
            }),
        )
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<Config>()
    }
}

register_component!(PickerTuiRatatui);
