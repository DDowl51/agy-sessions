//! 纯逻辑：会话元数据解析、聚合、过滤、排序与 FTS5 查询转义。

use std::collections::{BTreeMap, BTreeSet};

use catalog_contracts::{CatalogListResult, CatalogQuery, SessionSummary};
use jiff::Timestamp;

/// 从 `conversation_summaries` 表读出的一行原始字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSummaryRow {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub step_count: i64,
    pub last_modified_time: String,
    pub workspace_uris: String,
    pub agent_name: String,
    pub parent_conversation_id: String,
    pub nesting_depth: i64,
}

/// 磁盘 `.db` 文件统计信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileMeta {
    pub size_bytes: u64,
    pub modified_ms: i64,
}

/// 对 `file://...` URI 的百分号编码做 UTF-8 解码，并去除末尾多余 `/`（根 `/` 保留）。
pub fn decode_file_uri(uri: &str) -> Option<String> {
    let stripped = uri.strip_prefix("file://").unwrap_or(uri);
    if stripped.is_empty() {
        return None;
    }
    let bytes = stripped.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            decoded.push((h << 4) | l);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let text = String::from_utf8_lossy(&decoded).into_owned();
    Some(normalize_dir(&text))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 规范化目录路径：去掉末尾 `/`（根 `/` 本身保留）。
pub fn normalize_dir(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" {
        "/".to_owned()
    } else {
        trimmed.trim_end_matches('/').to_owned()
    }
}

/// 解析 `workspace_uris` JSON 数组文本。
pub fn parse_workspace_uris(raw: &str) -> Vec<String> {
    let Ok(uris) = serde_json::from_str::<Vec<String>>(raw) else {
        return Vec::new();
    };
    uris.iter().filter_map(|u| decode_file_uri(u)).collect()
}

/// 解析 SQLite 中的时间字符串（如 `2026-12-08 09:53:25.890382007+00:00`）为 UTC 毫秒。
/// `0001-01-01...` 零值时间返回 `None`。
pub fn parse_timestamp_ms(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("0001-01-01") {
        return None;
    }
    // 兼容空格分隔日期与时间的 Go/SQLite 格式
    let iso = if trimmed.len() > 10 && trimmed.as_bytes()[10] == b' ' {
        let mut s = trimmed.to_owned();
        s.replace_range(10..11, "T");
        s
    } else {
        trimmed.to_owned()
    };
    let ts: Timestamp = iso.parse().ok()?;
    Some(ts.as_millisecond())
}

/// 选取原生标题：优先 `title`，其次 `preview` 首行，均为空则回退 `(untitled)`。
pub fn resolve_native_title(title: &str, preview: &str) -> String {
    let t = title.trim();
    if !t.is_empty() {
        return collapse_whitespace(t);
    }
    let p = preview.trim();
    if !p.is_empty() {
        let first_line = p.lines().next().unwrap_or(p).trim();
        if !first_line.is_empty() {
            return collapse_whitespace(first_line);
        }
    }
    "(untitled)".to_owned()
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 把所有原始行与磁盘体积、锁状态、自定义标题汇总成完整的 `SessionSummary` 列表（按时间倒序）。
pub fn assemble_sessions(
    rows: &[RawSummaryRow],
    file_meta: &BTreeMap<String, FileMeta>,
    active_ids: &BTreeSet<String>,
    custom_titles: &BTreeMap<String, String>,
) -> Vec<SessionSummary> {
    // 预先按父 ID 统计子会话数量与磁盘体积
    let mut child_stats: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    for r in rows {
        if !r.parent_conversation_id.is_empty() {
            let sz = file_meta.get(&r.id).map_or(0, |m| m.size_bytes);
            let entry = child_stats
                .entry(r.parent_conversation_id.as_str())
                .or_insert((0, 0));
            entry.0 += 1;
            entry.1 = entry.1.saturating_add(sz);
        }
    }

    let mut out: Vec<SessionSummary> = rows
        .iter()
        .map(|r| {
            let meta = file_meta.get(&r.id).copied().unwrap_or_default();
            let modified_ms = parse_timestamp_ms(&r.last_modified_time)
                .filter(|&ms| ms > 0)
                .unwrap_or(meta.modified_ms);
            let workspace_dirs = parse_workspace_uris(&r.workspace_uris);
            let workspace_dir = workspace_dirs.first().cloned();
            let native_title = resolve_native_title(&r.title, &r.preview);
            let custom_title = custom_titles
                .get(&r.id)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let display_title = custom_title.clone().unwrap_or_else(|| native_title.clone());
            let parent_id =
                (!r.parent_conversation_id.is_empty()).then(|| r.parent_conversation_id.clone());
            let (subagent_count, subagent_size_bytes) =
                child_stats.get(r.id.as_str()).copied().unwrap_or((0, 0));

            SessionSummary {
                id: r.id.clone(),
                display_title,
                native_title,
                custom_title,
                workspace_dir,
                workspace_dirs,
                modified_ms,
                step_count: r.step_count,
                size_bytes: meta.size_bytes,
                is_active: active_ids.contains(&r.id),
                parent_id,
                nesting_depth: r.nesting_depth,
                agent_name: r.agent_name.clone(),
                subagent_count,
                subagent_size_bytes,
            }
        })
        .collect();

    out.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// 将用户输入的自由文本安全转义为 FTS5 `MATCH` 表达式（每词加双引号并启用前缀匹配）。
pub fn build_fts_match_expr(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|tok| {
            let escaped = tok.replace('"', "\"\"");
            format!("\"{escaped}\"*")
        })
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" AND "))
    }
}

