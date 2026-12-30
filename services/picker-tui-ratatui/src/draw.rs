//! 终端绘制：基于 ratatui 的紧凑双栏界面与弹窗。
//!
//! 全部按显示宽度（中文占两列）裁剪与对齐，尊重 `NO_COLOR`，背景采用终端默认透明底色。

use picker_tui_contract::{PickerItem, StyleTone, TextLine};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::state::{Mode, PickerState};

#[derive(Clone, Copy)]
struct Palette {
    no_color: bool,
}

impl Palette {
    fn style(self, tone: StyleTone) -> Style {
        if self.no_color {
            return match tone {
                StyleTone::Strong | StyleTone::Accent => {
                    Style::default().add_modifier(Modifier::BOLD)
                }
                StyleTone::Dim => Style::default().add_modifier(Modifier::DIM),
                _ => Style::default(),
            };
        }
        match tone {
            StyleTone::Normal => Style::default(),
            StyleTone::Dim => Style::default().fg(Color::DarkGray),
            StyleTone::Accent => Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            StyleTone::Strong => Style::default().add_modifier(Modifier::BOLD),
            StyleTone::Success => Style::default().fg(Color::Green),
            StyleTone::Warning => Style::default().fg(Color::Yellow),
            StyleTone::Danger => Style::default().fg(Color::Red),
        }
    }

    fn border(self) -> Style {
        if self.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::DarkGray)
        }
    }

    fn selected_bar(self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        }
    }

    fn selected_row(self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default().bg(Color::Rgb(42, 46, 62))
        }
    }

    fn modal_border(self, danger: bool) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else if danger {
            Style::default().fg(Color::Red)
        } else {
            Style::default().fg(Color::Cyan)
        }
    }
}

/// 按终端显示宽度截断字符串，超出时末尾加 `…`。
pub fn truncate_width(text: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    if text.width() <= max_cols {
        return text.to_owned();
    }
    if max_cols == 1 {
        return "…".to_owned();
    }
    let limit = max_cols - 1;
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > limit {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

fn to_ratatui_line(line: &TextLine, palette: Palette) -> Line<'static> {
    let spans: Vec<Span<'static>> = line
        .spans
        .iter()
        .map(|s| Span::styled(s.text.clone(), palette.style(s.tone)))
        .collect();
    Line::from(spans)
}

struct WrapToken {
    text: String,
    style: Style,
    width: usize,
    is_space: bool,
}

fn push_styled(spans: &mut Vec<Span<'static>>, style: Style, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.style == style
    {
        last.content.to_mut().push_str(text);
        return;
    }
    spans.push(Span::styled(text.to_owned(), style));
}

fn tokenize_line(line: &Line<'static>) -> Vec<WrapToken> {
    let mut tokens = Vec::new();
    for span in &line.spans {
        let style = span.style;
        let mut ascii_word = String::new();
        let flush_word = |word: &mut String, out: &mut Vec<WrapToken>| {
            if !word.is_empty() {
                let text = std::mem::take(word);
                let width = text.len();
                out.push(WrapToken {
                    text,
                    style,
                    width,
                    is_space: false,
                });
            }
        };

        for ch in span.content.chars() {
            if ch == '\t' {
                flush_word(&mut ascii_word, &mut tokens);
                for _ in 0..4 {
                    tokens.push(WrapToken {
                        text: " ".to_owned(),
                        style,
                        width: 1,
                        is_space: true,
                    });
                }
                continue;
            }
            if ch.is_control() {
                flush_word(&mut ascii_word, &mut tokens);
                continue;
            }
            if ch == ' ' {
                flush_word(&mut ascii_word, &mut tokens);
                tokens.push(WrapToken {
                    text: " ".to_owned(),
                    style,
                    width: 1,
                    is_space: true,
                });
                continue;
            }
            if ch.is_ascii() {
                ascii_word.push(ch);
                continue;
            }
            flush_word(&mut ascii_word, &mut tokens);
            let w = ch.width().unwrap_or(0);
            if w > 0 {
                tokens.push(WrapToken {
                    text: ch.to_string(),
                    style,
                    width: w,
                    is_space: false,
                });
            }
        }
        flush_word(&mut ascii_word, &mut tokens);
    }
    tokens
}

/// 按终端显示宽度严格折行，保证每行总宽度严格不超过 `max_cols`。
///
/// 不依赖 `ratatui` 内置 `WordWrapper`（其对非空白长 CJK 片段在奇数宽度下会产出
/// `max_cols + 1` 的超宽行，导致 2 列宽字符落在终端最右列并触发终端自动换行覆盖左栏）。
fn wrap_styled_lines(lines: Vec<Line<'static>>, max_cols: usize) -> Vec<Line<'static>> {
    if max_cols == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let tokens = tokenize_line(&line);
        if tokens.is_empty() {
            out.push(Line::default());
            continue;
        }
        let mut cur_spans: Vec<Span<'static>> = Vec::new();
        let mut used = 0usize;

        for tok in tokens {
            if used + tok.width <= max_cols {
                push_styled(&mut cur_spans, tok.style, &tok.text);
                used += tok.width;
            } else if tok.width <= max_cols {
                if !cur_spans.is_empty() {
                    out.push(Line::from(std::mem::take(&mut cur_spans)));
                    used = 0;
                }
                if !tok.is_space {
                    push_styled(&mut cur_spans, tok.style, &tok.text);
                    used = tok.width;
                }
            } else {
                // 超长 ASCII 词（如 URL）按字符严格折行
                for ch in tok.text.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if cw == 0 || cw > max_cols {
                        continue;
                    }
                    if used + cw > max_cols && !cur_spans.is_empty() {
                        out.push(Line::from(std::mem::take(&mut cur_spans)));
                        used = 0;
                    }
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    push_styled(&mut cur_spans, tok.style, s);
                    used += cw;
                }
            }
        }
        out.push(Line::from(cur_spans));
    }
    out
}

