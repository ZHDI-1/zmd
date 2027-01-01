use std::{
    fmt::Write as _,
    ops::Range,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    document::{Anchor, Document, HeadingKey, Kind},
    text,
};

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
    /// Visual selections refer to logical prose bytes, not raw Markdown offsets.
    #[serde(default)]
    pub selection: bool,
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
    let start = text
        .char_indices()
        .rev()
        .nth(max_chars)
        .map_or(0, |(i, ch)| i + ch.len_utf8());
    text[start..].to_owned()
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
        selection: false,
        quote,
        prefix_ctx,
        suffix_ctx,
        quote_hash,
    }
}

impl CommentAnchor {
    /// Capture the selected occurrence before Markdown punctuation and soft
    /// wrapping change the relationship between source bytes and copy bytes.
    pub(crate) fn bind_selection(&mut self, logical: &str, first_byte: usize) {
        self.selection = true;
        let Some(tail) = logical.get(first_byte..) else {
            return;
        };
        let start = logical.len() - tail.trim_start().len();
        if !self.quote.is_empty() && logical[start..].starts_with(&self.quote) {
            let end = start + self.quote.len();
            self.byte_range = Some((start, end));
            self.prefix_ctx = tail_chars(&logical[..start], CONTEXT_CHARS);
            self.suffix_ctx = truncate_chars(&logical[end..], CONTEXT_CHARS);
        }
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
    if doc.source.is_empty() {
        for comment in comments {
            if comment.status != CommentStatus::Resolved {
                comment.status = CommentStatus::Outdated;
                comment.anchor.byte_range = None;
            }
        }
        return;
    }

    for comment in comments {
        if comment.status == CommentStatus::Resolved {
            continue;
        }
        let fallback = || {
            let mut target = Anchor {
                heading: comment.anchor.section.clone(),
                source: comment.anchor.source_start,
                ..Anchor::default()
            };
            if let Some(section) = doc
                .folds
                .iter()
                .find(|f| Some(&f.key) == target.heading.as_ref())
            {
                target.relative = target.source.saturating_sub(*section.lines.start());
            }
            doc.resolve(&target)
        };
        if comment.anchor.quote.is_empty() {
            let resolved = fallback();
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
            .and_then(|(s, e)| find_quote(doc, s, e, &comment.anchor))
            .or_else(|| find_quote(doc, 1, doc.line_count(), &comment.anchor));

        if let Some((start, end, bytes)) = found {
            if comment.anchor.selection {
                comment.anchor.byte_range = bytes;
            }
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
            let resolved = fallback();
            comment.anchor.source_start = resolved;
            comment.anchor.source_end = resolved;
            comment.anchor.byte_range = None;
            comment.status = CommentStatus::Outdated;
        }
    }
}

/// Whitespace can expand to any number of physical lines. Match in the
/// original string so both ends point to real bytes, even on a soft break.
fn best_match(text: &str, anchor: &CommentAnchor) -> Option<(usize, Range<usize>)> {
    let mut words = anchor.quote.split_whitespace();
    let first = words.next()?;
    let mut best = None;
    let mut offset = 0;
    while let Some(relative) = text[offset..].find(first) {
        let start = offset + relative;
        // Advance one character, not one word, to retain overlapping hits.
        offset = start + first.chars().next()?.len_utf8();
        let mut tail = &text[start + first.len()..];
        if !words.clone().all(|word| {
            let trimmed = tail.trim_start();
            if trimmed.len() == tail.len() {
                return false;
            }
            let Some(rest) = trimmed.strip_prefix(word) else {
                return false;
            };
            tail = rest;
            true
        }) {
            continue;
        }
        let score = context_score(&text[..start], tail, &anchor.prefix_ctx, &anchor.suffix_ctx);
        if best.as_ref().is_none_or(|(prev, _)| score > *prev) {
            best = Some((score, start..text.len() - tail.len()));
        }
    }
    best
}

type QuoteLocation = (usize, usize, Option<(usize, usize)>);

fn find_quote(
    doc: &Document,
    start: usize,
    end: usize,
    anchor: &CommentAnchor,
) -> Option<QuoteLocation> {
    // Visual prose copies omit markup, link destinations and decorative glyphs.
    // Use the same logical text as CopyLine::Text, including for folded blocks.
    if anchor.selection {
        let mut best = None;
        for block in &doc.blocks {
            let Kind::Prose(spans) = &block.kind else {
                continue;
            };
            if block.source > end
                || (block.source < start && !spans.iter().any(|s| s.source >= start))
            {
                continue;
            }
            let logical = text::safe(&text::plain(spans));
            let Some((score, bytes)) = best_match(&logical, anchor) else {
                continue;
            };
            if best.as_ref().is_some_and(|(prev, _)| score <= *prev) {
                continue;
            }
            let source_at = |byte: usize| {
                let mut next = 0;
                for span in spans.iter().filter(|s| !s.decoration) {
                    next += text::safe(&span.text).len();
                    if byte < next {
                        return if span.source == 0 {
                            block.source
                        } else {
                            span.source
                        };
                    }
                }
                block.source
            };
            let first = source_at(bytes.start);
            let last = source_at(bytes.end - 1).max(first);
            if first >= start && last <= end {
                best = Some((score, (first, last, Some((bytes.start, bytes.end)))));
                if score == anchor.prefix_ctx.chars().count() + anchor.suffix_ctx.chars().count() {
                    break;
                }
            }
        }
        if let Some((_, location)) = best {
            return Some(location);
        }
    }
    let source = doc.source_range(start, end);
    let (_, hit) = best_match(source, anchor)?;
    let first = start + source[..hit.start].matches('\n').count();
    let last = first + source[hit].matches('\n').count();
    Some((first, last, None))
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
    fn normalized_quotes_report_actual_start_and_end_lines() {
        let doc =
            Document::parse("# Intro\n\nlead\n\n   中间\t  alpha\nbeta\ngamma\ndelta\n".into());
        let anchor = build_anchor(&doc, 5, 8, "中间 alpha beta gamma delta".into(), None);
        assert_eq!(
            find_quote(&doc, 1, doc.line_count(), &anchor),
            Some((5, 8, None))
        );
        assert_eq!(find_quote(&doc, 1, 7, &anchor), None);
    }

    #[test]
    fn selection_matches_semantic_text_across_markup_and_recovers_after_revert() {
        let doc = Document::parse("Open **one** [ticket](url) first.\n".into());
        let mut anchor = build_anchor(&doc, 1, 1, "one ticket".into(), None);
        anchor.bind_selection("Open one ticket first.", 5);
        let mut comment = ReviewComment {
            id: "1".into(),
            kind: CommentKind::Comment,
            status: CommentStatus::Open,
            anchor,
            body: "Fix.".into(),
            created_at: 0,
            updated_at: 0,
        };
        let changed = Document::parse("Replacement.\n".into());
        relocate_comments(&changed, std::slice::from_mut(&mut comment));
        assert_eq!(comment.status, CommentStatus::Outdated);
        assert_eq!(comment.anchor.byte_range, None);
        relocate_comments(&doc, std::slice::from_mut(&mut comment));
        assert_eq!(comment.status, CommentStatus::Open);
        assert_eq!(comment.anchor.byte_range, Some((5, 15)));
        let mut old = serde_json::to_value(&comment.anchor).unwrap();
        old.as_object_mut().unwrap().remove("selection");
        assert!(
            !serde_json::from_value::<CommentAnchor>(old)
                .unwrap()
                .selection
        );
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
