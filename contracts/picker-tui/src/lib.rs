//! 契约：双栏交互式列表选择界面。
//!
//! 外壳负责终端绘制、实时过滤输入、键盘导航、预览滚动、输入框和确认弹窗，
//! 并在收到 `ActionOutcome::Handoff` 时先恢复终端再将控制权交给外部交互命令。
//! 外壳不认识具体业务数据，列表、预览和动作全部通过扩展点 `picker.source` 获取。

use interactive_exec_contract::InteractiveCommand;
use kernel_api::{AppError, contract};
use serde::{Deserialize, Serialize};

/// 语义化文字色调，具体 RGB / ANSI 颜色由终端实现决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StyleTone {
    #[default]
    Normal,
    Dim,
    Accent,
    Strong,
    Success,
    Warning,
    Danger,
}

/// 一段带色调的文本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSpan {
    pub text: String,
    #[serde(default)]
    pub tone: StyleTone,
}

impl TextSpan {
    pub fn new(text: impl Into<String>, tone: StyleTone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }

    pub fn normal(text: impl Into<String>) -> Self {
        Self::new(text, StyleTone::Normal)
    }

    pub fn dim(text: impl Into<String>) -> Self {
        Self::new(text, StyleTone::Dim)
    }
}

/// 一行由多个片段组成的文本。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextLine {
    pub spans: Vec<TextSpan>,
}

impl TextLine {
    pub fn plain(text: impl Into<String>, tone: StyleTone) -> Self {
        Self {
            spans: vec![TextSpan::new(text, tone)],
        }
    }
}

/// 标题后的简短标签徽章。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Badge {
    pub text: String,
    #[serde(default)]
    pub tone: StyleTone,
}

/// 列表中的一个可选项（紧凑两行卡片：主行 + 元信息行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickerItem {
    /// 列表内唯一标识，选中与操作时原样回传。
    pub id: String,
    /// 行首状态标记（如活跃指示点）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<TextSpan>,
    /// 主标题。
    pub title: String,
    /// 标题右侧的徽章列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<Badge>,
    /// 第二行次要元信息片段。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta: Vec<TextSpan>,
}

/// 可触发的快捷键说明（动态随视图与启用组件变化）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickerActionSpec {
    pub key: char,
    pub label: String,
    /// 是否必须有选中项才能触发。
    #[serde(default)]
    pub needs_item: bool,
}

/// 顶栏与搜索栏元数据。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HeaderState {
    pub title: String,
    pub status: String,
    pub search_tag: String,
    pub search_placeholder: String,
    /// 处于下钻视图时设为 true，Esc 优先触发 `ActionInput::GoBack`。
    #[serde(default)]
    pub in_subview: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<PickerActionSpec>,
}

/// 拉取列表的请求参数。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ListQuery {
    pub query: String,
    pub width: u16,
}

/// 列表视图结果。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ListView {
    pub header: HeaderState,
    pub items: Vec<PickerItem>,
    pub empty_message: String,
}

/// 右侧详情预览内容。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PreviewContent {
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta_lines: Vec<TextLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_lines: Vec<TextLine>,
}

/// 弹窗文本输入规格。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSpec {
    pub title: String,
    #[serde(default)]
    pub initial: String,
    #[serde(default)]
    pub hint: String,
}

/// 二次确认弹窗规格。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmSpec {
    pub title: String,
    #[serde(default)]
    pub lines: Vec<TextLine>,
    pub confirm_label: String,
    #[serde(default)]
    pub danger: bool,
}

/// 发给数据源的交互动作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionInput {
    /// 用户按下某个动作快捷键。
    Trigger {
        key: char,
        #[serde(default)]
        selected: Option<String>,
    },
    /// 用户对选中项按下 Enter 确认。
    ConfirmItem { id: String },
    /// 用户提交了弹窗输入的文本。
    SubmitPrompt {
        key: char,
        #[serde(default)]
        selected: Option<String>,
        text: String,
    },
    /// 用户在确认弹窗中按确认。
    AcceptConfirm {
        key: char,
        #[serde(default)]
        selected: Option<String>,
    },
    /// 用户在下钻视图中按返回。
    GoBack,
}

