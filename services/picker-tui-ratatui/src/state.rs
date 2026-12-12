//! 选择界面的纯状态机：不碰终端与异步运行时，全部交互状态转换可单元测试。

use picker_tui_contract::{
    ActionInput, ActionOutcome, ConfirmSpec, ListView, PreviewContent, PromptSpec, StyleTone,
};

/// 归一化的键盘输入事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInput {
    Char(char),
    Ctrl(char),
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Esc,
    Backspace,
    Other,
}

/// 当前交互模式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Search,
    Prompt {
        key: char,
        selected: Option<String>,
        spec: PromptSpec,
        buffer: String,
    },
    Confirm {
        key: char,
        selected: Option<String>,
        spec: ConfirmSpec,
    },
}

/// 底部提示消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub message: String,
    pub tone: StyleTone,
}

/// 状态机处理一次按键后要求外层执行的副作用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    None,
    ReloadList,
    ReloadPreview,
    Handle(ActionInput),
    Quit(u8),
}

/// 整个选择界面的界面状态。
#[derive(Debug, Clone)]
pub struct PickerState {
    pub view: ListView,
    pub selected: usize,
    pub list_scroll: usize,
    pub query: String,
    pub mode: Mode,
    pub preview: Option<PreviewContent>,
    pub preview_for: Option<String>,
    pub preview_scroll: u16,
    pub show_preview: bool,
    pub preview_min_width: u16,
    pub notice: Option<Notice>,
}

impl PickerState {
    pub fn new(show_preview: bool, preview_min_width: u16) -> Self {
        Self {
            view: ListView::default(),
            selected: 0,
            list_scroll: 0,
            query: String::new(),
            mode: Mode::Normal,
            preview: None,
            preview_for: None,
            preview_scroll: 0,
            show_preview,
            preview_min_width,
            notice: None,
        }
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.view.items.get(self.selected).map(|i| i.id.as_str())
    }

    pub fn is_preview_visible(&self, term_width: u16) -> bool {
        self.show_preview && term_width >= self.preview_min_width
    }

    /// 用新的列表视图刷新状态，尽量保持原有选中项或指定的 `preferred_id`。
    /// 返回是否需要重新加载右侧预览。
    pub fn apply_list(&mut self, view: ListView, preferred_id: Option<&str>) -> bool {
        let prev_id = preferred_id
            .map(str::to_owned)
            .or_else(|| self.selected_id().map(str::to_owned));
        self.view = view;
        if self.view.items.is_empty() {
            self.selected = 0;
            self.list_scroll = 0;
            self.preview = None;
            self.preview_for = None;
            self.preview_scroll = 0;
            return false;
        }
        if let Some(target) = prev_id
            && let Some(pos) = self.view.items.iter().position(|it| it.id == target)
        {
            self.selected = pos;
        } else if self.selected >= self.view.items.len() {
            self.selected = self.view.items.len() - 1;
        }
        let current = self.selected_id().map(str::to_owned);
        if current != self.preview_for {
            self.preview_scroll = 0;
            true
        } else {
            false
        }
    }

    pub fn apply_preview(&mut self, id: String, content: PreviewContent) {
        if self.selected_id() == Some(id.as_str()) {
            self.preview_for = Some(id);
            self.preview = Some(content);
            self.preview_scroll = 0;
        }
    }

    pub fn set_notice(&mut self, message: impl Into<String>, tone: StyleTone) {
        self.notice = Some(Notice {
            message: message.into(),
            tone,
        });
    }

    /// 处理一次键盘输入。
    pub fn on_key(&mut self, key: KeyInput) -> Effect {
        match &self.mode {
            Mode::Normal => self.on_key_normal(key),
            Mode::Search => self.on_key_search(key),
            Mode::Prompt { .. } => self.on_key_prompt(key),
            Mode::Confirm { .. } => self.on_key_confirm(key),
        }
    }

    fn move_by(&mut self, delta: isize) -> Effect {
        let len = self.view.items.len();
        if len == 0 {
            return Effect::None;
        }
        let next = self
            .selected
            .saturating_add_signed(delta)
            .min(len.saturating_sub(1));
        if next != self.selected {
            self.selected = next;
            self.preview_scroll = 0;
            Effect::ReloadPreview
        } else {
            Effect::None
        }
    }

