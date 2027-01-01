mod arch;
mod canvas;
mod charts;
pub mod glyphs;
mod graph;
mod sequence;
mod trees;
mod trace;

pub use trace::{Diagram, Trace, TraceEdge, TraceNode};

use std::collections::HashMap;

use crate::{
    text::{self, Span},
    theme::Role,
};

pub use self::glyphs::{DiagramGlyphs, DiagramOverrides, DiagramPack};
use self::graph::{Direction, Family, Graph};

/// Result of Mermaid v11 global preprocessing (BOM, CRLF, YAML frontmatter, `%%{init:...}%%`,
/// whole-line `%%` comments, and `accTitle`/`accDescr`).
#[derive(Default)]
pub(super) struct Preprocessed {
    pub(super) title: Option<String>,
    pub(super) acc_title: Option<String>,
    pub(super) config: HashMap<String, String>,
    /// Lines after frontmatter/directives/whole-line comments, preserving leading indentation!
    pub(super) raw_lines: Vec<String>,
    /// One-based, relative to the original diagram source (including its header).
    source_lines: Vec<usize>,
}

pub(super) fn preprocess(source: &str) -> Result<Preprocessed, String> {
    let mut out = Preprocessed::default();
    let normalized = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    // 1. Optional leading YAML frontmatter (`---` ... `---`, allowing leading horizontal spaces).
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut idx = 0;
    while idx < lines.len() && lines[idx].trim().is_empty() {
        idx += 1;
    }
    if idx < lines.len() && lines[idx].trim() == "---" {
        if let Some(end_rel) = lines[idx + 1..].iter().position(|l| l.trim() == "---") {
            let fm_lines = &lines[idx + 1..idx + 1 + end_rel];
            parse_frontmatter(fm_lines, &mut out);
            idx = idx + 1 + end_rel + 1;
        }
    }

    // 2. Re-join remainder, strip balanced `%%{init:...}%%` / `%%{initialize:...}%%` directives.
    let body = lines[idx..].join("\n");
    let stripped = strip_directives(&body, &mut out.config)?;

    // 3. Filter whole-line `%%` comments and `accTitle`/`accDescr` while preserving indentation.
    let mut in_acc_descr = false;
    for (row, line) in stripped.split('\n').enumerate() {
        let trimmed = line.trim();
        if in_acc_descr {
            if trimmed.contains('}') {
                in_acc_descr = false;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("accTitle:") {
            let t = clean_label(rest);
            if !t.is_empty() {
                out.acc_title = Some(t);
            }
            continue;
        }
        if trimmed.starts_with("accDescr:") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("accDescr")
            && rest.trim_start().starts_with('{')
        {
            if !rest.contains('}') {
                in_acc_descr = true;
            }
            continue;
        }
        out.raw_lines.push(expand_tabs(line));
        out.source_lines.push(idx + row + 1);
    }
    if in_acc_descr {
        return Err("unterminated accDescr block".into());
    }
    Ok(out)
}

fn expand_tabs(line: &str) -> String {
    if !line.contains('\t') {
        return line.to_owned();
    }
    let mut res = String::with_capacity(line.len() + 8);
    let mut col = 0;
    for ch in line.chars() {
        if ch == '\t' {
            let spaces = 4 - (col % 4);
            for _ in 0..spaces {
                res.push(' ');
            }
            col += spaces;
        } else {
            res.push(ch);
            col += 1;
        }
    }
    res
}

fn parse_frontmatter(lines: &[&str], out: &mut Preprocessed) {
    let raw = lines.join("\n");
    if let Ok(serde_yaml::Value::Mapping(map)) = serde_yaml::from_str::<serde_yaml::Value>(&raw) {
        if let Some(title) = map.get("title").and_then(yaml_scalar)
            && !title.trim().is_empty()
        {
            out.title = Some(title.trim().to_owned());
        }
        flatten_yaml_config(&map, &mut out.config);
        return;
    }
    for &line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim().trim_matches(['"', '\'']).to_owned();
            if key == "title" && !val.is_empty() {
                out.title = Some(val);
            } else if !val.is_empty() {
                out.config.insert(key.to_owned(), val);
            }
        }
    }
}

