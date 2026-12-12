//! 纯逻辑：从 `transcript.jsonl` 文本中提取可读的最近对话轮次。

use preview_contracts::{PreviewTurn, SessionPreview, TurnRole};
use serde::Deserialize;

#[derive(Deserialize)]
struct RawEntry {
    #[serde(default)]
    source: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    content: Option<String>,
}

/// 剥离 `<USER_REQUEST>` 与系统附加元数据标签，保留用户输入正文。
pub fn clean_user_content(raw: &str) -> String {
    if let Some(start) = raw.find("<USER_REQUEST>") {
        let after = &raw[start + "<USER_REQUEST>".len()..];
        let body = match after.find("</USER_REQUEST>") {
            Some(end) => &after[..end],
            None => after,
        };
        return body.trim().to_owned();
    }
    let mut text = raw;
    for tag in ["<ADDITIONAL_METADATA>", "<USER_SETTINGS_CHANGE>"] {
        if let Some(pos) = text.find(tag) {
            text = &text[..pos];
        }
    }
    text.trim().to_owned()
}

/// 剥离系统消息外壳，保留子代理指令正文。
pub fn clean_system_content(raw: &str) -> String {
    if let Some(start) = raw.find("<SYSTEM_MESSAGE>") {
        let after = &raw[start + "<SYSTEM_MESSAGE>".len()..];
        let body = match after.find("</SYSTEM_MESSAGE>") {
            Some(end) => &after[..end],
            None => after,
        };
        return body.trim().to_owned();
    }
    raw.trim().to_owned()
}

/// 按字符数截断过长消息，避免单条超长内容挤占全部预览区。
pub fn clip_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

/// 解析完整的 `transcript.jsonl` 文本，保留最近 `max_turns` 条可见对话。
pub fn parse_transcript(
    raw: &str,
    max_turns: usize,
    max_chars_per_message: usize,
) -> SessionPreview {
    let mut total_lines = 0usize;
    let mut turns = Vec::new();
    let mut saw_user_input = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        total_lines += 1;
        let Ok(entry) = serde_json::from_str::<RawEntry>(trimmed) else {
            continue;
        };
        let Some(content) = entry.content else {
            continue;
        };

        let parsed = match (entry.source.as_str(), entry.kind.as_str()) {
            ("USER_EXPLICIT", "USER_INPUT") => {
                saw_user_input = true;
                let cleaned = clean_user_content(&content);
                (!cleaned.is_empty()).then_some((TurnRole::User, cleaned))
            }
            ("MODEL", "PLANNER_RESPONSE") => {
                let cleaned = content.trim().to_owned();
                (!cleaned.is_empty()).then_some((TurnRole::Assistant, cleaned))
            }
            // 子代理会话没有 USER_EXPLICIT，保留首条 SYSTEM_MESSAGE 方便预览其任务提示
            ("SYSTEM", "SYSTEM_MESSAGE") if !saw_user_input && turns.is_empty() => {
                let cleaned = clean_system_content(&content);
                (!cleaned.is_empty()).then_some((TurnRole::System, cleaned))
            }
            _ => None,
        };

        if let Some((role, text)) = parsed {
            turns.push(PreviewTurn {
                role,
                created_at: entry.created_at,
                text: clip_chars(&text, max_chars_per_message),
            });
        }
    }

    if max_turns > 0 && turns.len() > max_turns {
        turns = turns.split_off(turns.len() - max_turns);
    }

    SessionPreview { total_lines, turns }
}

/// 根据会话 ID 构造 `files` 根目录下的相对 transcript 路径。
pub fn transcript_rel_path(session_id: &str) -> String {
    format!("brain/{session_id}/.system_generated/logs/transcript.jsonl")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_user_and_assistant_turns_and_strips_metadata() {
        let raw = concat!(
            r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-11T10:00:00Z","content":"<USER_REQUEST>\n帮我查一下日志\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nfoo\n</ADDITIONAL_METADATA>"}"#,
            "\n",
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-11T10:00:01Z","thinking":"hidden"}"#,
            "\n",
            r#"{"step_index":2,"source":"MODEL","type":"GENERIC","created_at":"2026-12-11T10:00:02Z","content":"tool stdout"}"#,
            "\n",
            r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-11T10:00:05Z","content":"已找到 3 条错误日志。"}"#,
            "\n"
        );
        let preview = parse_transcript(raw, 10, 200);
        assert_eq!(preview.total_lines, 4);
        assert_eq!(preview.turns.len(), 2);
        assert_eq!(preview.turns[0].role, TurnRole::User);
        assert_eq!(preview.turns[0].text, "帮我查一下日志");
        assert_eq!(preview.turns[1].role, TurnRole::Assistant);
        assert_eq!(preview.turns[1].text, "已找到 3 条错误日志。");
    }

    #[test]
    fn keeps_first_system_turn_for_subagent_and_trims_to_max_turns() {
        let raw = concat!(
            r#"{"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","created_at":"2026-12-11T10:00:00Z","content":"prefix <SYSTEM_MESSAGE>\n调研代码结构\n</SYSTEM_MESSAGE>"}"#,
            "\n",
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-11T10:00:01Z","content":"第一轮结论"}"#,
            "\n",
            r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-11T10:00:02Z","content":"第二轮结论超长内容"}"#,
            "\n"
        );
        let preview = parse_transcript(raw, 2, 4);
        assert_eq!(preview.turns.len(), 2);
        assert_eq!(preview.turns[0].role, TurnRole::Assistant);
        assert_eq!(preview.turns[0].text, "第一轮结…");
        assert_eq!(preview.turns[1].text, "第二轮结…");

        let all = parse_transcript(raw, 5, 100);
        assert_eq!(all.turns[0].role, TurnRole::System);
        assert_eq!(all.turns[0].text, "调研代码结构");
    }
}