/// 渲染整帧界面。
pub fn render(frame: &mut Frame<'_>, state: &mut PickerState, no_color: bool) {
    let palette = Palette { no_color };
    let area = frame.area();
    if area.width < 10 || area.height < 6 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // 顶栏
            Constraint::Length(1), // 搜索栏
            Constraint::Length(1), // 分隔线
            Constraint::Min(3),    // 主体
            Constraint::Length(1), // 底栏
        ])
        .split(area);

    render_header(frame, chunks[0], state, palette);
    render_search(frame, chunks[1], state, palette);
    render_divider(frame, chunks[2], palette);

    if state.is_preview_visible(area.width) {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(48),
                Constraint::Length(1),
                Constraint::Percentage(52),
            ])
            .split(chunks[3]);
        render_list(frame, panes[0], state, palette);
        render_vsep(frame, panes[1], palette);
        render_preview(frame, panes[2], state, palette);
    } else {
        render_list(frame, chunks[3], state, palette);
    }

    render_footer(frame, chunks[4], state, palette);

    match &state.mode {
        Mode::Prompt { spec, buffer, .. } => {
            render_prompt_modal(frame, area, &spec.title, &spec.hint, buffer, palette);
        }
        Mode::Confirm { spec, .. } => {
            render_confirm_modal(frame, area, spec, palette);
        }
        Mode::Normal | Mode::Search => {}
    }
}