    fn jump_to(&mut self, idx: usize) -> Effect {
        let len = self.view.items.len();
        if len == 0 {
            return Effect::None;
        }
        let next = idx.min(len - 1);
        if next != self.selected {
            self.selected = next;
            self.preview_scroll = 0;
            Effect::ReloadPreview
        } else {
            Effect::None
        }
    }

    fn on_key_normal(&mut self, key: KeyInput) -> Effect {
        match key {
            KeyInput::Ctrl('c') | KeyInput::Char('q') => Effect::Quit(0),
            KeyInput::Up | KeyInput::Char('k') | KeyInput::Ctrl('p') => self.move_by(-1),
            KeyInput::Down | KeyInput::Char('j') | KeyInput::Ctrl('n') => self.move_by(1),
            KeyInput::PageUp => self.move_by(-10),
            KeyInput::PageDown => self.move_by(10),
            KeyInput::Home | KeyInput::Char('g') => self.jump_to(0),
            KeyInput::End | KeyInput::Char('G') => self.jump_to(usize::MAX),
            KeyInput::Ctrl('u') => {
                self.preview_scroll = self.preview_scroll.saturating_sub(8);
                Effect::None
            }
            KeyInput::Ctrl('d') => {
                self.preview_scroll = self.preview_scroll.saturating_add(8);
                Effect::None
            }
            KeyInput::Char('p') => {
                self.show_preview = !self.show_preview;
                if self.show_preview && self.preview_for.as_deref() != self.selected_id() {
                    Effect::ReloadPreview
                } else {
                    Effect::None
                }
            }
            KeyInput::Char('/') => {
                self.notice = None;
                self.mode = Mode::Search;
                Effect::None
            }
            KeyInput::Enter => match self.selected_id() {
                Some(id) => Effect::Handle(ActionInput::ConfirmItem { id: id.to_owned() }),
                None => Effect::None,
            },
            KeyInput::Esc => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.notice = None;
                    Effect::ReloadList
                } else if self.view.header.in_subview {
                    Effect::Handle(ActionInput::GoBack)
                } else {
                    Effect::Quit(0)
                }
            }
            KeyInput::Backspace => {
                if self.view.header.in_subview {
                    Effect::Handle(ActionInput::GoBack)
                } else {
                    Effect::None
                }
            }
            KeyInput::Char(c) => {
                if let Some(spec) = self.view.header.actions.iter().find(|a| a.key == c) {
                    let selected = self.selected_id().map(str::to_owned);
                    if spec.needs_item && selected.is_none() {
                        return Effect::None;
                    }
                    self.notice = None;
                    Effect::Handle(ActionInput::Trigger { key: c, selected })
                } else {
                    Effect::None
                }
            }
            _ => Effect::None,
        }
    }

    fn on_key_search(&mut self, key: KeyInput) -> Effect {
        match key {
            KeyInput::Ctrl('c') => Effect::Quit(0),
            KeyInput::Esc => {
                self.mode = Mode::Normal;
                Effect::None
            }
            KeyInput::Up | KeyInput::Ctrl('p') => self.move_by(-1),
            KeyInput::Down | KeyInput::Ctrl('n') => self.move_by(1),
            KeyInput::Enter => match self.selected_id().map(str::to_owned) {
                Some(id) => {
                    self.mode = Mode::Normal;
                    Effect::Handle(ActionInput::ConfirmItem { id })
                }
                None => {
                    self.mode = Mode::Normal;
                    Effect::None
                }
            },
            KeyInput::Ctrl('u') => {
                if self.query.is_empty() {
                    Effect::None
                } else {
                    self.query.clear();
                    Effect::ReloadList
                }
            }
            KeyInput::Backspace => {
                if self.query.pop().is_some() {
                    Effect::ReloadList
                } else {
                    Effect::None
                }
            }
            KeyInput::Char(c) => {
                self.query.push(c);
                Effect::ReloadList
            }
            _ => Effect::None,
        }
    }

    fn on_key_prompt(&mut self, key: KeyInput) -> Effect {
        match key {
            KeyInput::Ctrl('c') => Effect::Quit(0),
            KeyInput::Esc => {
                self.mode = Mode::Normal;
                Effect::None
            }
            KeyInput::Enter => {
                let prev = std::mem::replace(&mut self.mode, Mode::Normal);
                if let Mode::Prompt {
                    key: action_key,
                    selected,
                    buffer,
                    ..
                } = prev
                {
                    Effect::Handle(ActionInput::SubmitPrompt {
                        key: action_key,
                        selected,
                        text: buffer,
                    })
                } else {
                    Effect::None
                }
            }
            KeyInput::Ctrl('u') => {
                if let Mode::Prompt { buffer, .. } = &mut self.mode {
                    buffer.clear();
                }
                Effect::None
            }
            KeyInput::Backspace => {
                if let Mode::Prompt { buffer, .. } = &mut self.mode {
                    buffer.pop();
                }
                Effect::None
            }
            KeyInput::Char(c) => {
                if let Mode::Prompt { buffer, .. } = &mut self.mode {
                    buffer.push(c);
                }
                Effect::None
            }
            _ => Effect::None,
        }
    }

    fn on_key_confirm(&mut self, key: KeyInput) -> Effect {
        match key {
            KeyInput::Ctrl('c') => Effect::Quit(0),
            KeyInput::Enter | KeyInput::Char('y' | 'Y') => {
                let prev = std::mem::replace(&mut self.mode, Mode::Normal);
                if let Mode::Confirm {
                    key: action_key,
                    selected,
                    ..
                } = prev
                {
                    Effect::Handle(ActionInput::AcceptConfirm {
                        key: action_key,
                        selected,
                    })
                } else {
                    Effect::None
                }
            }
            KeyInput::Esc | KeyInput::Char('n' | 'N' | 'q') => {
                self.mode = Mode::Normal;
                Effect::None
            }
            _ => Effect::None,
        }
    }

    /// 把数据源返回的 `ActionOutcome` 同步到状态机中，返回外层是否需要刷新或交接退出。
    pub fn apply_outcome(&mut self, outcome: ActionOutcome) -> OutcomeFollowup {
        match outcome {
            ActionOutcome::Refresh {
                message,
                tone,
                select,
                clear_query,
            } => {
                if clear_query {
                    self.query.clear();
                }
                self.notice = message.map(|m| Notice { message: m, tone });
                // 强制下次刷新同步重载右侧预览（例如改名后标题或详情变化）
                self.preview_for = None;
                OutcomeFollowup::ReloadList { select }
            }
            ActionOutcome::Notify { message, tone } => {
                self.set_notice(message, tone);
                OutcomeFollowup::Stay
            }
            ActionOutcome::Prompt {
                key,
                selected,
                spec,
            } => {
                let buffer = spec.initial.clone();
                self.mode = Mode::Prompt {
                    key,
                    selected,
                    spec,
                    buffer,
                };
                OutcomeFollowup::Stay
            }
            ActionOutcome::Confirm {
                key,
                selected,
                spec,
            } => {
                self.mode = Mode::Confirm {
                    key,
                    selected,
                    spec,
                };
                OutcomeFollowup::Stay
            }
            ActionOutcome::Handoff { command } => OutcomeFollowup::Handoff(command),
            ActionOutcome::Exit { code } => OutcomeFollowup::Quit(code),
            ActionOutcome::Noop => OutcomeFollowup::Stay,
        }
    }
}

