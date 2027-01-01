pub(crate) mod widths;
mod wrapping;
pub(crate) use wrapping::{WrapMode, wrap_plain};

use std::{
    borrow::Cow,
    num::NonZeroU32,
    ops::{Deref, Range},
    sync::Arc,
};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{char_tables, theme::Role};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Style {
    pub role: Role,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub highlight: bool,
}

impl Style {
    pub fn role(role: Role) -> Self {
        Self {
            role,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    Link(String),
    Wiki(String),
    Embed(String),
    Footnote(String),
}

impl Target {
    pub fn label(&self) -> &str {
        match self {
            Self::Link(s) | Self::Wiki(s) | Self::Embed(s) | Self::Footnote(s) => s,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MediaKind {
    Image { alt: String, url: String },
    EmbedImage { label: String },
    EmbedDoc { label: String },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub target: Option<Target>,
    pub link_id: Option<usize>,
    pub title: Option<String>,
    pub spoiler: Option<usize>,
    pub media: Option<MediaKind>,
    pub source: usize,
    pub decoration: bool,
}

impl Span {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    pub fn styled(text: impl Into<String>, role: Role) -> Self {
        Self {
            style: Style::role(role),
            ..Self::new(text)
        }
    }

    pub fn decoration(text: impl Into<String>, role: Role) -> Self {
        Self {
            decoration: true,
            ..Self::styled(text, role)
        }
    }
}

#[derive(Clone)]
pub struct GlyphText(GlyphStorage);

#[derive(Clone)]
enum GlyphStorage {
    Inline { bytes: [u8; 15], len: u8 },
    Shared(Arc<str>),
}

impl GlyphText {
    pub fn as_str(&self) -> &str {
        match &self.0 {
            GlyphStorage::Inline { bytes, len } => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).expect("inline glyph is UTF-8")
            }
            GlyphStorage::Shared(text) => text,
        }
    }
}

impl From<&str> for GlyphText {
    fn from(text: &str) -> Self {
        let storage = if text.len() <= 15 {
            let mut bytes = [0; 15];
            bytes[..text.len()].copy_from_slice(text.as_bytes());
            GlyphStorage::Inline {
                bytes,
                len: text.len() as u8,
            }
        } else {
            GlyphStorage::Shared(Arc::from(text))
        };
        Self(storage)
    }
}

impl Deref for GlyphText {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for GlyphText {
    fn as_ref(&self) -> &str {
        self
    }
}

impl PartialEq<&str> for GlyphText {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl std::fmt::Debug for GlyphText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(f)
    }
}

#[derive(Debug)]
struct GlyphMetadata {
    target: Option<Arc<Target>>,
    link_id: Option<usize>,
    title: Option<Arc<str>>,
    spoiler: Option<usize>,
}

impl GlyphMetadata {
    fn from_span(span: &Span) -> Option<Arc<Self>> {
        (span.target.is_some() || span.title.is_some() || span.spoiler.is_some()).then(|| {
            Arc::new(Self {
                target: span.target.clone().map(Arc::new),
                link_id: span.link_id,
                title: span.title.as_deref().map(Arc::from),
                spoiler: span.spoiler,
            })
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CopyBytes {
    start: u32,
    end: NonZeroU32,
}

impl CopyBytes {
    fn new(start: usize, end: usize) -> Option<Self> {
        Some(Self {
            start: u32::try_from(start).ok()?,
            end: NonZeroU32::new(u32::try_from(end).ok()?)?,
        })
    }

    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end.get() as usize
    }
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub text: GlyphText,
    pub style: Style,
    pub copy: Option<CopyBytes>,
    metadata: Option<Arc<GlyphMetadata>>,
    source: u32,
    width: u16,
    kind: GlyphKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GlyphKind {
    Text,
    VirtualSpace,
    SoftBreak,
}

impl Glyph {
    pub fn width(&self) -> usize {
        usize::from(self.width)
    }

    pub(crate) fn set_width(&mut self, width: usize) {
        self.width = u16::try_from(width).unwrap_or(u16::MAX);
    }

    pub fn source(&self) -> usize {
        self.source as usize
    }

    pub fn copy_range(&self) -> Option<Range<usize>> {
        self.copy.map(CopyBytes::range)
    }

    pub fn target(&self) -> Option<&Target> {
        if self.kind == GlyphKind::VirtualSpace {
            return None;
        }
        self.metadata.as_ref()?.target.as_deref()
    }

    pub fn link_id(&self) -> Option<usize> {
        if self.kind == GlyphKind::VirtualSpace {
            return None;
        }
        self.metadata.as_ref()?.link_id
    }

    pub fn title(&self) -> Option<&str> {
        if self.kind == GlyphKind::VirtualSpace {
            return None;
        }
        self.metadata.as_ref()?.title.as_deref()
    }

    pub fn spoiler(&self) -> Option<usize> {
        self.metadata.as_ref()?.spoiler
    }
}

pub fn grapheme_width(grapheme: &str) -> usize {
    if matches!(grapheme.as_bytes(), [b' '..=b'~']) {
        return 1;
    }
    let base = grapheme.width();
    if grapheme.len() >= 3
        && grapheme
            .chars()
            .any(|c| matches!(c, '\u{ff9e}' | '\u{ff9f}'))
    {
        base.max(
            grapheme
                .chars()
                .map(|c| {
                    use unicode_width::UnicodeWidthChar;
                    c.width().unwrap_or(0)
                })
                .sum(),
        )
    } else {
        base
    }
}

pub fn width(s: &str) -> usize {
    if s.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
        return s.len();
    }
    s.graphemes(true).map(grapheme_width).sum()
}

pub fn clip(s: &str, limit: usize) -> &str {
    let mut used = 0;
    let mut end = 0;
    for (at, g) in s.grapheme_indices(true) {
        used += grapheme_width(g);
        if used > limit {
            break;
        }
        end = at + g.len();
    }
    &s[..end]
}

fn bidi_control(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn replace_control(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t')) || matches!(c, '\u{2028}' | '\u{2029}')
}

fn safe_text(s: &str) -> Cow<'_, str> {
    if s.bytes().all(|b| matches!(b, b' '..=b'~' | b'\n' | b'\t'))
        || !s.chars().any(|c| bidi_control(c) || replace_control(c))
    {
        return Cow::Borrowed(s);
    }
    Cow::Owned(
        s.chars()
            .filter(|&c| !bidi_control(c))
            .map(|c| {
                if replace_control(c) {
                    char_tables::REPLACEMENT_CHAR
                } else {
                    c
                }
            })
            .collect(),
    )
}

pub fn safe(s: &str) -> String {
    safe_text(s).into_owned()
}

/// Append payload to a terminal row. Protocol sequences are written separately.
pub fn push_row_text(row: &mut String, text: &str) {
    if !text.chars().any(|c| c.is_control() || bidi_control(c)) {
        row.push_str(text);
        return;
    }
    for c in text.chars().filter(|&c| !bidi_control(c)) {
        row.push(if c.is_control() { ' ' } else { c });
    }
}

pub fn cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{2fff}' | '\u{3040}'..='\u{30ff}' |
        '\u{3100}'..='\u{31bf}' | '\u{31f0}'..='\u{31ff}' | '\u{3400}'..='\u{9fff}' |
        '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' |
        '\u{ff66}'..='\u{ff9f}' | '\u{1b000}'..='\u{1b2ff}' | '\u{20000}'..='\u{3ffff}')
}

pub fn plain(spans: &[Span]) -> String {
    spans
        .iter()
        .filter(|span| !span.decoration)
        .map(|span| span.text.as_str())
        .collect()
}

pub fn glyphs(spans: &[Span], pangu: bool) -> Vec<Glyph> {
    let mut at = 0;
    let single;
    let mut ranges = Vec::new();
    let (display, offsets) = if let [span] = spans {
        let display = safe_text(&span.text);
        single = [(0..display.len(), span)];
        (display, single.as_slice())
    } else {
        let mut display = String::new();
        ranges.reserve(spans.len());
        for span in spans {
            let from = display.len();
            display.push_str(&safe_text(&span.text));
            if from != display.len() {
                ranges.push((from..display.len(), span));
            }
        }
        (Cow::Owned(display), ranges.as_slice())
    };
    let capacity = if display.is_ascii() {
        display.len()
    } else if display.len() > 1024 {
        display.graphemes(true).count()
    } else {
        display.len().div_ceil(2)
    };
    let mut output: Vec<Glyph> = Vec::with_capacity(capacity);
    let mut span_idx = 0;
    let mut metadata = offsets
        .first()
        .and_then(|(_, span)| GlyphMetadata::from_span(span));
    for (start, g) in display.grapheme_indices(true) {
        let previous_span = span_idx;
        while offsets[span_idx].0.end <= start {
            span_idx += 1;
        }
        let end = start + g.len();
        let (range, span) = &offsets[span_idx];
        if previous_span != span_idx {
            metadata = GlyphMetadata::from_span(span);
        }
        let real_bytes = if end <= range.end {
            if span.decoration { 0 } else { g.len() }
        } else {
            offsets[span_idx..]
                .iter()
                .take_while(|(range, _)| range.start < end)
                .filter(|(_, span)| !span.decoration)
                .map(|(range, _)| range.end.min(end) - range.start.max(start))
                .sum()
        };
        let copy = if real_bytes > 0 {
            CopyBytes::new(at, at + real_bytes)
        } else {
            None
        };
        at += real_bytes;
        let kind = if matches!(g, "\u{00ad}" | "\u{200b}") {
            GlyphKind::SoftBreak
        } else {
            GlyphKind::Text
        };
        let shown = match g {
            "\t" => " ",
            "\u{00ad}" => "",
            _ => g,
        };
        let mut glyph = Glyph {
            text: shown.into(),
            width: 0,
            style: span.style,
            metadata: metadata.clone(),
            copy,
            source: u32::try_from(span.source).unwrap_or(u32::MAX),
            kind,
        };
        glyph.set_width(grapheme_width(shown));
        if pangu && let Some(last) = output.last() {
            let a = first(last);
            let b = first(&glyph);
            if ((cjk(a) && b.is_ascii_alphanumeric()) || (cjk(b) && a.is_ascii_alphanumeric()))
                && !(last.target() == glyph.target()
                    && last
                        .target()
                        .is_some_and(|target| target.label() == span.text))
            {
                output.push(Glyph {
                    text: " ".into(),
                    width: 1,
                    style: last.style,
                    metadata: last
                        .metadata
                        .clone()
                        .filter(|_| last.spoiler().is_some() && last.spoiler() == glyph.spoiler()),
                    copy: None,
                    source: glyph.source,
                    kind: GlyphKind::VirtualSpace,
                });
            }
        }
        output.push(glyph);
    }
    output
}

fn first(glyph: &Glyph) -> char {
    glyph.text.chars().next().unwrap_or('\0')
}

fn wrapping_space(c: char) -> bool {
    c.is_whitespace() && !char_tables::is_non_breaking_space(c)
}

fn breakable(before: &Glyph, after: &Glyph) -> bool {
    let (a, b) = (first(before), first(after));
    if char_tables::is_kinsoku_no_start(b)
        || char_tables::is_kinsoku_no_end(a)
        || char_tables::is_non_breaking_space(a)
        || char_tables::is_non_breaking_space(b)
    {
        return false;
    }
    let url_break = matches!(a, '/' | '?' | '&' | '=' | '_' | '-' | '.' | '#');
    before.kind != GlyphKind::Text
        || after.kind == GlyphKind::VirtualSpace
        || wrapping_space(a)
        || wrapping_space(b)
        || cjk(a)
        || cjk(b)
        || (url_break && before.target().is_none())
}

fn url_ranges(items: &[Glyph]) -> Vec<(usize, Range<usize>)> {
    let mut urls = Vec::new();
    let mut start = 0;
    let mut candidate = false;
    for end in 0..=items.len() {
        if end < items.len() && !wrapping_space(first(&items[end])) {
            candidate |= matches!(first(&items[end]), '.' | '/');
            continue;
        }
        if !candidate {
            start = end + 1;
            continue;
        }
        candidate = false;
        let word: String = items[start..end].iter().map(|g| g.text.as_str()).collect();
        if let Some(scheme) = ["https://", "http://", "ftp://", "www."]
            .iter()
            .find_map(|s| word.find(s))
        {
            let mut byte = 0;
            if let Some(offset) = items[start..end].iter().position(|glyph| {
                let current = byte;
                byte += glyph.text.len();
                current == scheme
            }) {
                let url = start + offset..end;
                urls.push((items[url.clone()].iter().map(|g| g.width()).sum(), url));
            }
        }
        start = end + 1;
    }
    urls
}

pub fn wrap(items: &[Glyph], limit: usize) -> Vec<Range<usize>> {
    let limit = limit.max(1);
    let mut lines = Vec::new();
    let mut from = 0;
    let mut url_idx = 0;
    let urls = url_ranges(items);
    while from < items.len() {
        if items[from].text == "\n" {
            lines.push(from..from);
            from += 1;
            if from == items.len() {
                lines.push(from..from);
            }
            continue;
        }
        let mut to = from;
        let mut used = 0;
        let mut split = None;
        while to < items.len() && items[to].text != "\n" {
            if to > from {
                while urls.get(url_idx).is_some_and(|(_, range)| range.end <= to) {
                    url_idx += 1;
                }
                let natural = match urls.get(url_idx) {
                    Some((_, range)) if to == range.start => {
                        !char_tables::is_kinsoku_no_start(first(&items[to]))
                    }
                    Some((url_width, range)) if range.contains(&to) => {
                        *url_width > limit
                            && (items[to - 1].kind == GlyphKind::SoftBreak
                                || "/?&=_-.#".contains(first(&items[to - 1])))
                    }
                    _ => breakable(&items[to - 1], &items[to]),
                };
                if natural {
                    split = Some(to);
                }
                if used + items[to].width() > limit {
                    if let Some(boundary) = split {
                        to = boundary;
                    } else if char_tables::is_kinsoku_no_start(first(&items[to]))
                        || char_tables::is_kinsoku_no_end(first(&items[to - 1]))
                    {
                        // Find a fitting break before the punctuation pair even inside an
                        // otherwise unbreakable token. A run of punctuation can leave no
                        // legal break, so retain the widest fitting prefix in that case.
                        to = (from + 1..to)
                            .rev()
                            .find(|&boundary| {
                                !char_tables::is_kinsoku_no_end(first(&items[boundary - 1]))
                                    && !char_tables::is_kinsoku_no_start(first(&items[boundary]))
                            })
                            .unwrap_or(to);
                    }
                    break;
                }
            }
            used += items[to].width();
            to += 1;
        }
        let mut end = to;
        while end > from && wrapping_space(first(&items[end - 1])) {
            end -= 1;
        }
        lines.push(from..end);
        from = to;
        while from < items.len() && items[from].text != "\n" && wrapping_space(first(&items[from]))
        {
            from += 1;
        }
        if from < items.len() && items[from].text == "\n" {
            from += 1;
            if from == items.len() {
                lines.push(from..from);
            }
        }
        while url_idx > 0 && urls[url_idx - 1].1.end > from {
            url_idx -= 1;
        }
    }
    if lines.is_empty() {
        lines.push(0..0);
    }
    lines
}

pub fn superscript(text: &str) -> Option<String> {
    text.chars().map(char_tables::superscript_char).collect()
}

pub fn subscript(text: &str) -> Option<String> {
    text.chars().map(char_tables::subscript_char).collect()
}

pub fn floor_char_boundary(s: &str, index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    let mut i = index;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_share_link_metadata_and_keep_discretionary_hyphen_copy_bytes() {
        assert!(std::mem::size_of::<Glyph>() <= 56);
        let span = Span {
            target: Some(Target::Link("https://example.org/".to_owned())),
            title: Some("tooltip".to_owned()),
            ..Span::new("ab\u{ad}cde")
        };
        let glyphs = glyphs(&[span], false);
        assert!(std::ptr::eq(
            glyphs[0].target().unwrap(),
            glyphs[5].target().unwrap()
        ));
        assert!(std::ptr::eq(
            glyphs[0].title().unwrap(),
            glyphs[5].title().unwrap()
        ));
        assert_eq!(glyphs[2].text, "");
        assert_eq!(glyphs[2].copy_range(), Some(2..4));
        assert_eq!(wrap(&glyphs, 3), vec![0..3, 3..6]);
    }
}