fn render_header(frame: &mut Frame<'_>, area: Rect, state: &PickerState, palette: Palette) {
    let width = usize::from(area.width);
    let left = &state.view.header.title;
    let right = &state.view.header.status;
    let left_w = left.width();
    let right_w = right.width();

    let line = if left_w + right_w + 2 <= width {
        let gap = width - left_w - right_w;
        Line::from(vec![
            Span::styled(left.clone(), palette.style(StyleTone::Accent)),
            Span::raw(" ".repeat(gap)),
            Span::styled(right.clone(), palette.style(StyleTone::Dim)),
        ])
    } else {
        let clipped = truncate_width(left, width);
        Line::from(Span::styled(clipped, palette.style(StyleTone::Accent)))
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn render_search(frame: &mut Frame<'_>, area: Rect, state: &PickerState, palette: Palette) {
    let searching = matches!(state.mode, Mode::Search);
    let tag_style = if searching {
        palette.style(StyleTone::Accent)
    } else {
        palette.style(StyleTone::Dim)
    };
    let max_cols = usize::from(area.width).saturating_sub(1);
    let mut spans = Vec::new();
    let mut used = 0usize;
    if !state.view.header.search_tag.is_empty() {
        let tag = format!("{} ", state.view.header.search_tag);
        let clipped = truncate_width(&tag, max_cols.saturating_sub(used));
        used += clipped.width();
        spans.push(Span::styled(clipped, tag_style));
    }
    if used + 2 <= max_cols {
        spans.push(Span::styled("> ", tag_style));
        used += 2;
    }
    let avail = max_cols.saturating_sub(used);
    if state.query.is_empty() && !searching {
        let placeholder = truncate_width(&state.view.header.search_placeholder, avail);
        spans.push(Span::styled(placeholder, palette.style(StyleTone::Dim)));
    } else {
        let cursor_w = usize::from(searching);
        let query = truncate_width(&state.query, avail.saturating_sub(cursor_w));
        spans.push(Span::styled(query, palette.style(StyleTone::Normal)));
        if searching && avail >= 1 {
            spans.push(Span::styled("▏", palette.style(StyleTone::Accent)));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_divider(frame: &mut Frame<'_>, area: Rect, palette: Palette) {
    let line = "─".repeat(usize::from(area.width));
    frame.render_widget(Paragraph::new(Span::styled(line, palette.border())), area);
}

fn render_vsep(frame: &mut Frame<'_>, area: Rect, palette: Palette) {
    let lines: Vec<Line<'static>> = (0..area.height)
        .map(|_| Line::from(Span::styled("│", palette.border())))
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_list(frame: &mut Frame<'_>, area: Rect, state: &mut PickerState, palette: Palette) {
    if state.view.items.is_empty() {
        let msg = if state.view.empty_message.is_empty() {
            "无匹配项".to_owned()
        } else {
            state.view.empty_message.clone()
        };
        let wrapped = wrap_styled_lines(
            vec![Line::from(Span::styled(
                format!("  {msg}"),
                palette.style(StyleTone::Dim),
            ))],
            usize::from(area.width).saturating_sub(1),
        );
        frame.render_widget(Paragraph::new(wrapped), area);
        return;
    }

    // 每条占用 2 行（主行 + 元信息行）
    let card_height: usize = 2;
    let capacity = usize::from(area.height) / card_height;
    let visible = capacity.max(1);
    if state.selected < state.list_scroll {
        state.list_scroll = state.selected;
    } else if state.selected >= state.list_scroll + visible {
        state.list_scroll = state.selected + 1 - visible;
    }

    let end = (state.list_scroll + visible).min(state.view.items.len());
    let width = usize::from(area.width);
    let mut lines: Vec<Line<'static>> = Vec::with_capacity((end - state.list_scroll) * 2);

    for (offset, item) in state.view.items[state.list_scroll..end].iter().enumerate() {
        let idx = state.list_scroll + offset;
        let is_selected = idx == state.selected;
        let (l1, l2) = format_item_lines(item, width, is_selected, palette);
        lines.push(l1);
        lines.push(l2);
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn format_item_lines(
    item: &PickerItem,
    width: usize,
    selected: bool,
    palette: Palette,
) -> (Line<'static>, Line<'static>) {
    let row_bg = if selected {
        palette.selected_row()
    } else {
        Style::default()
    };

    // 第 1 行：[指示条] [marker] [标题] [徽章...]
    let mut spans1: Vec<Span<'static>> = Vec::new();
    let prefix = if selected { "▌ " } else { "  " };
    let prefix_style = if selected {
        palette.selected_bar().patch(row_bg)
    } else {
        row_bg
    };
    spans1.push(Span::styled(prefix, prefix_style));
    let mut used = prefix.width();

    if let Some(marker) = &item.marker {
        used += marker.text.width();
        spans1.push(Span::styled(
            marker.text.clone(),
            palette.style(marker.tone).patch(row_bg),
        ));
    }

    let badges_width: usize = item.badges.iter().map(|b| b.text.width() + 1).sum();
    let title_budget = width.saturating_sub(used + badges_width + 1);
    let clipped_title = truncate_width(&item.title, title_budget);
    used += clipped_title.width();

    let title_style = if selected {
        palette.style(StyleTone::Strong).patch(row_bg)
    } else {
        palette.style(StyleTone::Normal).patch(row_bg)
    };
    spans1.push(Span::styled(clipped_title, title_style));

    for badge in &item.badges {
        if used + badge.text.width() < width {
            spans1.push(Span::styled(" ", row_bg));
            spans1.push(Span::styled(
                badge.text.clone(),
                palette.style(badge.tone).patch(row_bg),
            ));
            used += badge.text.width() + 1;
        }
    }
    if selected && used < width {
        spans1.push(Span::styled(" ".repeat(width - used), row_bg));
    }

    // 第 2 行：[指示条] [元信息...]
    let mut spans2: Vec<Span<'static>> = Vec::new();
    let prefix2 = if selected { "▌ " } else { "  " };
    spans2.push(Span::styled(prefix2, prefix_style));
    let mut used2 = prefix2.width();
    for seg in &item.meta {
        let avail = width.saturating_sub(used2 + 1);
        if avail == 0 {
            break;
        }
        let text = truncate_width(&seg.text, avail);
        used2 += text.width();
        spans2.push(Span::styled(text, palette.style(seg.tone).patch(row_bg)));
    }
    if selected && used2 < width {
        spans2.push(Span::styled(" ".repeat(width - used2), row_bg));
    }

    (Line::from(spans1), Line::from(spans2))
}

fn render_preview(frame: &mut Frame<'_>, area: Rect, state: &PickerState, palette: Palette) {
    // 左右各留 1 列安全留白，避免宽字符紧贴终端最右列触发自动换行
    let padded = Rect {
        x: area.x.saturating_add(1),
        y: area.y,
        width: area.width.saturating_sub(2),
        height: area.height,
    };
    if padded.width < 4 || padded.height < 2 {
        return;
    }
    let max_cols = usize::from(padded.width);

    let Some(preview) = &state.preview else {
        let p = Paragraph::new(Line::from(Span::styled(
            truncate_width("选择一项查看详情", max_cols),
            palette.style(StyleTone::Dim),
        )));
        frame.render_widget(p, padded);
        return;
    };

    let mut raw_lines: Vec<Line<'static>> = Vec::new();
    let title = truncate_width(&preview.title, max_cols);
    raw_lines.push(Line::from(Span::styled(
        title,
        palette.style(StyleTone::Strong),
    )));
    for ml in &preview.meta_lines {
        raw_lines.push(to_ratatui_line(ml, palette));
    }
    raw_lines.push(Line::from(Span::styled(
        "─".repeat(max_cols),
        palette.border(),
    )));
    for bl in &preview.body_lines {
        raw_lines.push(to_ratatui_line(bl, palette));
    }

    let wrapped = wrap_styled_lines(raw_lines, max_cols);
    let p = Paragraph::new(wrapped).scroll((state.preview_scroll, 0));
    frame.render_widget(p, padded);
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, state: &PickerState, palette: Palette) {
    let width = usize::from(area.width);
    if let Some(notice) = &state.notice {
        let text = truncate_width(&notice.message, width);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(text, palette.style(notice.tone)))),
            area,
        );
        return;
    }

    let hint = match state.mode {
        Mode::Search => "输入实时过滤  ↑↓ 移动  Enter 打开  Ctrl+U 清空  Esc 结束输入".to_owned(),
        Mode::Prompt { .. } => "Enter 提交  Ctrl+U 清空  Esc 取消".to_owned(),
        Mode::Confirm { .. } => "Enter/y 确认  Esc/n 取消".to_owned(),
        Mode::Normal => {
            let mut parts = vec![
                "↑↓ 移动".to_owned(),
                "Enter 打开".to_owned(),
                "/ 搜索".to_owned(),
            ];
            for a in &state.view.header.actions {
                parts.push(format!("{} {}", a.key, a.label));
            }
            parts.push("p 预览".to_owned());
            parts.push(if state.view.header.in_subview {
                "Esc 返回".to_owned()
            } else {
                "q 退出".to_owned()
            });
            parts.join("  ")
        }
    };
    let clipped = truncate_width(&hint, width);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            clipped,
            palette.style(StyleTone::Dim),
        ))),
        area,
    );
}

fn centered_rect(area: Rect, max_w: u16, height: u16) -> Rect {
    let w = area
        .width
        .saturating_sub(4)
        .min(max_w)
        .max(20)
        .min(area.width);
    let h = height.min(area.height);
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    Rect::new(x, y, w, h)
}

fn render_prompt_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    hint: &str,
    buffer: &str,
    palette: Palette,
) {
    let rect = centered_rect(area, 64, 6);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .title(format!(" {title} "))
        .borders(Borders::ALL)
        .border_style(palette.modal_border(false));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let lines = wrap_styled_lines(
        vec![
            Line::from(vec![
                Span::styled("> ", palette.style(StyleTone::Accent)),
                Span::styled(buffer.to_owned(), palette.style(StyleTone::Normal)),
                Span::styled("▏", palette.style(StyleTone::Accent)),
            ]),
            Line::from(""),
            Line::from(Span::styled(hint.to_owned(), palette.style(StyleTone::Dim))),
        ],
        usize::from(inner.width),
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_confirm_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    spec: &picker_tui_contract::ConfirmSpec,
    palette: Palette,
) {
    let body_h = u16::try_from(spec.lines.len()).unwrap_or(4);
    let rect = centered_rect(area, 66, (body_h + 5).clamp(6, 16));
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .title(format!(" {} ", spec.title))
        .borders(Borders::ALL)
        .border_style(palette.modal_border(spec.danger));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut lines: Vec<Line<'static>> = spec
        .lines
        .iter()
        .map(|l| to_ratatui_line(l, palette))
        .collect();
    lines.push(Line::from(""));
    let confirm_tone = if spec.danger {
        StyleTone::Danger
    } else {
        StyleTone::Accent
    };
    lines.push(Line::from(vec![
        Span::styled(
            format!("[Enter/y] {}", spec.confirm_label),
            palette.style(confirm_tone),
        ),
        Span::raw("   "),
        Span::styled("[Esc/n] 取消", palette.style(StyleTone::Dim)),
    ]));
    let wrapped = wrap_styled_lines(lines, usize::from(inner.width));
    frame.render_widget(Paragraph::new(wrapped), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use picker_tui_contract::{Badge, HeaderState, ListView, PreviewContent, TextSpan};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn truncate_respects_cjk_width() {
        assert_eq!(truncate_width("你好世界", 6), "你好…");
        assert_eq!(truncate_width("abc", 5), "abc");
    }

    #[test]
    fn render_dual_pane_to_test_backend() {
        let mut state = PickerState::new(true, 80);
        state.apply_list(
            ListView {
                header: HeaderState {
                    title: "选择器".to_owned(),
                    status: "1 项".to_owned(),
                    search_tag: "[过滤]".to_owned(),
                    search_placeholder: "按 / 搜索".to_owned(),
                    in_subview: false,
                    actions: vec![],
                },
                items: vec![PickerItem {
                    id: "1".to_owned(),
                    marker: Some(TextSpan::new("● ", StyleTone::Success)),
                    title: "测试项目标题".to_owned(),
                    badges: vec![Badge {
                        text: "[3]".to_owned(),
                        tone: StyleTone::Dim,
                    }],
                    meta: vec![TextSpan::dim("刚刚 · ~/code")],
                }],
                empty_message: "无".to_owned(),
            },
            None,
        );
        state.apply_preview(
            "1".to_owned(),
            PreviewContent {
                title: "测试项目标题".to_owned(),
                meta_lines: vec![TextLine::plain("路径：~/code", StyleTone::Dim)],
                body_lines: vec![TextLine::plain("正文详情内容", StyleTone::Normal)],
            },
        );

        let backend = TestBackend::new(100, 14);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &mut state, false)).unwrap();

        let buf = terminal.backend().buffer().clone();
        let rendered: String = (0..14)
            .map(|y| {
                let mut row = String::new();
                let mut x = 0_u16;
                while x < 100 {
                    let sym = buf[(x, y)].symbol();
                    row.push_str(sym);
                    let w = u16::try_from(sym.width().max(1)).unwrap_or(1);
                    x = x.saturating_add(w);
                }
                row
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(rendered.contains("测试项目标题"), "actual:\n{rendered}");
        assert!(rendered.contains("正文详情内容"), "actual:\n{rendered}");
    }

    #[test]
    fn preview_wide_chars_never_overflow_right_edge() {
        let long_cjk = "* **ascii-patrol**：非常惊艳的终端横版动作游戏（类似加强版月球车），动画流畅、带音效支持，画面表现力远超一般字符游戏。";
        // 覆盖奇偶多种终端宽度，复现 WordWrapper 在右边界溢出 2 列宽字符的问题
        for term_w in 100_u16..=220 {
            let mut state = PickerState::new(true, 80);
            state.apply_list(
                ListView {
                    header: HeaderState {
                        title: "选择器".to_owned(),
                        status: "1 项".to_owned(),
                        search_tag: "[过滤]".to_owned(),
                        search_placeholder: "按 / 搜索".to_owned(),
                        in_subview: false,
                        actions: vec![],
                    },
                    items: vec![PickerItem {
                        id: "1".to_owned(),
                        marker: None,
                        title: "左侧条目".to_owned(),
                        badges: vec![],
                        meta: vec![TextSpan::dim("刚刚")],
                    }],
                    empty_message: "无".to_owned(),
                },
                None,
            );
            state.apply_preview(
                "1".to_owned(),
                PreviewContent {
                    title: "标题".to_owned(),
                    meta_lines: vec![],
                    body_lines: vec![TextLine::plain(long_cjk, StyleTone::Normal)],
                },
            );

            let backend = TestBackend::new(term_w, 16);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| render(f, &mut state, false)).unwrap();

            let buf = terminal.backend().buffer();
            for y in 0..16_u16 {
                for x in 0..term_w {
                    let sym = buf[(x, y)].symbol();
                    let w = u16::try_from(sym.width()).unwrap_or(1);
                    assert!(
                        x + w <= term_w,
                        "term_w={term_w} 在 ({x}, {y}) 处写入宽字符 {sym:?} (width={w}) 超出右边界，会导致终端自动换行覆盖左侧列"
                    );
                }
            }
            // 右栏预览行最右列保留 1 列安全留白，绝不落字
            for y in 3..15_u16 {
                assert_eq!(
                    buf[(term_w - 1, y)].symbol(),
                    " ",
                    "term_w={term_w} 行 {y} 最右列应保留空白"
                );
            }
        }
    }

    #[test]
    fn wrap_styled_lines_handles_cjk_ascii_urls_and_controls() {
        let lines = vec![
            Line::from("* **ascii-patrol**：非常惊艳的终端横版动作游戏"),
            Line::from("链接 https://example.com/very/long/path/without/spaces\t\r\x1b[31m结束"),
            Line::default(),
        ];
        for max_cols in [10usize, 11, 15, 20, 21] {
            let wrapped = wrap_styled_lines(lines.clone(), max_cols);
            assert!(wrapped.len() >= 3);
            for l in &wrapped {
                assert!(
                    l.width() <= max_cols,
                    "max_cols={max_cols} 出现超宽行 {:?} (width={})",
                    l,
                    l.width()
                );
            }
            // 首行不应出现孤立的 `*`
            let first: String = wrapped[0]
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect();
            assert!(first.starts_with("* "), "first={first:?}");
            // 原始控制字符不应保留
            let joined: String = wrapped
                .iter()
                .flat_map(|l| l.spans.iter().map(|s| s.content.as_ref()))
                .collect();
            assert!(!joined.contains('\r'));
            assert!(!joined.contains('\x1b'));
            assert!(joined.contains("动作游戏"));
        }
    }
}