/// 处理完 `ActionOutcome` 后外层循环需要做的事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutcomeFollowup {
    Stay,
    ReloadList { select: Option<String> },
    Handoff(interactive_exec_contract::InteractiveCommand),
    Quit(u8),
}

#[cfg(test)]
mod tests {
    use super::*;
    use picker_tui_contract::{HeaderState, PickerActionSpec, PickerItem};

    fn sample_view(in_subview: bool) -> ListView {
        ListView {
            header: HeaderState {
                title: "项目列表".to_owned(),
                status: "2 项".to_owned(),
                search_tag: "[过滤]".to_owned(),
                search_placeholder: "按 / 搜索".to_owned(),
                in_subview,
                actions: vec![
                    PickerActionSpec {
                        key: 'r',
                        label: "改名".to_owned(),
                        needs_item: true,
                    },
                    PickerActionSpec {
                        key: 'a',
                        label: "全部".to_owned(),
                        needs_item: false,
                    },
                ],
            },
            items: vec![
                PickerItem {
                    id: "id-1".to_owned(),
                    marker: None,
                    title: "第一项".to_owned(),
                    badges: vec![],
                    meta: vec![],
                },
                PickerItem {
                    id: "id-2".to_owned(),
                    marker: None,
                    title: "第二项".to_owned(),
                    badges: vec![],
                    meta: vec![],
                },
            ],
            empty_message: "空".to_owned(),
        }
    }