/// 数据源处理动作后指示外壳采取的后续行为。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionOutcome {
    /// 重新加载列表与预览。
    Refresh {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default)]
        tone: StyleTone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        select: Option<String>,
        #[serde(default)]
        clear_query: bool,
    },
    /// 仅在底栏显示一条状态提示。
    Notify {
        message: String,
        #[serde(default)]
        tone: StyleTone,
    },
    /// 打开文本输入弹窗，提交后回传 `SubmitPrompt`。
    Prompt {
        key: char,
        #[serde(default)]
        selected: Option<String>,
        spec: PromptSpec,
    },
    /// 打开二次确认弹窗，同意后回传 `AcceptConfirm`。
    Confirm {
        key: char,
        #[serde(default)]
        selected: Option<String>,
        spec: ConfirmSpec,
    },
    /// 退出全屏界面、恢复终端，并前台执行该外部命令。
    Handoff { command: InteractiveCommand },
    /// 正常退出界面，返回给定退出码。
    Exit { code: u8 },
    /// 无变化。
    Noop,
}

contract! {
    /// 扩展点：交互式选择器的数据源。
    pub trait PickerSource as PICKER_SOURCE = point("picker.source", 1) {
        async fn list(&self, request: ListQuery) -> Result<ListView, AppError>;
        async fn preview(&self, id: String, width: u16) -> Result<PreviewContent, AppError>;
        async fn handle(&self, input: ActionInput) -> Result<ActionOutcome, AppError>;
    }
}

contract! {
    /// 交互式终端选择器。
    pub trait PickerTui as PICKER_TUI = service("picker-tui", 1) {
        /// 接管终端运行选择循环，直至退出或完成外部命令交接，返回进程退出码。
        async fn run(&self) -> Result<u8, AppError>;
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 假的终端选择器：不碰终端，直接驱动扩展点登记的数据源用于组件测试。

    use std::sync::{Arc, OnceLock};

    use kernel_api::{
        AppError, Collector, Component, ConfigSection, Host, Kind, Manifest, async_trait,
    };

    use super::{
        ActionInput, ActionOutcome, ListQuery, ListView, PICKER_SOURCE, PICKER_TUI, PickerSource,
        PickerTui, PreviewContent,
    };

    #[derive(Clone, Default)]
    pub struct FakePickerTui(Arc<OnceLock<Collector<dyn PickerSource>>>);

    impl FakePickerTui {
        pub fn source(&self) -> Result<Arc<dyn PickerSource>, AppError> {
            let all = self
                .0
                .get()
                .ok_or_else(|| AppError::unavailable("picker-tui-fake 尚未启动"))?
                .all();
            all.into_iter()
                .next()
                .ok_or_else(|| AppError::config("没有组件向 picker.source 登记数据源"))
        }

        pub async fn list(&self, query: &str, width: u16) -> Result<ListView, AppError> {
            self.source()?
                .list(ListQuery {
                    query: query.to_owned(),
                    width,
                })
                .await
        }

        pub async fn preview(&self, id: &str, width: u16) -> Result<PreviewContent, AppError> {
            self.source()?.preview(id.to_owned(), width).await
        }

        pub async fn handle(&self, input: ActionInput) -> Result<ActionOutcome, AppError> {
            self.source()?.handle(input).await
        }
    }

    #[async_trait]
    impl PickerTui for FakePickerTui {
        async fn run(&self) -> Result<u8, AppError> {
            let _ = self.source()?;
            Ok(0)
        }
    }

    impl Component for FakePickerTui {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "picker-tui-fake",
                kind: Kind::Service,
                summary: "测试用的假终端选择器外壳",
                provides: vec![PICKER_TUI.id(), PICKER_SOURCE.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            let collector = host.collector(&PICKER_SOURCE)?;
            let _ = self.0.set(collector);
            host.provide(&PICKER_TUI, Arc::new(self.clone()))
        }
    }

    /// 契约序列化往返测试：确认核心数据结构均可无损 JSON 往返。
    pub fn picker_data_roundtrip() -> Result<(), AppError> {
        let outcome = ActionOutcome::Confirm {
            key: 'd',
            selected: Some("id-1".to_owned()),
            spec: super::ConfirmSpec {
                title: "确认删除".to_owned(),
                lines: vec![super::TextLine::plain(
                    "将删除所选项",
                    super::StyleTone::Danger,
                )],
                confirm_label: "删除".to_owned(),
                danger: true,
            },
        };
        let encoded = serde_json::to_string(&outcome)
            .map_err(|e| AppError::validation(format!("序列化失败：{e}")))?;
        let decoded: ActionOutcome = serde_json::from_str(&encoded)
            .map_err(|e| AppError::validation(format!("反序列化失败：{e}")))?;
        if decoded != outcome {
            return Err(AppError::validation("ActionOutcome 往返不一致"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::testing::picker_data_roundtrip;

    #[test]
    fn data_roundtrip_passes() {
        picker_data_roundtrip().unwrap();
    }
}