/// 生成用于 `conversations_fts` 子串回退检索的 SQL（带 `ESCAPE '\'`）与绑定参数。
///
/// `agy` 的 `conversations_fts` 采用 `unicode61` 分词器，无法对连续中文做切词，
/// 因此对中文或词中子串需要通过 `LIKE` 扫表匹配，并按 `conversation_id` 分组支持跨 chunk 多词命中。
pub fn build_fts_substring_query(raw: &str) -> Option<(String, Vec<String>)> {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|tok| {
            let escaped = tok
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            format!("%{escaped}%")
        })
        .collect();
    if tokens.is_empty() {
        return None;
    }
    let mut clauses = Vec::with_capacity(tokens.len());
    for idx in 1..=tokens.len() {
        clauses.push(format!(
            "MAX(title LIKE ?{idx} ESCAPE '\\' OR user_body LIKE ?{idx} ESCAPE '\\' OR agent_body LIKE ?{idx} ESCAPE '\\') > 0"
        ));
    }
    let sql = format!(
        "SELECT conversation_id FROM conversations_fts GROUP BY conversation_id HAVING {}",
        clauses.join(" AND ")
    );
    Some((sql, tokens))
}

/// 输入词中是否包含非 ASCII 字符（如中文、日文、韩文）。
pub fn contains_non_ascii(raw: &str) -> bool {
    !raw.is_ascii()
}

/// 判断会话是否归属于给定工作目录（精确匹配任一 workspace 目录）。
pub fn matches_workspace(session: &SessionSummary, target_dir: &str) -> bool {
    let norm = normalize_dir(target_dir);
    session
        .workspace_dirs
        .iter()
        .any(|d| normalize_dir(d) == norm)
}

/// 简单的多词模糊过滤：所有空白分隔词均需命中标题、原生标题、路径或 ID（不区分大小写）。
pub fn matches_local_search(session: &SessionSummary, query: &str) -> bool {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return true;
    }
    let hay_title = session.display_title.to_lowercase();
    let hay_native = session.native_title.to_lowercase();
    let hay_ws = session.workspace_dirs.join(" ").to_lowercase();
    let hay_id = session.id.to_lowercase();
    tokens.iter().all(|tok| {
        hay_title.contains(tok)
            || hay_native.contains(tok)
            || hay_ws.contains(tok)
            || hay_id.contains(tok)
    })
}