    #[test]
    fn navigation_search_and_confirm_flow() {
        let mut st = PickerState::new(true, 100);
        assert!(st.apply_list(sample_view(false), None));
        assert_eq!(st.selected_id(), Some("id-1"));

        assert_eq!(st.on_key(KeyInput::Char('j')), Effect::ReloadPreview);
        assert_eq!(st.selected_id(), Some("id-2"));

        assert_eq!(st.on_key(KeyInput::Char('/')), Effect::None);
        assert_eq!(st.mode, Mode::Search);
        assert_eq!(st.on_key(KeyInput::Char('测')), Effect::ReloadList);
        assert_eq!(st.query, "测");

        // 搜索模式下按 Enter 直接确认当前项
        assert_eq!(
            st.on_key(KeyInput::Enter),
            Effect::Handle(ActionInput::ConfirmItem {
                id: "id-2".to_owned()
            })
        );
        assert_eq!(st.mode, Mode::Normal);

        // Normal 模式下按 Esc 先清搜索词，再按退出
        assert_eq!(st.on_key(KeyInput::Esc), Effect::ReloadList);
        assert!(st.query.is_empty());
        assert_eq!(st.on_key(KeyInput::Esc), Effect::Quit(0));
    }

    #[test]
    fn subview_esc_triggers_go_back() {
        let mut st = PickerState::new(true, 100);
        st.apply_list(sample_view(true), None);
        assert_eq!(
            st.on_key(KeyInput::Esc),
            Effect::Handle(ActionInput::GoBack)
        );
    }

    #[test]
    fn prompt_and_confirm_modals() {
        let mut st = PickerState::new(true, 100);
        st.apply_list(sample_view(false), None);
        assert_eq!(
            st.on_key(KeyInput::Char('r')),
            Effect::Handle(ActionInput::Trigger {
                key: 'r',
                selected: Some("id-1".to_owned())
            })
        );

        let follow = st.apply_outcome(ActionOutcome::Prompt {
            key: 'r',
            selected: Some("id-1".to_owned()),
            spec: PromptSpec {
                title: "输入新名称".to_owned(),
                initial: "旧".to_owned(),
                hint: "留空恢复".to_owned(),
            },
        });
        assert_eq!(follow, OutcomeFollowup::Stay);
        st.on_key(KeyInput::Backspace);
        st.on_key(KeyInput::Char('新'));
        assert_eq!(
            st.on_key(KeyInput::Enter),
            Effect::Handle(ActionInput::SubmitPrompt {
                key: 'r',
                selected: Some("id-1".to_owned()),
                text: "新".to_owned(),
            })
        );

        let follow = st.apply_outcome(ActionOutcome::Confirm {
            key: 'd',
            selected: Some("id-1".to_owned()),
            spec: ConfirmSpec {
                title: "确认".to_owned(),
                lines: vec![],
                confirm_label: "执行".to_owned(),
                danger: true,
            },
        });
        assert_eq!(follow, OutcomeFollowup::Stay);
        assert_eq!(
            st.on_key(KeyInput::Char('y')),
            Effect::Handle(ActionInput::AcceptConfirm {
                key: 'd',
                selected: Some("id-1".to_owned()),
            })
        );
    }
}
