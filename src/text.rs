use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::theme::Role;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Style {
    pub role: Role,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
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
    Footnote(String),
}

impl Target {
    pub fn label(&self) -> &str {
        match self {
            Self::Link(s) | Self::Wiki(s) | Self::Footnote(s) => s,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub target: Option<Target>,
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

#[derive(Clone, Debug)]
pub struct Glyph {
    pub text: String,
    pub width: usize,
    pub style: Style,
    pub target: Option<Target>,
    pub copy: Option<Range<usize>>,
    pub source: usize,
    virtual_space: bool,
}

pub fn grapheme_width(grapheme: &str) -> usize {
    let base = grapheme.width();
    if grapheme.chars().count() > 1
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

pub fn safe(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => '�',
            c => c,
        })
        .collect()
}

pub fn cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{2fff}' | '\u{3040}'..='\u{30ff}' |
        '\u{3100}'..='\u{31bf}' | '\u{31f0}'..='\u{31ff}' | '\u{3400}'..='\u{9fff}' |
        '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' |
        '\u{ff66}'..='\u{ff9f}' | '\u{1b000}'..='\u{1b2ff}' | '\u{20000}'..='\u{3ffff}')
}

fn open(c: char) -> bool {
    "（【《「“‘『〈〔〖［｛".contains(c)
}
fn close(c: char) -> bool {
    "。，、；：？！）】》」”’…—』〉〕〗］｝％．～".contains(c)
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
    let mut display = String::new();
    let mut offsets = Vec::with_capacity(spans.len());
    for span in spans {
        let from = display.len();
        display.push_str(&safe(&span.text));
        if from != display.len() {
            offsets.push((from..display.len(), span));
        }
    }
    let mut output: Vec<Glyph> = Vec::new();
    let mut span_idx = 0;
    for (start, g) in display.grapheme_indices(true) {
        while offsets[span_idx].0.end <= start {
            span_idx += 1;
        }
        let end = start + g.len();
        let span = offsets[span_idx].1;
        let real_bytes: usize = offsets[span_idx..]
            .iter()
            .take_while(|(range, _)| range.start < end)
            .filter(|(_, span)| !span.decoration)
            .map(|(range, _)| range.end.min(end) - range.start.max(start))
            .sum();
        let copy = (real_bytes > 0).then_some(at..at + real_bytes);
        at += real_bytes;
        let glyph = Glyph {
            text: if g == "\t" { " ".into() } else { g.into() },
            width: if g == "\t" { 1 } else { grapheme_width(g) },
            style: span.style,
            target: span.target.clone(),
            copy,
            source: span.source,
            virtual_space: false,
        };
        if pangu && let Some(last) = output.last() {
            let a = first(last);
            let b = first(&glyph);
            let inside_url = last.target == glyph.target
                && last
                    .target
                    .as_ref()
                    .is_some_and(|target| target.label() == span.text);
            if !inside_url
                && ((cjk(a) && b.is_ascii_alphanumeric()) || (cjk(b) && a.is_ascii_alphanumeric()))
            {
                output.push(Glyph {
                    text: " ".into(),
                    width: 1,
                    style: last.style,
                    target: None,
                    copy: None,
                    source: glyph.source,
                    virtual_space: true,
                });
            }
        }
        output.push(glyph);
    }
    output
}

fn first(glyph: &Glyph) -> char {
    glyph.text.chars().next().unwrap_or(' ')
}

fn breakable(before: &Glyph, after: &Glyph) -> bool {
    let (a, b) = (first(before), first(after));
    if close(b) || open(a) {
        return false;
    }
    let url_break = matches!(a, '/' | '?' | '&' | '=' | '_' | '-' | '.' | '#');
    before.virtual_space
        || after.virtual_space
        || a.is_whitespace()
        || b.is_whitespace()
        || cjk(a)
        || cjk(b)
        || (url_break && before.target.is_none())
}

fn url_ranges(items: &[Glyph]) -> Vec<(usize, Range<usize>)> {
    let mut urls = Vec::new();
    let mut start = 0;
    for end in 0..=items.len() {
        if end < items.len() && !first(&items[end]).is_whitespace() {
            continue;
        }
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
                urls.push((items[url.clone()].iter().map(|g| g.width).sum(), url));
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
                    Some((url_width, range)) if to == range.start => !close(first(&items[to])),
                    Some((url_width, range)) if range.contains(&to) => {
                        *url_width > limit && "/?&=_-.#".contains(first(&items[to - 1]))
                    }
                    _ => breakable(&items[to - 1], &items[to]),
                };
                if natural {
                    split = Some(to);
                }
                if used + items[to].width > limit {
                    if let Some(boundary) = split {
                        to = boundary;
                    } else if close(first(&items[to])) || open(first(&items[to - 1])) {
                        // Find a fitting break before the punctuation pair even inside an
                        // otherwise unbreakable token. A run of punctuation can leave no
                        // legal break, so retain the widest fitting prefix in that case.
                        to = (from + 1..to)
                            .rev()
                            .find(|&boundary| {
                                !open(first(&items[boundary - 1]))
                                    && !close(first(&items[boundary]))
                            })
                            .unwrap_or(to);
                    }
                    break;
                }
            }
            used += items[to].width;
            to += 1;
        }
        let mut end = to;
        while end > from && first(&items[end - 1]).is_whitespace() {
            end -= 1;
        }
        lines.push(from..end);
        from = to;
        while from < items.len() && items[from].text != "\n" && first(&items[from]).is_whitespace()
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
    translate(
        text,
        "0123456789+-=()inabcdefghjklmoprstuvwxyzABDEGHIJKLMNOPRTUVWαβγδεθφιχ",
        "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁱⁿᵃᵇᶜᵈᵉᶠᵍʰʲᵏˡᵐᵒᵖʳˢᵗᵘᵛʷˣʸᶻᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵅᵝᵞᵟᵋᶿᵠᶥᵡ",
    )
}

pub fn subscript(text: &str) -> Option<String> {
    translate(
        text,
        "0123456789+-=()aehijklmnoprstuvxβγρφχ",
        "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓᵦᵧᵨᵩᵪ",
    )
}

fn translate(text: &str, from: &str, to: &str) -> Option<String> {
    text.chars()
        .map(|c| {
            from.chars()
                .position(|candidate| candidate == c)
                .and_then(|i| to.chars().nth(i))
        })
        .collect()
}