fn yaml_scalar(value: &serde_yaml::Value) -> Option<String> {
    match value {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn flatten_yaml_config(map: &serde_yaml::Mapping, config: &mut HashMap<String, String>) {
    for (k, v) in map {
        let Some(key) = k.as_str() else { continue };
        match v {
            serde_yaml::Value::Mapping(sub) => flatten_yaml_config(sub, config),
            _ => {
                if key != "title"
                    && let Some(val) = yaml_scalar(v)
                    && !val.is_empty()
                {
                    config.insert(key.to_owned(), val);
                }
            }
        }
    }
}

fn strip_directives(input: &str, config: &mut HashMap<String, String>) -> Result<String, String> {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("%%{") {
        result.push_str(&rest[..pos]);
        let after = &rest[pos + 3..];
        if let Some(end) = after.find("}%%") {
            extract_directive_hints(&after[..end], config);
            // Preserve physical lines even when a single directive spans several.
            result.extend(after[..end].chars().filter(|&ch| ch == '\n'));
            rest = &after[end + 3..];
        } else {
            return Err("unterminated init directive".into());
        }
    }
    result.push_str(rest);
    Ok(result)
}

fn extract_directive_hints(payload: &str, config: &mut HashMap<String, String>) {
    // Lightweight extraction of scalar hints like "mainBranchName": "trunk", "bitsPerRow": 16, etc.
    for key in [
        "mainBranchName",
        "showBranches",
        "showCommitLabel",
        "bitsPerRow",
        "showBits",
        "displayMode",
        "mirrorActors",
        "showSequenceNumbers",
        "ticketBaseUrl",
    ] {
        if let Some(pos) = payload.find(key) {
            let after = &payload[pos + key.len()..];
            if let Some(colon) = after.find(':') {
                let raw = after[colon + 1..].trim_start();
                let val: String = if let Some(q) = raw.strip_prefix('"') {
                    q.chars().take_while(|&c| c != '"').collect()
                } else if let Some(q) = raw.strip_prefix('\'') {
                    q.chars().take_while(|&c| c != '\'').collect()
                } else {
                    raw.chars()
                        .take_while(|c| !matches!(c, ',' | '}' | '\n' | '\r' | ' '))
                        .collect()
                };
                if !val.is_empty() {
                    config.insert(key.to_owned(), val);
                }
            }
        }
    }
}

pub(super) fn wrap_lines(raw: &[String], max_w: Option<usize>) -> Vec<String> {
    let Some(max_w) = max_w else {
        return raw.to_vec();
    };
    let max_w = max_w.max(4);
    raw.iter()
        .flat_map(|line| {
            if line == canvas::SEP_SOLID
                || line == canvas::SEP_DASHED
                || text::width(line) <= max_w
            {
                vec![line.clone()]
            } else {
                text::wrap_plain(line, max_w, text::WrapMode::Words, None)
            }
        })
        .collect()
}

pub(super) fn wrap_str(s: &str, max_w: Option<usize>) -> Vec<String> {
    let raw: Vec<String> = s.split('\n').map(str::to_owned).collect();
    wrap_lines(&raw, max_w)
}

pub(super) fn wrap_row(text: &str, role: Role, limit: usize) -> Vec<Vec<Span>> {
    let clean = text::safe(text);
    let max_w = limit.max(1);
    clean
        .split('\n')
        .flat_map(|part| {
            if part.is_empty() {
                vec![Vec::new()]
            } else if text::width(part) <= max_w {
                vec![vec![Span::styled(part, role)]]
            } else {
                text::wrap_plain(part, max_w, text::WrapMode::Words, None)
                    .into_iter()
                    .map(|s| vec![Span::styled(s, role)])
                    .collect()
            }
        })
        .collect()
}

pub(super) fn prepend_title(
    mut rows: Vec<Vec<Span>>,
    title: Option<&str>,
    limit: usize,
) -> Vec<Vec<Span>> {
    let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) else {
        return rows;
    };
    let mut titled = wrap_row(title, Role::Node, limit);
    for row in &mut titled {
        for span in row {
            span.style.bold = true;
        }
    }
    titled.push(Vec::new());
    titled.append(&mut rows);
    titled
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub(super) fn clean_label(label: &str) -> String {
    let mut s = label.trim().to_owned();
    let mut is_markdown = false;
    // Unwrap Mermaid Markdown string `` "`...`" `` or quoted `"..."`.
    if let Some(inner) = s.strip_prefix("\"`").and_then(|x| x.strip_suffix("`\"")) {
        s = inner.to_owned();
        is_markdown = true;
    } else if let Some(inner) = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        s = inner.to_owned();
    } else if let Some(inner) = s.strip_prefix('`').and_then(|x| x.strip_suffix('`')) {
        s = inner.to_owned();
        is_markdown = true;
    }
    // Normalize explicit breaks (case-insensitive `<br>`, `<br/>`, `<br />`, and `\n`).
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'n' {
            out.push('\n');
            i += 2;
            continue;
        }
        if bytes[i] == b'<'
            && let Some(end) = s[i..].find('>')
        {
            let tag: String = s[i + 1..i + end]
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if tag.eq_ignore_ascii_case("br") || tag.eq_ignore_ascii_case("br/") {
                out.push('\n');
                i += end + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    let decoded = decode_entities(&out);
    if is_markdown {
        strip_inline_markdown(&decoded)
    } else {
        decoded
    }
}

fn strip_inline_markdown(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let mut matched = false;
        for delim in ["***", "**", "__", "~~", "*", "_", "`"] {
            if let Some(after) = rest.strip_prefix(delim)
                && let Some(end) = after.find(delim)
                && end > 0
                && !after[..end].starts_with(char::is_whitespace)
                && !after[..end].ends_with(char::is_whitespace)
            {
                out.push_str(&strip_inline_markdown(&after[..end]));
                rest = &after[end + delim.len()..];
                matched = true;
                break;
            }
        }
        if !matched {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let next_amp = rest.find('&');
        let next_hash = rest.find('#');
        let pos = match (next_amp, next_hash) {
            (Some(a), Some(h)) => a.min(h),
            (Some(a), None) => a,
            (None, Some(h)) => h,
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        if let Some(semi) = tail[1..].find(';')
            && semi <= 12
        {
            let token = &tail[..semi + 2];
            if let Some(decoded) = decode_single_entity(token) {
                out.push_str(&decoded);
                rest = &tail[semi + 2..];
                continue;
            }
        }
        let ch = tail.chars().next().unwrap();
        out.push(ch);
        rest = &tail[ch.len_utf8()..];
    }
    out
}

fn decode_single_entity(token: &str) -> Option<String> {
    let inner = token.strip_suffix(';')?;
    if let Some(body) = inner.strip_prefix('&') {
        match body {
            "amp" => Some("&".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "quot" => Some("\"".into()),
            "apos" => Some("'".into()),
            "nbsp" => Some(" ".into()),
            _ => decode_numeric_entity(body.strip_prefix('#')?),
        }
    } else if let Some(body) = inner.strip_prefix('#') {
        match body {
            "quot" => Some("\"".into()),
            "amp" => Some("&".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "nbsp" => Some(" ".into()),
            _ => decode_numeric_entity(body),
        }
    } else {
        None
    }
}

fn decode_numeric_entity(body: &str) -> Option<String> {
    let code = if let Some(hex) = body.strip_prefix('x').or_else(|| body.strip_prefix('X')) {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        body.parse::<u32>().ok()?
    };
    let ch = char::from_u32(code)?;
    (!ch.is_control() || ch == '\n').then(|| ch.to_string())
}

pub(super) fn statements(line: &str) -> Vec<&str> {
    statements_all(&[line])
}

pub(super) fn statements_all<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    for &line in lines {
        let mut start = 0;
        let mut depth = 0_usize;
        let mut prev_escape = false;
        for (i, ch) in line.char_indices() {
            if prev_escape {
                prev_escape = false;
                continue;
            }
            match ch {
                '\\' if quoted => prev_escape = true,
                '"' => quoted = !quoted,
                '(' | '[' | '{' if !quoted => depth += 1,
                ')' | ']' | '}' if !quoted => depth = depth.saturating_sub(1),
                ';' if !quoted && depth == 0 => {
                    let piece = line[start..i].trim();
                    if !piece.is_empty() {
                        parts.push(piece);
                    }
                    start = i + 1;
                }
                _ => (),
            }
        }
        let tail = if !quoted && depth == 0 {
            line[start..].trim().trim_end_matches(';').trim()
        } else {
            line[start..].trim()
        };
        if !tail.is_empty() {
            parts.push(tail);
        }
    }
    parts
}

pub fn render(source: &str, limit: usize) -> Option<Vec<Vec<Span>>> {
    render_detailed(source, limit).ok()
}

pub fn render_detailed(source: &str, limit: usize) -> Result<Vec<Vec<Span>>, String> {
    render_detailed_with(source, limit, &DiagramGlyphs::default())
}

pub fn render_with(source: &str, limit: usize, glyphs: &DiagramGlyphs) -> Option<Vec<Vec<Span>>> {
    render_detailed_with(source, limit, glyphs).ok()
}

pub fn render_detailed_with(
    source: &str,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Result<Vec<Vec<Span>>, String> {
    render_traced_with(source, limit, glyphs).map(|diagram| diagram.rows)
}

pub fn render_traced_with(
    source: &str,
    limit: usize,
    glyphs: &DiagramGlyphs,
) -> Result<Diagram, String> {
    if source.len() > 48_000 {
        return Err("diagram source exceeds 48 KiB limit".into());
    }
    if limit < 12 {
        return Err(format!("pane too narrow ({limit} cols)"));
    }
    let pre = preprocess(source)?;
    let Some(first_raw) = pre.raw_lines.first() else {
        return Err("empty diagram".into());
    };
    let header = first_raw.trim().trim_end_matches(';').trim();
    let rest_raw: Vec<&str> = pre.raw_lines[1..].iter().map(String::as_str).collect();
    let rest_trimmed: Vec<&str> = rest_raw.iter().map(|s| s.trim()).collect();

    let (name, args) = header
        .split_once(char::is_whitespace)
        .unwrap_or((header, ""));
    let name_lower = name.to_ascii_lowercase();
    let fm_title = pre.title.as_deref();

    // 1. Sequence & ZenUML
    if name == "sequenceDiagram" || name_lower == "zenuml" {
        let rows = sequence::render_family(
            name,
            &rest_raw,
            &pre.source_lines[1..],
            &pre.config,
            limit,
            glyphs,
        )?;
        return Ok(Diagram::plain(prepend_title(rows, fm_title, limit)));
    }

    // 2. Charts (pie, gantt, timeline, journey, quadrantChart, xychart, sankey, radar)
    if let Some(res) = charts::render(name, header, &rest_raw, &pre.config, limit, glyphs) {
        return res.map(|rows| Diagram::plain(prepend_title(rows, fm_title, limit)));
    }

    // 3. Trees / Boards / Protocols / Misc (mindmap, treeView, gitGraph, kanban, packet, treemap,
    //    ishikawa, venn, cynefin, railroad*, info)
    if let Some(res) = trees::render(name, header, &rest_raw, &pre.config, limit, glyphs) {
        return res.map(|rows| Diagram::plain(prepend_title(rows, fm_title, limit)));
    }

    // 4. Architecture / C4 / Block / Requirement / EventModeling / Wardley
    if let Some(res) = arch::render(name, header, &rest_raw, &pre.config, limit, glyphs) {
        return res.map(|rows| Diagram::plain(prepend_title(rows, fm_title, limit)));
    }

    // 5. Graph / UML families (flowchart, graph, flowchart-elk, swimlane-beta, state, class, ER)
    let (family, direction) = match name {
        "flowchart" | "graph" | "flowchart-elk" | "swimlane-beta" | "swimlane" => {
            let dir_str = args.trim();
            let dir = if dir_str.is_empty() {
                Direction::Down
            } else {
                Direction::parse(dir_str)
                    .ok_or_else(|| format!("unsupported direction: {dir_str}"))?
            };
            (Family::Flow, dir)
        }
        "stateDiagram" | "stateDiagram-v2" => (Family::State, Direction::Down),
        "classDiagram" | "classDiagram-v2" => (Family::Class, Direction::Down),
        "erDiagram" => (Family::Er, Direction::Down),
        other => return Err(format!("unsupported diagram: {other}")),
    };
    let stmts = statements_all(&rest_trimmed);
    let graph = Graph::parse(&stmts, family, direction)
        .ok_or_else(|| format!("unsupported {name} syntax"))?;
    let mut diagram = graph.draw(limit, glyphs)?;
    let rows = diagram.rows.len();
    diagram.rows = prepend_title(diagram.rows, fm_title, limit);
    if let Some(trace) = &mut diagram.trace {
        std::sync::Arc::make_mut(trace).shift_rows((diagram.rows.len() - rows) as isize);
    }
    Ok(diagram)
}