/// 在全量汇总结果上执行顶层过滤、目录筛选（含空回退）以及搜索过滤。
pub fn filter_top_level(
    all: &[SessionSummary],
    query: &CatalogQuery,
    fts_hits: Option<&BTreeSet<String>>,
) -> CatalogListResult {
    let top: Vec<&SessionSummary> = all
        .iter()
        .filter(|s| s.parent_id.is_none() && s.nesting_depth == 0)
        .collect();
    let empty_count = top.iter().filter(|s| s.step_count == 0).count();
    let total_top_level = top.len().saturating_sub(empty_count);

    let visible: Vec<&SessionSummary> = top
        .into_iter()
        .filter(|s| query.include_empty || s.step_count > 0)
        .collect();

    let mut fell_back_to_all = false;
    let scoped: Vec<&SessionSummary> = if let Some(ref ws) = query.workspace_filter {
        let matched: Vec<&SessionSummary> = visible
            .iter()
            .copied()
            .filter(|s| matches_workspace(s, ws))
            .collect();
        if matched.is_empty() && query.fallback_all_when_empty && !visible.is_empty() {
            fell_back_to_all = true;
            visible
        } else {
            matched
        }
    } else {
        visible
    };

    let sessions: Vec<SessionSummary> = if query.full_text && !query.search.trim().is_empty() {
        let hits = fts_hits.cloned().unwrap_or_default();
        scoped
            .into_iter()
            .filter(|s| hits.contains(&s.id) || matches_local_search(s, &query.search))
            .cloned()
            .collect()
    } else {
        scoped
            .into_iter()
            .filter(|s| matches_local_search(s, &query.search))
            .cloned()
            .collect()
    };

    CatalogListResult {
        sessions,
        total_top_level,
        empty_count,
        fell_back_to_all,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_percent_encoded_chinese_workspace_uri() {
        let raw = r#"["file:///home/user/projects/%E7%A4%BA%E4%BE%8B%E9%A1%B9%E7%9B%AE"]"#;
        assert_eq!(
            parse_workspace_uris(raw),
            vec!["/home/user/projects/示例项目".to_owned()]
        );
    }

    #[test]
    fn parses_timestamps_and_handles_zero_time() {
        assert!(parse_timestamp_ms("0001-01-01 00:00:00+00:00").is_none());
        let ms = parse_timestamp_ms("2026-12-08 09:53:25.890382007+00:00").unwrap();
        assert!(ms > 1_700_000_000_000);
    }

    #[test]
    fn assembles_and_filters_subagents_empty_and_workspace_fallback() {
        let rows = vec![
            RawSummaryRow {
                id: "p1".to_owned(),
                title: "项目规划".to_owned(),
                preview: String::new(),
                step_count: 50,
                last_modified_time: "2026-12-10 10:00:00+00:00".to_owned(),
                workspace_uris: r#"["file:///home/user/code/a"]"#.to_owned(),
                agent_name: String::new(),
                parent_conversation_id: String::new(),
                nesting_depth: 0,
            },
            RawSummaryRow {
                id: "c1".to_owned(),
                title: String::new(),
                preview: String::new(),
                step_count: 20,
                last_modified_time: "2026-12-10 09:50:00+00:00".to_owned(),
                workspace_uris: r#"["file:///home/user/code/a"]"#.to_owned(),
                agent_name: "research".to_owned(),
                parent_conversation_id: "p1".to_owned(),
                nesting_depth: 1,
            },
            RawSummaryRow {
                id: "e1".to_owned(),
                title: String::new(),
                preview: String::new(),
                step_count: 0,
                last_modified_time: "0001-01-01 00:00:00+00:00".to_owned(),
                workspace_uris: r#"["file:///home/user"]"#.to_owned(),
                agent_name: String::new(),
                parent_conversation_id: String::new(),
                nesting_depth: 0,
            },
        ];
        let mut meta = BTreeMap::new();
        meta.insert(
            "p1".to_owned(),
            FileMeta {
                size_bytes: 2048,
                modified_ms: 100,
            },
        );
        meta.insert(
            "c1".to_owned(),
            FileMeta {
                size_bytes: 1024,
                modified_ms: 90,
            },
        );
        meta.insert(
            "e1".to_owned(),
            FileMeta {
                size_bytes: 400,
                modified_ms: 500,
            },
        );
        let active = BTreeSet::from(["p1".to_owned()]);
        let custom = BTreeMap::from([("p1".to_owned(), "我的自定义标题".to_owned())]);

        let all = assemble_sessions(&rows, &meta, &active, &custom);
        assert_eq!(all.len(), 3);
        let p1 = all.iter().find(|s| s.id == "p1").unwrap();
        assert_eq!(p1.display_title, "我的自定义标题");
        assert_eq!(p1.subagent_count, 1);
        assert_eq!(p1.subagent_size_bytes, 1024);
        assert!(p1.is_active);

        let e1 = all.iter().find(|s| s.id == "e1").unwrap();
        assert_eq!(e1.modified_ms, 500);

        // 当前目录无匹配时自动回退到全部目录
        let res = filter_top_level(
            &all,
            &CatalogQuery {
                workspace_filter: Some("/home/user/other".to_owned()),
                fallback_all_when_empty: true,
                include_empty: false,
                search: String::new(),
                full_text: false,
            },
            None,
        );
        assert!(res.fell_back_to_all);
        assert_eq!(res.sessions.len(), 1);
        assert_eq!(res.empty_count, 1);
        assert_eq!(res.total_top_level, 1);
    }

    #[test]
    fn escapes_fts_query_safely() {
        assert_eq!(
            build_fts_match_expr(r#"AGENTS.md "foo" bar-baz"#).as_deref(),
            Some(r#""AGENTS.md"* AND """foo"""* AND "bar-baz"*"#)
        );
        assert!(build_fts_match_expr("   ").is_none());

        let (sql, params) = build_fts_substring_query("旁白 100%_ok").unwrap();
        assert!(sql.contains("GROUP BY conversation_id HAVING"));
        assert!(sql.contains("?1") && sql.contains("?2"));
        assert_eq!(params, vec!["%旁白%", "%100\\%\\_ok%"]);
        assert!(contains_non_ascii("旁白"));
        assert!(!contains_non_ascii("tailscale"));
    }
}
