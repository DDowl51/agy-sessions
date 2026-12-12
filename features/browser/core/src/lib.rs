//! 纯逻辑：将领域会话模型转换为 `picker-tui` 所需的纯数据展示模型。

use catalog_contracts::SessionSummary;
use clock_contract::Moment;
use jiff::Timestamp;
use jiff::tz::Offset;
use picker_tui_contract::{
    Badge, HeaderState, PickerActionSpec, PickerItem, PreviewContent, StyleTone, TextLine, TextSpan,
};
use preview_contracts::{SessionPreview, TurnRole};

/// 内部确认动作键：原目录不存在时在当前目录恢复。
pub const KEY_FALLBACK_RESUME: char = '\x01';
/// 内部确认动作键：强制删除运行中会话。
pub const KEY_DELETE_SESSION: char = 'd';
/// 内部确认动作键：批量清理空会话。
pub const KEY_CLEAN_EMPTY: char = 'C';
/// 重命名标题键。
pub const KEY_RENAME: char = 'r';

/// 列表浏览范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseScope {
    Cwd,
    All,
}

/// 格式化字节数为人类可读单位。
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes == 0 {
        "0 B".to_owned()
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 用 `~` 缩写主目录前缀；目录过长时保留末尾两级以保证可读性。
pub fn abbreviate_path(path: &str, home: Option<&str>) -> String {
    let with_tilde = match home {
        Some(h) if !h.is_empty() && path == h => "~".to_owned(),
        Some(h) if !h.is_empty() => match path.strip_prefix(h) {
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_owned(),
        },
        _ => path.to_owned(),
    };
    let parts: Vec<&str> = with_tilde.split('/').collect();
    if parts.len() > 4 {
        format!("…/{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        with_tilde
    }
}

/// 将 UTC 毫秒格式化为相对当前时刻的简短中文描述。
pub fn format_relative_time(modified_ms: i64, now: Moment) -> String {
    if modified_ms <= 0 {
        return "未知时间".to_owned();
    }
    let diff_secs = (now.utc_ms - modified_ms) / 1000;
    if diff_secs < 60 {
        return "刚刚".to_owned();
    }
    if diff_secs < 3600 {
        return format!("{}分钟前", diff_secs / 60);
    }
    if diff_secs < 86_400 {
        return format!("{}小时前", diff_secs / 3600);
    }
    if diff_secs < 86_400 * 7 {
        return format!("{}天前", diff_secs / 86_400);
    }
    format_short_date(modified_ms, now.offset_min)
}

fn format_short_date(utc_ms: i64, offset_min: i32) -> String {
    let Ok(ts) = Timestamp::from_millisecond(utc_ms) else {
        return "未知时间".to_owned();
    };
    let Ok(offset) = Offset::from_seconds(offset_min * 60) else {
        return ts.strftime("%m-%d %H:%M").to_string();
    };
    let dt = offset.to_datetime(ts);
    dt.strftime("%m-%d %H:%M").to_string()
}

/// 格式化完整本地时间 `YYYY-MM-DD HH:MM`。
pub fn format_full_time(utc_ms: i64, offset_min: i32) -> String {
    if utc_ms <= 0 {
        return "未知".to_owned();
    }
    let Ok(ts) = Timestamp::from_millisecond(utc_ms) else {
        return "未知".to_owned();
    };
    let Ok(offset) = Offset::from_seconds(offset_min * 60) else {
        return ts.strftime("%Y-%m-%d %H:%M").to_string();
    };
    offset
        .to_datetime(ts)
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

/// 构造顶层会话列表卡片。
pub fn build_top_item(session: &SessionSummary, now: Moment, home: Option<&str>) -> PickerItem {
    let marker = session
        .is_active
        .then(|| TextSpan::new("● ", StyleTone::Success));

    let mut badges = Vec::new();
    if session.custom_title.is_some() {
        badges.push(Badge {
            text: "*".to_owned(),
            tone: StyleTone::Accent,
        });
    }
    if session.subagent_count > 0 {
        badges.push(Badge {
            text: format!("[{} sub]", session.subagent_count),
            tone: StyleTone::Dim,
        });
    }
    if session.step_count == 0 {
        badges.push(Badge {
            text: "[空]".to_owned(),
            tone: StyleTone::Warning,
        });
    }

    let rel = format_relative_time(session.modified_ms, now);
    let ws = session
        .workspace_dir
        .as_deref()
        .map(|p| abbreviate_path(p, home))
        .unwrap_or_else(|| "-".to_owned());
    let size = format_bytes(session.size_bytes);
    let meta = vec![TextSpan::dim(format!(
        "{rel} · {ws} · {} 步 · {size}",
        session.step_count
    ))];

    PickerItem {
        id: session.id.clone(),
        marker,
        title: session.display_title.clone(),
        badges,
        meta,
    }
}

/// 构造子代理会话列表卡片。
pub fn build_child_item(session: &SessionSummary, now: Moment) -> PickerItem {
    let marker = session
        .is_active
        .then(|| TextSpan::new("● ", StyleTone::Success));
    let short_id: String = session.id.chars().take(8).collect();
    let agent = if session.agent_name.is_empty() {
        "subagent"
    } else {
        session.agent_name.as_str()
    };
    let title = if session.display_title != "(untitled)" {
        format!("[{agent}] {}", session.display_title)
    } else {
        format!("[{agent}] {short_id}")
    };
    let rel = format_relative_time(session.modified_ms, now);
    let size = format_bytes(session.size_bytes);
    PickerItem {
        id: session.id.clone(),
        marker,
        title,
        badges: Vec::new(),
        meta: vec![TextSpan::dim(format!(
            "{rel} · {} 步 · {size} · {short_id}",
            session.step_count
        ))],
    }
}

/// 构造右侧详情预览。
pub fn build_preview(
    session: &SessionSummary,
    preview: Option<&SessionPreview>,
    now: Moment,
    home: Option<&str>,
) -> PreviewContent {
    let ws = session
        .workspace_dir
        .as_deref()
        .map(|p| abbreviate_path(p, home))
        .unwrap_or_else(|| "(无工作目录)".to_owned());
    let status_span = if session.is_active {
        TextSpan::new("运行中 (active)", StyleTone::Success)
    } else {
        TextSpan::dim("空闲 (idle)")
    };

    let mut meta_lines = vec![
        TextLine {
            spans: vec![TextSpan::dim("目录: "), TextSpan::normal(ws)],
        },
        TextLine {
            spans: vec![
                TextSpan::dim("时间: "),
                TextSpan::normal(format_full_time(session.modified_ms, now.offset_min)),
                TextSpan::dim("   状态: "),
                status_span,
            ],
        },
        TextLine {
            spans: vec![
                TextSpan::dim("规模: "),
                TextSpan::normal(format!(
                    "{} 步 · {}",
                    session.step_count,
                    format_bytes(session.size_bytes)
                )),
                TextSpan::dim(if session.subagent_count > 0 {
                    format!(
                        " · {} 子代理 ({})",
                        session.subagent_count,
                        format_bytes(session.subagent_size_bytes)
                    )
                } else {
                    String::new()
                }),
            ],
        },
        TextLine {
            spans: vec![TextSpan::dim(format!("ID:   {}", session.id))],
        },
    ];
    if session.custom_title.is_some() {
        meta_lines.push(TextLine {
            spans: vec![
                TextSpan::dim("原题: "),
                TextSpan::dim(session.native_title.clone()),
            ],
        });
    }

    let mut body_lines = Vec::new();
    match preview {
        Some(p) if !p.turns.is_empty() => {
            for (idx, turn) in p.turns.iter().enumerate() {
                if idx > 0 {
                    body_lines.push(TextLine::default());
                }
                let (tag, tone) = match turn.role {
                    TurnRole::User => ("You", StyleTone::Accent),
                    TurnRole::Assistant => ("AI", StyleTone::Success),
                    TurnRole::System => ("Task", StyleTone::Warning),
                };
                body_lines.push(TextLine {
                    spans: vec![TextSpan::new(format!("▸ {tag}"), tone)],
                });
                for line in turn.text.lines() {
                    body_lines.push(TextLine::plain(line, StyleTone::Normal));
                }
            }
        }
        Some(_) => {
            body_lines.push(TextLine::plain(
                "暂无可预览的对话正文（可能是空会话或仅含系统记录）。",
                StyleTone::Dim,
            ));
        }
        None => {
            body_lines.push(TextLine::plain("预览功能已禁用。", StyleTone::Dim));
        }
    }

    PreviewContent {
        title: session.display_title.clone(),
        meta_lines,
        body_lines,
    }
}

/// 顶栏参数。
pub struct HeaderBuildInput<'a> {
    pub scope: BrowseScope,
    pub cwd: &'a str,
    pub home: Option<&'a str>,
    pub fell_back_to_all: bool,
    pub full_text: bool,
    pub show_empty: bool,
    pub shown: usize,
    pub total_top_level: usize,
    pub empty_count: usize,
    pub subview_parent_title: Option<&'a str>,
    pub has_aliases: bool,
    pub has_maintenance: bool,
}

/// 组装顶栏标题、状态摘要及当前可用的动态快捷键列表。
pub fn build_header(input: &HeaderBuildInput<'_>) -> HeaderState {
    if let Some(parent_title) = input.subview_parent_title {
        let mut actions = Vec::new();
        if input.has_maintenance {
            actions.push(PickerActionSpec {
                key: KEY_DELETE_SESSION,
                label: "删除".to_owned(),
                needs_item: true,
            });
        }
        return HeaderState {
            title: format!("子代理 · {parent_title}"),
            status: format!("{} 条子会话", input.shown),
            search_tag: "[过滤]".to_owned(),
            search_placeholder: "按 / 过滤子代理类型或 ID…".to_owned(),
            in_subview: true,
            actions,
        };
    }

    let scope_label = match input.scope {
        BrowseScope::Cwd if input.fell_back_to_all => "全部目录 (当前目录无会话)".to_owned(),
        BrowseScope::Cwd => format!("当前目录 {}", abbreviate_path(input.cwd, input.home)),
        BrowseScope::All => "全部目录".to_owned(),
    };
    let mode_tag = if input.full_text { "[FTS]" } else { "[过滤]" };
    let search_placeholder = if input.full_text {
        "按 / 全文搜索历史对话正文…".to_owned()
    } else {
        "按 / 搜索标题、目录或 ID…".to_owned()
    };

    let mut status = format!("{}/{} 条", input.shown, input.total_top_level);
    if input.empty_count > 0 {
        status.push_str(&format!(
            " · 空:{}",
            if input.show_empty {
                format!("{}(显)", input.empty_count)
            } else {
                format!("{}(隐)", input.empty_count)
            }
        ));
    }

    let mut actions = vec![
        PickerActionSpec {
            key: 'a',
            label: match input.scope {
                BrowseScope::Cwd => "全目录".to_owned(),
                BrowseScope::All => "本目录".to_owned(),
            },
            needs_item: false,
        },
        PickerActionSpec {
            key: 'f',
            label: if input.full_text {
                "标题滤".to_owned()
            } else {
                "FTS全文".to_owned()
            },
            needs_item: false,
        },
        PickerActionSpec {
            key: 's',
            label: "子会话".to_owned(),
            needs_item: true,
        },
        PickerActionSpec {
            key: 'e',
            label: if input.show_empty {
                "隐空".to_owned()
            } else {
                "显空".to_owned()
            },
            needs_item: false,
        },
    ];
    if input.has_aliases {
        actions.push(PickerActionSpec {
            key: KEY_RENAME,
            label: "改名".to_owned(),
            needs_item: true,
        });
    }
    if input.has_maintenance {
        actions.push(PickerActionSpec {
            key: KEY_DELETE_SESSION,
            label: "删除".to_owned(),
            needs_item: true,
        });
        if input.empty_count > 0 {
            actions.push(PickerActionSpec {
                key: KEY_CLEAN_EMPTY,
                label: "清空会话".to_owned(),
                needs_item: false,
            });
        }
    }

    HeaderState {
        title: format!("agys · {scope_label}"),
        status,
        search_tag: mode_tag.to_owned(),
        search_placeholder,
        in_subview: false,
        actions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use preview_contracts::PreviewTurn;

    fn sample_session() -> SessionSummary {
        SessionSummary {
            id: "00000000-0000-0000-0000-000000000001".to_owned(),
            display_title: "项目规划".to_owned(),
            native_title: "示例系统项目规划".to_owned(),
            custom_title: Some("项目规划".to_owned()),
            workspace_dir: Some("/home/user/code/demo-app".to_owned()),
            workspace_dirs: vec!["/home/user/code/demo-app".to_owned()],
            modified_ms: 1_700_000_000_000,
            step_count: 257,
            size_bytes: 43 * 1024 * 1024,
            is_active: true,
            parent_id: None,
            nesting_depth: 0,
            agent_name: String::new(),
            subagent_count: 31,
            subagent_size_bytes: 60 * 1024 * 1024,
        }
    }

    #[test]
    fn formats_bytes_paths_and_relative_time() {
        assert_eq!(format_bytes(512 * 1024), "512 KB");
        assert_eq!(format_bytes(11_500_000), "11.0 MB");
        assert_eq!(
            abbreviate_path("/home/user/code/demo-app", Some("/home/user")),
            "~/code/demo-app"
        );
        assert_eq!(
            abbreviate_path("/home/user/a/b/c/d/proj", Some("/home/user")),
            "…/d/proj"
        );

        let now = Moment {
            utc_ms: 1_700_000_180_000,
            offset_min: 480,
        };
        assert_eq!(format_relative_time(1_700_000_000_000, now), "3分钟前");
        assert_eq!(format_relative_time(1_700_000_160_000, now), "刚刚");
    }

    #[test]
    fn builds_item_and_preview() {
        let now = Moment {
            utc_ms: 1_700_000_360_000,
            offset_min: 480,
        };
        let s = sample_session();
        let item = build_top_item(&s, now, Some("/home/user"));
        assert!(item.marker.is_some());
        assert_eq!(item.badges.len(), 2);

        let preview = SessionPreview {
            total_lines: 10,
            turns: vec![PreviewTurn {
                role: TurnRole::User,
                created_at: "t1".to_owned(),
                text: "整理方案".to_owned(),
            }],
        };
        let content = build_preview(&s, Some(&preview), now, Some("/home/user"));
        assert_eq!(content.title, "项目规划");
        assert!(
            content
                .body_lines
                .iter()
                .any(|l| { l.spans.iter().any(|sp| sp.text.contains("整理方案")) })
        );
    }
}
