use std::{
    fmt::Write as _,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::document::{Anchor, Document, HeadingKey};

pub const MAX_COMMENT_CHARS: usize = 5_000;
pub const WARN_COMMENT_CHARS: usize = 4_500;
pub const MAX_QUOTE_CHARS: usize = 600;
pub const CONTEXT_CHARS: usize = 48;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommentKind {
    #[default]
    Comment,
    Issue,
    Suggestion,
    Question,
    Nit,
    Delete,
}

impl CommentKind {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Comment => None,
            Self::Issue => Some("issue"),
            Self::Suggestion => Some("suggestion"),
            Self::Question => Some("question"),
            Self::Nit => Some("nit"),
            Self::Delete => Some("delete"),
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::Comment => Self::Issue,
            Self::Issue => Self::Suggestion,
            Self::Suggestion => Self::Question,
            Self::Question => Self::Nit,
            Self::Nit => Self::Comment,
            Self::Delete => Self::Comment,
        }
    }

    pub fn from_digit(digit: char) -> Option<Self> {
        match digit {
            '1' => Some(Self::Comment),
            '2' => Some(Self::Issue),
            '3' => Some(Self::Suggestion),
            '4' => Some(Self::Question),
            '5' => Some(Self::Nit),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommentStatus {
    #[default]
    Open,
    Outdated,
    Resolved,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommentAnchor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<HeadingKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub section_trail: Vec<String>,
    pub source_start: usize,
    pub source_end: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byte_range: Option<(usize, usize)>,
    pub quote: String,
    #[serde(default)]
    pub prefix_ctx: String,
    #[serde(default)]
    pub suffix_ctx: String,
    pub quote_hash: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: String,
    #[serde(default)]
    pub kind: CommentKind,
    #[serde(default)]
    pub status: CommentStatus,
    pub anchor: CommentAnchor,
    pub body: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

pub fn quote_hash(quote: &str) -> String {
    let digest = Sha256::digest(normalize_ws(quote).as_bytes());
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn new_comment_id(existing: &[ReviewComment]) -> String {
    let base = now_ms();
    for salt in 0u64..1024 {
        let digest = Sha256::digest(format!("{base}:{salt}:{}", existing.len()).as_bytes());
        let mut id = String::with_capacity(8);
        for byte in &digest[..4] {
            let _ = write!(id, "{byte:02x}");
        }
        if existing.iter().all(|c| c.id != id) {
            return id;
        }
    }
    format!("c{:07x}", existing.len() + 1)
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub fn tail_chars(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(max_chars);
    chars[start..].iter().collect()
}

pub fn build_anchor(
    doc: &Document,
    source_start: usize,
    source_end: usize,
    quote: String,
    byte_range: Option<(usize, usize)>,
) -> CommentAnchor {
    let source_start = source_start.max(1);
    let source_end = source_end.max(source_start);
    let section_id = section_for_line(doc, source_start);
    let section = section_id.map(|id| doc.folds[doc.sections[id].fold].key.clone());
    let section_trail = section_id.map_or_else(Vec::new, |id| section_trail(doc, id));

    let quote = truncate_chars(quote.trim(), MAX_QUOTE_CHARS);
    let full = doc.source_range(source_start, source_end);
    let (prefix_ctx, suffix_ctx) = extract_context(full, &quote);
    let quote_hash = quote_hash(&quote);

    CommentAnchor {
        section,
        section_trail,
        source_start,
        source_end,
        byte_range,
        quote,
        prefix_ctx,
        suffix_ctx,
        quote_hash,
    }
}

fn section_for_line(doc: &Document, line: usize) -> Option<usize> {
    doc.sections
        .iter()
        .enumerate()
        .rev()
        .find(|(_, sec)| *doc.folds[sec.fold].lines.start() <= line)
        .map(|(idx, _)| idx)
}

fn section_trail(doc: &Document, id: usize) -> Vec<String> {
    let mut trail = Vec::new();
    let mut cur = Some(id);
    while let Some(idx) = cur {
        let sec = &doc.sections[idx];
        trail.push(doc.folds[sec.fold].title.clone());
        cur = sec.parent;
    }
    trail.reverse();
    trail
}

fn extract_context(haystack: &str, needle: &str) -> (String, String) {
    if needle.is_empty() {
        return (String::new(), String::new());
    }
    if let Some(pos) = haystack.find(needle) {
        let pre = tail_chars(&haystack[..pos], CONTEXT_CHARS);
        let suf = truncate_chars(&haystack[pos + needle.len()..], CONTEXT_CHARS);
        return (pre, suf);
    }
    (String::new(), String::new())
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Re-anchor all non-resolved comments against the current document.
///
/// - Level 1: exact quote inside the same section (disambiguated by prefix/suffix context)
/// - Level 2: exact quote anywhere in the document (disambiguated by context)
/// - Level 3: fallback to `Document::resolve(&Anchor)` and mark as `Outdated`
pub fn relocate_comments(doc: &Document, comments: &mut [ReviewComment]) {
    let lines: Vec<&str> = doc.source.lines().collect();
    if lines.is_empty() {
        for comment in comments {
            if comment.status != CommentStatus::Resolved {
                comment.status = CommentStatus::Outdated;
            }
        }
        return;
    }

    for comment in comments {
        if comment.status == CommentStatus::Resolved {
            continue;
        }
        if comment.anchor.quote.is_empty() {
            let resolved = doc.resolve(&Anchor {
                heading: comment.anchor.section.clone(),
                source: comment.anchor.source_start,
                relative: 0,
                context: String::new(),
            });
            comment.anchor.source_start = resolved;
            comment.anchor.source_end = resolved;
            continue;
        }

        // Level 1: search inside the same section range
        let sec_range = comment.anchor.section.as_ref().and_then(|key| {
            doc.folds
                .iter()
                .find(|fold| &fold.key == key)
                .map(|fold| (*fold.lines.start(), *fold.lines.end()))
        });
        let found = sec_range
            .and_then(|(s, e)| {
                find_quote_in_lines(
                    &lines,
                    s,
                    e,
                    &comment.anchor.quote,
                    &comment.anchor.prefix_ctx,
                    &comment.anchor.suffix_ctx,
                )
            })
            // Level 2: search entire document
            .or_else(|| {
                find_quote_in_lines(
                    &lines,
                    1,
                    lines.len(),
                    &comment.anchor.quote,
                    &comment.anchor.prefix_ctx,
                    &comment.anchor.suffix_ctx,
                )
            });

        if let Some((start, end)) = found {
            comment.anchor.source_start = start;
            comment.anchor.source_end = end;
            let section_id = section_for_line(doc, start);
            comment.anchor.section =
                section_id.map(|id| doc.folds[doc.sections[id].fold].key.clone());
            comment.anchor.section_trail =
                section_id.map_or_else(Vec::new, |id| section_trail(doc, id));
            if comment.status == CommentStatus::Outdated {
                comment.status = CommentStatus::Open;
            }
        } else {
            // Level 3: quote disappeared or changed -> fallback anchor + mark Outdated
            let resolved = doc.resolve(&Anchor {
                heading: comment.anchor.section.clone(),
                source: comment.anchor.source_start,
                relative: 0,
                context: String::new(),
            });
            comment.anchor.source_start = resolved;
            comment.anchor.source_end = resolved;
            comment.anchor.byte_range = None;
            comment.status = CommentStatus::Outdated;
        }
    }
}

fn find_quote_in_lines(
    lines: &[&str],
    start_line: usize,
    end_line: usize,
    quote: &str,
    prefix_ctx: &str,
    suffix_ctx: &str,
) -> Option<(usize, usize)> {
    let start_idx = start_line.saturating_sub(1).min(lines.len());
    let end_idx = end_line.min(lines.len());
    if start_idx >= end_idx {
        return None;
    }

    let mut joined = String::new();
    let mut line_starts = Vec::with_capacity(end_idx - start_idx);
    for (offset, line) in lines[start_idx..end_idx].iter().enumerate() {
        if offset > 0 {
            joined.push('\n');
        }
        line_starts.push(joined.len());
        joined.push_str(line);
    }

    // Try exact match first
    let mut best: Option<(usize, usize, usize)> = None; // (score, start_line, end_line)
    let mut search_from = 0;
    while let Some(rel) = joined[search_from..].find(quote) {
        let pos = search_from + rel;
        let end_pos = pos + quote.len();
        let score = context_score(&joined[..pos], &joined[end_pos..], prefix_ctx, suffix_ctx);
        let s_line = start_idx + 1 + line_for_byte(&line_starts, pos);
        let e_line = start_idx + 1 + line_for_byte(&line_starts, end_pos.saturating_sub(1));
        if best.is_none_or(|(best_score, _, _)| score > best_score) {
            best = Some((score, s_line, e_line));
        }
        search_from = pos + quote.chars().next().map_or(1, char::len_utf8);
        if search_from >= joined.len() {
            break;
        }
    }
    if let Some((_, s, e)) = best {
        return Some((s, e));
    }

    // Fallback: whitespace-normalized match for wrapped paragraphs
    let norm_quote = normalize_ws(quote);
    if norm_quote.is_empty() {
        return None;
    }
    let quote_lines = quote.lines().count().max(1);
    let window = (quote_lines + 2).min(end_idx - start_idx);
    for i in start_idx..end_idx {
        let win_end = (i + window).min(end_idx);
        let slice = lines[i..win_end].join(" ");
        if normalize_ws(&slice).contains(&norm_quote) {
            return Some((i + 1, (i + quote_lines).min(end_idx)));
        }
    }
    None
}

fn line_for_byte(line_starts: &[usize], byte: usize) -> usize {
    match line_starts.binary_search(&byte) {
        Ok(idx) => idx,
        Err(idx) => idx.saturating_sub(1),
    }
}

fn context_score(before: &str, after: &str, prefix_ctx: &str, suffix_ctx: &str) -> usize {
    let pre = before
        .chars()
        .rev()
        .zip(prefix_ctx.chars().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let suf = after
        .chars()
        .zip(suffix_ctx.chars())
        .take_while(|(a, b)| a == b)
        .count();
    pre + suf
}

/// Format active comments as structured Markdown ready to paste to an AI agent.
pub fn format_export_markdown(
    display_path: &str,
    comments: &[ReviewComment],
    include_outdated: bool,
) -> Option<String> {
    let mut selected: Vec<&ReviewComment> = comments
        .iter()
        .filter(|c| match c.status {
            CommentStatus::Open => true,
            CommentStatus::Outdated => include_outdated,
            CommentStatus::Resolved => false,
        })
        .collect();
    if selected.is_empty() {
        return None;
    }
    selected.sort_by_key(|c| (c.anchor.source_start, c.anchor.source_end, c.created_at));

    let mut out = String::new();
    let _ = writeln!(out, "# Review Feedback: {display_path}\n");
    for (idx, comment) in selected.iter().enumerate() {
        let num = idx + 1;
        let _ = write!(out, "{num}. ");
        if let Some(label) = comment.kind.label() {
            let _ = write!(out, "**[{label}]** ");
        }
        if comment.status == CommentStatus::Outdated {
            let _ = write!(out, "*(outdated)* ");
        }
        if !comment.anchor.section_trail.is_empty() {
            let _ = write!(out, "`{}` ", comment.anchor.section_trail.join(" > "));
        }
        if comment.anchor.source_start == comment.anchor.source_end {
            let _ = writeln!(out, "(L{})", comment.anchor.source_start);
        } else {
            let _ = writeln!(
                out,
                "(L{}-L{})",
                comment.anchor.source_start, comment.anchor.source_end
            );
        }
        if !comment.anchor.quote.is_empty() {
            for line in comment.anchor.quote.lines().take(5) {
                let _ = writeln!(out, "   > {line}");
            }
            out.push('\n');
        }
        for line in comment.body.lines() {
            let _ = writeln!(out, "   {line}");
        }
        out.push('\n');
    }
    Some(out.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relocate_tracks_shifted_lines_and_marks_edited_quote_outdated() {
        let doc1 = Document::parse(
            "# Architecture\n\nThe worker writes directly to the shared buffer.\n\n# API\n\nfn open(path: String)\n"
                .into(),
        );
        let anchor = build_anchor(
            &doc1,
            3,
            3,
            "writes directly to the shared buffer".into(),
            None,
        );
        let mut comments = vec![ReviewComment {
            id: "abcd1234".into(),
            kind: CommentKind::Issue,
            status: CommentStatus::Open,
            anchor,
            body: "Use a channel instead.".into(),
            created_at: 1,
            updated_at: 1,
        }];

        // Shift lines down by inserting a new section above
        let doc2 = Document::parse(
            "# Intro\n\nAdded preface.\n\n# Architecture\n\nThe worker writes directly to the shared buffer.\n\n# API\n\nfn open(path: String)\n"
                .into(),
        );
        relocate_comments(&doc2, &mut comments);
        assert_eq!(comments[0].status, CommentStatus::Open);
        assert_eq!(comments[0].anchor.source_start, 7);

        // AI rewrites the quoted text -> automatically marked Outdated
        let doc3 = Document::parse(
            "# Intro\n\nAdded preface.\n\n# Architecture\n\nThe worker sends messages over a bounded channel.\n"
                .into(),
        );
        relocate_comments(&doc3, &mut comments);
        assert_eq!(comments[0].status, CommentStatus::Outdated);

        // If reverted, automatically recovers back to Open
        relocate_comments(&doc2, &mut comments);
        assert_eq!(comments[0].status, CommentStatus::Open);
    }

    #[test]
    fn export_formats_sorted_open_comments_as_markdown() {
        let doc = Document::parse("# Arch\n\nLine A\n\n## API\n\nfn open(path: String)\n".into());
        let c1 = ReviewComment {
            id: "1".into(),
            kind: CommentKind::Suggestion,
            status: CommentStatus::Open,
            anchor: build_anchor(&doc, 7, 7, "fn open(path: String)".into(), None),
            body: "Use impl AsRef<Path>.".into(),
            created_at: 10,
            updated_at: 10,
        };
        let c2 = ReviewComment {
            id: "2".into(),
            kind: CommentKind::Issue,
            status: CommentStatus::Open,
            anchor: build_anchor(&doc, 3, 3, "Line A".into(), None),
            body: "Clarify ownership.".into(),
            created_at: 20,
            updated_at: 20,
        };
        let resolved = ReviewComment {
            id: "3".into(),
            kind: CommentKind::Comment,
            status: CommentStatus::Resolved,
            anchor: build_anchor(&doc, 1, 1, "Arch".into(), None),
            body: "Done.".into(),
            created_at: 5,
            updated_at: 5,
        };
        let md = format_export_markdown("docs/design.md", &[c1, c2, resolved], false).unwrap();
        assert!(md.starts_with("# Review Feedback: docs/design.md"));
        assert!(md.contains("1. **[issue]** `Arch` (L3)"));
        assert!(md.contains("2. **[suggestion]** `Arch > API` (L7)"));
        assert!(!md.contains("Done."));
    }
}
