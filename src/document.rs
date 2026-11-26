use std::{collections::HashMap, ops::RangeInclusive, sync::LazyLock};

use comrak::{
    Anchorizer, Arena, Options,
    nodes::{AstNode, ListType, NodeValue},
    parse_document,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    config::Icons,
    math,
    text::{self, Span, Style, Target},
    theme::Role,
};
pub use comrak::nodes::TableAlignment;

pub type BlockId = usize;
pub type FoldId = usize;
pub type SectionId = usize;

#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct HeadingKey {
    pub title: String,
    pub occurrence: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FoldKind {
    Heading(u8),
    Details,
    Callout,
    Frontmatter,
}

#[derive(Debug)]
pub struct Fold {
    pub key: HeadingKey,
    pub kind: FoldKind,
    pub block: BlockId,
    pub parent: Option<FoldId>,
    pub closed: bool,
    pub lines: RangeInclusive<usize>,
    pub sections: usize,
}

#[derive(Debug)]
pub struct Section {
    pub fold: FoldId,
    pub level: u8,
    pub slug: String,
    pub parent: Option<SectionId>,
}

#[derive(Default, Debug)]
pub struct FoldState(pub HashMap<HeadingKey, bool>);

impl FoldState {
    pub fn closed(&self, fold: &Fold) -> bool {
        self.0.get(&fold.key).copied().unwrap_or(fold.closed)
    }

    pub fn set(&mut self, fold: &Fold, closed: bool) {
        self.0.insert(fold.key.clone(), closed);
    }
}

#[derive(Clone, Debug)]
pub enum Prefix {
    Quote,
    Callout(u8),
    List(String),
}

#[derive(Clone, Copy, Debug)]
pub struct Callout {
    pub name: &'static str,
    pub color: u8,
    pub icon: &'static str,
    pub nerd: &'static str,
    pub ascii: &'static str,
}

impl Callout {
    pub fn icon(self, style: Icons) -> &'static str {
        match style {
            Icons::Unicode => self.icon,
            Icons::Nerd => self.nerd,
            Icons::Ascii => self.ascii,
        }
    }

    pub fn lookup(name: &str) -> Self {
        CALLOUTS
            .iter()
            .find(|item| item.name.eq_ignore_ascii_case(name))
            .copied()
            .unwrap_or(Self {
                name: "Note",
                ..CALLOUTS[0]
            })
    }
}

macro_rules! callout {
    ($name:literal, $color:literal, $icon:literal, $nerd:literal, $ascii:literal) => {
        Callout {
            name: $name,
            color: $color,
            icon: $icon,
            nerd: $nerd,
            ascii: $ascii,
        }
    };
}

pub const CALLOUTS: [Callout; 27] = [
    callout!("Note", 2, "✎", "󰎚", "i"),
    callout!("Tip", 1, "✦", "󰌶", "+"),
    callout!("Important", 3, "◆", "󰓎", "!"),
    callout!("Warning", 4, "▲", "󰀪", "!"),
    callout!("Caution", 0, "⛔", "󰳦", "!"),
    callout!("Abstract", 2, "≡", "󰨸", "="),
    callout!("Summary", 2, "≡", "󰨸", "="),
    callout!("TLDR", 2, "≡", "󰨸", "="),
    callout!("Info", 2, "ⓘ", "󰋽", "i"),
    callout!("Todo", 2, "☐", "󰄱", "-"),
    callout!("Hint", 1, "✦", "󰌶", "+"),
    callout!("Success", 1, "✓", "󰄬", "+"),
    callout!("Check", 1, "✓", "󰄬", "+"),
    callout!("Done", 1, "✓", "󰄬", "+"),
    callout!("Question", 4, "?", "󰘥", "?"),
    callout!("Help", 4, "?", "󰘥", "?"),
    callout!("FAQ", 4, "?", "󰘥", "?"),
    callout!("Attention", 4, "▲", "󰀪", "!"),
    callout!("Failure", 0, "×", "󰅖", "x"),
    callout!("Fail", 0, "×", "󰅖", "x"),
    callout!("Missing", 0, "×", "󰅖", "x"),
    callout!("Danger", 0, "⚡", "󱐋", "!"),
    callout!("Error", 0, "⚡", "󱐋", "!"),
    callout!("Bug", 0, "⚙", "󰃤", "!"),
    callout!("Example", 3, "◇", "󰉹", "*"),
    callout!("Quote", 5, "❝", "󱆨", ">"),
    callout!("Cite", 5, "❝", "󱆨", ">"),
];

#[derive(Clone, Debug)]
pub struct Table {
    pub rows: Vec<Vec<Vec<Span>>>,
    pub aligns: Vec<TableAlignment>,
    pub sources: Vec<usize>,
}

#[derive(Debug)]
pub enum Kind {
    Prose(Vec<Span>),
    Heading {
        level: u8,
        title: Vec<Span>,
    },
    Rule,
    Summary {
        title: String,
        callout: Option<Callout>,
    },
    Properties(Vec<(String, String, usize)>),
    Code {
        language: String,
        file: String,
        text: String,
        first_line: usize,
    },
    Diagram {
        text: String,
        first_line: usize,
    },
    Math {
        text: String,
        first_line: usize,
    },
    Table(Table),
}

impl Kind {
    pub fn snippet(&self) -> Option<&str> {
        match self {
            Self::Code { text, .. } | Self::Diagram { text, .. } | Self::Math { text, .. } => {
                Some(text)
            }
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Block {
    pub kind: Kind,
    pub source: usize,
    pub section: Option<SectionId>,
    pub owner: Option<FoldId>,
    pub fold: Option<FoldId>,
    pub prefixes: Vec<Prefix>,
    pub separated: bool,
}

#[derive(Debug)]
pub struct Footnote {
    pub source: usize,
    pub text: String,
}

#[derive(Debug)]
pub struct Document {
    pub source: String,
    line_starts: Vec<usize>,
    pub blocks: Vec<Block>,
    pub folds: Vec<Fold>,
    pub sections: Vec<Section>,
    pub footnotes: HashMap<String, Footnote>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Anchor {
    pub heading: Option<HeadingKey>,
    pub relative: usize,
    pub source: usize,
    #[serde(default)]
    pub context: String,
}

impl Document {
    pub fn parse(source: String) -> Self {
        let starts: Vec<_> = std::iter::once(0)
            .chain(
                source
                    .match_indices('\n')
                    .map(|(i, _)| i + 1)
                    .filter(|&i| i < source.len()),
            )
            .collect();
        let input = Input::new(&source);
        let mut options = Options::default();
        options.extension.strikethrough = true;
        options.extension.table = true;
        options.extension.tasklist = true;
        options.extension.autolink = true;
        options.extension.footnotes = true;
        options.extension.description_lists = true;
        options.extension.math_dollars = true;
        options.extension.math_code = true;
        options.extension.wikilinks_title_after_pipe = true;
        options.extension.multiline_block_quotes = true;
        let arena = Arena::new();
        let root = parse_document(&arena, &input.text, &options);
        let mut builder = Builder {
            doc: Self {
                source,
                line_starts: starts,
                blocks: Vec::new(),
                folds: Vec::new(),
                sections: Vec::new(),
                footnotes: HashMap::new(),
            },
            input: &input,
            occurrences: HashMap::new(),
            slug: Anchorizer::new(),
        };
        let mut context = Context::default();
        if let Some((title, end, ref values)) = input.frontmatter {
            let fold = builder.fold(
                title.into(),
                FoldKind::Frontmatter,
                &context,
                1..=end,
                false,
            );
            builder.push(
                Kind::Summary {
                    title: title.into(),
                    callout: None,
                },
                1,
                &context,
                Some(fold),
            );
            context.owner = Some(fold);
            builder.push(Kind::Properties(values.clone()), 2, &context, None);
            context.owner = None;
        }
        builder.children(root, context, builder.doc.line_count());
        for i in (0..builder.doc.folds.len()).rev() {
            let fold = &builder.doc.folds[i];
            let headings = fold.sections + usize::from(matches!(fold.kind, FoldKind::Heading(_)));
            if let Some(parent) = fold.parent {
                builder.doc.folds[parent].sections += headings;
            }
        }
        builder.doc
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    pub fn source_range(&self, start: usize, end: usize) -> &str {
        let start = self.line_starts[start.saturating_sub(1).min(self.line_starts.len() - 1)];
        let end = self
            .line_starts
            .get(end)
            .copied()
            .unwrap_or(self.source.len());
        &self.source[start..end.max(start)]
    }

    pub fn section_at(&self, source: usize) -> Option<SectionId> {
        self.sections
            .iter()
            .enumerate()
            .filter(|(_, section)| self.folds[section.fold].lines.contains(&source))
            .max_by_key(|(_, section)| (section.level, self.folds[section.fold].lines.start()))
            .map(|(i, _)| i)
    }

    pub fn anchor(&self, source: usize, section: Option<SectionId>) -> Anchor {
        let section = section.or_else(|| self.section_at(source));
        let (heading, relative) = section.map_or((None, 0), |id| {
            let fold = &self.folds[self.sections[id].fold];
            (
                Some(fold.key.clone()),
                source.saturating_sub(*fold.lines.start()),
            )
        });
        Anchor {
            heading,
            relative,
            source,
            context: self
                .source_range(source, source)
                .trim()
                .chars()
                .take(180)
                .collect(),
        }
    }

    pub fn resolve(&self, anchor: &Anchor) -> usize {
        let section = anchor.heading.as_ref().and_then(|key| {
            self.sections
                .iter()
                .map(|section| &self.folds[section.fold])
                .find(|fold| &fold.key == key)
        });
        let (bounds, guess) = section.map_or((1..=self.line_count(), anchor.source), |fold| {
            (
                fold.lines.clone(),
                (fold.lines.start() + anchor.relative).min(*fold.lines.end()),
            )
        });
        let guess = guess.clamp(*bounds.start(), *bounds.end());
        if anchor.context.is_empty()
            || self
                .source_range(guess, guess)
                .trim()
                .starts_with(&anchor.context)
        {
            return guess;
        }
        bounds
            .filter(|&line| {
                self.source_range(line, line)
                    .trim()
                    .starts_with(&anchor.context)
            })
            .min_by_key(|line| line.abs_diff(guess))
            .unwrap_or(guess)
    }

    pub fn fold_for_line(&self, line: usize) -> Option<FoldId> {
        self.folds
            .iter()
            .enumerate()
            .rfind(|(_, fold)| fold.lines.contains(&line))
            .map(|(i, _)| i)
    }

    pub fn is_under(&self, mut id: FoldId, ancestor: FoldId) -> bool {
        while let Some(parent) = self.folds[id].parent {
            if parent == ancestor {
                return true;
            }
            id = parent;
        }
        false
    }

    pub fn section_chain(&self, mut section: Option<SectionId>) -> Vec<SectionId> {
        let mut chain = Vec::new();
        while let Some(id) = section {
            chain.push(id);
            section = self.sections[id].parent;
        }
        chain.reverse();
        chain
    }
}

#[derive(Clone)]
enum Details {
    Open { title: String, open: bool },
    Close,
}

struct Input {
    text: String,
    original: Vec<usize>,
    details: HashMap<usize, Details>,
    frontmatter: Option<Properties>,
}

static DETAIL_OPEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^ {0,3}<details(?:\s+([^>]*))?>\s*").unwrap());
static DETAIL_CLOSE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^ {0,3}</details\s*>\s*$").unwrap());
static DETAIL_SUMMARY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^\s*<summary(?:\s+[^>]*)?>(.*?)</summary\s*>\s*").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static CALLOUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[!([\w-]+)\]([-+]?)[\t ]*(.*)$").unwrap());

fn quote_prefix(line: &str) -> (&str, &str, usize) {
    let mut tail = line;
    let mut depth = 0;
    loop {
        let trimmed = tail.trim_start_matches(' ');
        if tail.len() - trimmed.len() > 3 {
            break;
        }
        let Some(rest) = trimmed.strip_prefix('>') else {
            break;
        };
        tail = rest.strip_prefix(' ').unwrap_or(rest);
        depth += 1;
    }
    (&line[..line.len() - tail.len()], tail, depth)
}

fn raw_math_delimiter(line: &str) -> bool {
    quote_prefix(line).1.trim() == "$$"
}

fn starts_summary(line: &str) -> bool {
    line.trim_start()
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case("<summary"))
}

impl Input {
    fn new(source: &str) -> Self {
        let lines: Vec<&str> = source
            .split('\n')
            .map(|line| line.trim_end_matches('\r'))
            .collect();
        let mut input = Self {
            text: String::new(),
            original: vec![0],
            details: HashMap::new(),
            frontmatter: properties(&lines),
        };
        let start = input.frontmatter.as_ref().map_or(0, |(_, end, _)| *end);
        let mut fence = None;
        let mut opens: Vec<(usize, usize)> = Vec::new();
        let mut i = start;
        while i < lines.len() {
            let line = lines[i];
            let (quote, inner, depth) = quote_prefix(line);
            if fence.is_some_and(|(_, _, scope)| scope > depth) {
                fence = None;
            }
            let trimmed = inner.trim_start_matches(' ');
            let indent = inner.len() - trimmed.len();
            let marker_prefix = &line[..quote.len() + indent];
            let run = trimmed
                .chars()
                .next()
                .filter(|c| matches!(c, '\u{60}' | '~'))
                .map(|c| (c, trimmed.chars().take_while(|x| *x == c).count()));
            if indent <= 3
                && let Some((c, n)) = run
                && n >= 3
            {
                match fence {
                    None => fence = Some((c, n, depth)),
                    Some((active, len, scope))
                        if active == c
                            && n >= len
                            && depth == scope
                            && trimmed[n..].trim().is_empty() =>
                    {
                        fence = None;
                    }
                    _ => (),
                }
                input.line(line, i + 1);
            } else if fence.is_none()
                && let Some(open) = DETAIL_OPEN.captures(inner)
            {
                let attrs = open.get(1).map_or("", |item| item.as_str());
                let rest = &inner[open.get(0).unwrap().end()..];
                let attrs = attrs
                    .split_ascii_whitespace()
                    .map(|s| s.split('=').next().unwrap_or(""));
                let open_default = attrs
                    .into_iter()
                    .any(|attr| attr.eq_ignore_ascii_case("open"));
                let mut summary = rest.to_owned();
                let summary_start = if rest.is_empty() {
                    let next = (i + 1..lines.len())
                        .take_while(|&idx| quote_prefix(lines[idx]).2 == depth)
                        .find(|&idx| !quote_prefix(lines[idx]).1.trim().is_empty());
                    next.filter(|&idx| starts_summary(quote_prefix(lines[idx]).1))
                        .unwrap_or(i)
                } else {
                    i
                };
                if summary_start != i {
                    summary.push_str(quote_prefix(lines[summary_start]).1);
                }
                let mut after = summary_start;
                if starts_summary(&summary) && !summary.to_ascii_lowercase().contains("</summary") {
                    let stop = (after + 1..lines.len().min(after + 33))
                        .take_while(|&idx| quote_prefix(lines[idx]).2 == depth)
                        .find(|&idx| lines[idx].to_ascii_lowercase().contains("</summary"));
                    if let Some(stop) = stop {
                        for line in &lines[after + 1..=stop] {
                            summary.push('\n');
                            summary.push_str(quote_prefix(line).1);
                        }
                        after = stop;
                    }
                }
                let (title, body) = if let Some(capture) = DETAIL_SUMMARY.captures(&summary) {
                    let label = TAG
                        .replace_all(&capture[1], "")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let label = label
                        .replace("&amp;", "&")
                        .replace("&lt;", "<")
                        .replace("&gt;", ">")
                        .replace("&quot;", "\"");
                    (label, &summary[capture.get(0).unwrap().end()..])
                } else {
                    after = i;
                    ("Details".into(), rest)
                };
                let marker = input.marker(
                    marker_prefix,
                    i + 1,
                    Details::Open {
                        title,
                        open: open_default,
                    },
                );
                let body = body.trim_end();
                let lower = body.to_ascii_lowercase();
                let inline_close = lower.ends_with("</details>");
                let body = if inline_close {
                    body[..body.len() - "</details>".len()].trim_end()
                } else {
                    body
                };
                if !body.is_empty() {
                    input.line(&format!("{marker_prefix}{body}"), after + 1);
                }
                if inline_close {
                    input.marker(marker_prefix, after + 1, Details::Close);
                } else {
                    opens.push((depth, marker));
                }
                i = after;
            } else if fence.is_none()
                && DETAIL_CLOSE.is_match(inner)
                && let Some(pos) = opens.iter().rposition(|(scope, _)| *scope == depth)
            {
                opens.remove(pos);
                input.marker(marker_prefix, i + 1, Details::Close);
            } else {
                input.line(line, i + 1);
            }
            i += 1;
        }
        for (_, id) in opens {
            if let Some(Details::Open { open, .. }) = input.details.get_mut(&id) {
                *open = true;
            }
        }
        input
    }

    fn line(&mut self, line: &str, source: usize) {
        self.text.push_str(line);
        self.text.push('\n');
        self.original.push(source);
    }

    fn marker(&mut self, prefix: &str, source: usize, marker: Details) -> usize {
        self.line(prefix.trim_end(), source);
        let index = self.original.len();
        self.details.insert(index, marker);
        self.line(&format!("{prefix}<!--zmd:details-->"), source);
        self.line(prefix.trim_end(), source);
        index
    }

    fn source(&self, line: usize) -> usize {
        self.original
            .get(line)
            .copied()
            .unwrap_or_else(|| self.original.last().copied().unwrap_or(1))
            .max(1)
    }
}

type Properties = (&'static str, usize, Vec<(String, String, usize)>);

fn properties(lines: &[&str]) -> Option<Properties> {
    let marker = lines.first()?.trim_start_matches('\u{feff}');
    let title = match marker {
        "---" => "YAML frontmatter",
        "+++" => "TOML frontmatter",
        _ => return None,
    };
    let end = lines[1..]
        .iter()
        .position(|line| *line == marker || (marker == "---" && *line == "..."))?
        + 1;
    let content = lines[1..end].join("\n");
    let mut result = Vec::new();
    let mut add = |key: String, value: String| {
        let line = lines[1..end]
            .iter()
            .position(|line| {
                line.split_once(if marker == "---" { ':' } else { '=' })
                    .is_some_and(|(left, _)| left.trim().trim_matches(['\'', '"']) == key)
                    || line.trim().trim_matches(['[', ']']) == key
            })
            .unwrap_or(0)
            + 2;
        result.push((key, value, line));
    };
    if marker == "+++" {
        if let Ok(value) = toml::from_str::<toml::Table>(&content) {
            for (key, value) in value {
                add(key, value.to_string());
            }
        } else {
            add("Source".into(), content);
        }
    } else if let Ok(serde_yaml::Value::Mapping(map)) = serde_yaml::from_str(&content) {
        for (key, value) in map {
            let key = key.as_str().map(str::to_owned).unwrap_or_else(|| {
                serde_yaml::to_string(&key)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            });
            let value = value.as_str().map(str::to_owned).unwrap_or_else(|| {
                serde_yaml::to_string(&value)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            });
            add(key, value);
        }
    } else if !content.trim().is_empty() {
        add("Source".into(), content);
    }
    Some((title, end + 1, result))
}

#[derive(Clone, Default)]
struct Context {
    section: Option<SectionId>,
    owner: Option<FoldId>,
    prefixes: Vec<Prefix>,
    separated: bool,
}

struct Builder<'a> {
    doc: Document,
    input: &'a Input,
    occurrences: HashMap<String, usize>,
    slug: Anchorizer,
}

impl Builder<'_> {
    fn fold(
        &mut self,
        title: String,
        kind: FoldKind,
        ctx: &Context,
        lines: RangeInclusive<usize>,
        closed: bool,
    ) -> FoldId {
        let occurrence = self.occurrences.entry(title.clone()).or_default();
        let key = HeadingKey {
            title,
            occurrence: *occurrence,
        };
        *occurrence += 1;
        let id = self.doc.folds.len();
        self.doc.folds.push(Fold {
            key,
            kind,
            block: self.doc.blocks.len(),
            parent: ctx.owner,
            closed,
            lines,
            sections: 0,
        });
        id
    }

    fn push(&mut self, kind: Kind, source: usize, ctx: &Context, fold: Option<FoldId>) {
        self.doc.blocks.push(Block {
            kind,
            source,
            section: ctx.section,
            owner: ctx.owner,
            fold,
            prefixes: ctx.prefixes.clone(),
            separated: ctx.separated,
        });
    }

    fn children<'n>(&mut self, node: &'n AstNode<'n>, base: Context, end: usize) {
        self.walk(node.children(), base, end);
    }

    fn walk<'n>(
        &mut self,
        children: impl Iterator<Item = &'n AstNode<'n>>,
        base: Context,
        end: usize,
    ) {
        let mut ctx = base;
        let mut scope: Vec<(FoldKind, FoldId, Context)> = Vec::new();
        let mut previous_end = None;
        for child in children {
            let position = child.data.borrow().sourcepos;
            let start = self.input.source(position.start.line);
            let after = self.input.source(position.end.line);
            ctx.separated = previous_end.is_some_and(|line| start > line + 1);
            match self.input.details.get(&position.start.line) {
                Some(Details::Open { title, open }) => {
                    let fold = self.fold(
                        title.clone(),
                        FoldKind::Details,
                        &ctx,
                        start..=end.max(start),
                        !open,
                    );
                    self.push(
                        Kind::Summary {
                            title: title.clone(),
                            callout: None,
                        },
                        start,
                        &ctx,
                        Some(fold),
                    );
                    scope.push((FoldKind::Details, fold, ctx.clone()));
                    ctx.owner = Some(fold);
                    ctx.prefixes.push(Prefix::Quote);
                }
                Some(Details::Close) => {
                    if let Some(index) = scope
                        .iter()
                        .rposition(|(kind, _, _)| *kind == FoldKind::Details)
                    {
                        while scope.len() > index {
                            let (kind, id, prior) = scope.pop().unwrap();
                            self.close(
                                id,
                                if kind == FoldKind::Details {
                                    start
                                } else {
                                    start.saturating_sub(1)
                                },
                            );
                            ctx = prior;
                        }
                    } else {
                        self.push(
                            Kind::Prose(vec![Span::new("</details>")]),
                            start,
                            &ctx,
                            None,
                        );
                    }
                }
                None => {
                    let data = child.data.borrow();
                    if let NodeValue::Heading(heading) = &data.value {
                        let level = heading.level;
                        let separated = ctx.separated;
                        while scope.last().is_some_and(|(kind, _, _)| matches!(kind, FoldKind::Heading(open) if *open >= level)) {
                            let (_, id, prior) = scope.pop().unwrap();
                            self.close(id, start.saturating_sub(1));
                            ctx = prior;
                        }
                        ctx.separated = separated;
                        let title = self.inlines(child);
                        let label = text::plain(&title);
                        let fold = self.fold(
                            label.clone(),
                            FoldKind::Heading(level),
                            &ctx,
                            start..=end.max(start),
                            false,
                        );
                        let section = self.doc.sections.len();
                        self.doc.sections.push(Section {
                            fold,
                            level,
                            slug: self.slug.anchorize(label),
                            parent: ctx.section,
                        });
                        scope.push((FoldKind::Heading(level), fold, ctx.clone()));
                        ctx.section = Some(section);
                        self.push(Kind::Heading { level, title }, start, &ctx, Some(fold));
                        ctx.owner = Some(fold);
                    } else {
                        self.block(child, &ctx);
                    }
                }
            }
            if !matches!(child.data.borrow().value, NodeValue::FootnoteDefinition(_)) {
                previous_end = Some(after);
            }
            if let Some(Prefix::List(marker)) = ctx.prefixes.last_mut() {
                *marker = " ".repeat(text::width(marker));
            }
        }
        for (_, id, _) in scope {
            self.close(id, end);
        }
    }

    fn close(&mut self, id: FoldId, end: usize) {
        let start = *self.doc.folds[id].lines.start();
        self.doc.folds[id].lines = start..=end.max(start);
    }

    fn block<'n>(&mut self, node: &'n AstNode<'n>, ctx: &Context) {
        let data = node.data.borrow();
        let start = self.input.source(data.sourcepos.start.line);
        let end = self.input.source(data.sourcepos.end.line);
        match &data.value {
            NodeValue::Paragraph => {
                if let Some(math) = node
                    .first_child()
                    .filter(|node| node.next_sibling().is_none())
                    && let NodeValue::Math(formula) = &math.data.borrow().value
                    && formula.display_math
                {
                    self.push(
                        Kind::Math {
                            text: formula.literal.trim_matches('\n').into(),
                            first_line: start
                                + usize::from(raw_math_delimiter(
                                    self.doc.source_range(start, start),
                                )),
                        },
                        start,
                        ctx,
                        None,
                    );
                } else {
                    self.push(Kind::Prose(self.inlines(node)), start, ctx, None);
                }
            }
            NodeValue::CodeBlock(code) => {
                let mut info = code.info.split_whitespace();
                let token = info.next().unwrap_or("text");
                let (language, inline_file) = token.split_once(':').unwrap_or((token, ""));
                let file = if inline_file.is_empty() {
                    info.collect::<Vec<_>>().join(" ")
                } else {
                    inline_file.into()
                };
                let text = code
                    .literal
                    .strip_suffix('\n')
                    .unwrap_or(&code.literal)
                    .to_owned();
                let first_line = start + usize::from(code.fenced);
                let kind = if language.eq_ignore_ascii_case("mermaid") {
                    Kind::Diagram { text, first_line }
                } else if matches!(language, "math" | "latex" | "tex-math") {
                    Kind::Math { text, first_line }
                } else {
                    Kind::Code {
                        language: language.into(),
                        file,
                        text,
                        first_line,
                    }
                };
                self.push(kind, start, ctx, None);
            }
            NodeValue::BlockQuote | NodeValue::MultilineBlockQuote(_) => {
                let mut inside = ctx.clone();
                inside.separated = false;
                let marker = node.first_child().and_then(|first| {
                    let data = first.data.borrow();
                    if !matches!(data.value, NodeValue::Paragraph) {
                        return None;
                    }
                    let pos = data.sourcepos;
                    let raw = self.doc.source_range(
                        self.input.source(pos.start.line),
                        self.input.source(pos.start.line),
                    );
                    let raw = raw
                        .get(pos.start.column.saturating_sub(1)..)
                        .unwrap_or(raw)
                        .trim();
                    CALLOUT
                        .captures(raw)
                        .map(|c| (c[1].to_owned(), c[2].to_owned(), c[3].to_owned(), first))
                });
                if let Some((name, sign, title, first)) = marker {
                    let spec = Callout::lookup(&name);
                    let title = if title.is_empty() {
                        if spec.name.eq_ignore_ascii_case(&name) {
                            spec.name.into()
                        } else {
                            name
                        }
                    } else {
                        title
                    };
                    let fold = (!sign.is_empty()).then(|| {
                        self.fold(
                            title.clone(),
                            FoldKind::Callout,
                            ctx,
                            start..=end,
                            sign == "-",
                        )
                    });
                    self.push(
                        Kind::Summary {
                            title,
                            callout: Some(spec),
                        },
                        start,
                        ctx,
                        fold,
                    );
                    inside.owner = fold.or(ctx.owner);
                    inside.prefixes.push(Prefix::Callout(spec.color));
                    let mut spans = self.inlines(first);
                    let first_body = spans
                        .iter()
                        .position(|span| span.source > start || span.text == "\n");
                    if let Some(first_body) = first_body {
                        spans.drain(..first_body);
                        if spans
                            .first()
                            .is_some_and(|s| s.text == " " || s.text == "\n")
                        {
                            spans.remove(0);
                        }
                        if let Some(span) = spans.first() {
                            self.push(
                                Kind::Prose(spans.clone()),
                                span.source.max(start + 1),
                                &inside,
                                None,
                            );
                        }
                    }
                    self.walk(node.children().skip(1), inside, end);
                } else {
                    inside.prefixes.push(Prefix::Quote);
                    self.children(node, inside, end);
                }
            }
            NodeValue::List(list) => {
                let depth = ctx
                    .prefixes
                    .iter()
                    .filter(|p| matches!(p, Prefix::List(_)))
                    .count();
                for (i, item) in node.children().enumerate() {
                    let task = item
                        .first_child()
                        .and_then(|p| p.first_child())
                        .and_then(|t| match t.data.borrow().value {
                            NodeValue::TaskItem(done) => Some(done.is_some()),
                            _ => None,
                        })
                        .or_else(|| match item.data.borrow().value {
                            NodeValue::TaskItem(done) => Some(done.is_some()),
                            _ => None,
                        });
                    let mark = match task {
                        Some(true) => "☑ ".into(),
                        Some(false) => "☐ ".into(),
                        None if list.list_type == ListType::Ordered => {
                            format!("{}. ", list.start + i)
                        }
                        _ => ["● ", "○ ", "◆ ", "◇ "][depth % 4].into(),
                    };
                    let mut inside = ctx.clone();
                    inside.separated = false;
                    inside.prefixes.push(Prefix::List(mark));
                    let item_end = self.input.source(item.data.borrow().sourcepos.end.line);
                    self.children(item, inside, item_end);
                }
            }
            NodeValue::Table(spec) => {
                let mut rows = Vec::new();
                let mut sources = Vec::new();
                for row in node.children() {
                    sources.push(self.input.source(row.data.borrow().sourcepos.start.line));
                    rows.push(row.children().map(|cell| self.inlines(cell)).collect());
                }
                self.push(
                    Kind::Table(Table {
                        rows,
                        aligns: spec.alignments.clone(),
                        sources,
                    }),
                    start,
                    ctx,
                    None,
                );
            }
            NodeValue::ThematicBreak => self.push(Kind::Rule, start, ctx, None),
            NodeValue::HtmlBlock(html) => self.push(
                Kind::Prose(vec![Span::new(html.literal.trim_end())]),
                start,
                ctx,
                None,
            ),
            NodeValue::FootnoteDefinition(note) => {
                let content = node
                    .children()
                    .map(|child| text::plain(&self.inlines(child)))
                    .collect::<Vec<_>>()
                    .join("\n");
                self.doc.footnotes.insert(
                    note.name.clone(),
                    Footnote {
                        source: start,
                        text: content,
                    },
                );
            }
            NodeValue::Heading(heading) => self.push(
                Kind::Heading {
                    level: heading.level,
                    title: self.inlines(node),
                },
                start,
                ctx,
                None,
            ),
            _ => self.children(node, ctx.clone(), end),
        }
    }

    fn inlines<'n>(&self, node: &'n AstNode<'n>) -> Vec<Span> {
        let mut output = Vec::new();
        for child in node.children() {
            self.inline(child, Style::default(), None, &mut output);
        }
        output
    }

    fn inline<'n>(
        &self,
        node: &'n AstNode<'n>,
        mut style: Style,
        mut target: Option<Target>,
        output: &mut Vec<Span>,
    ) {
        let data = node.data.borrow();
        let source = self.input.source(data.sourcepos.start.line);
        let text = match &data.value {
            NodeValue::Text(text) | NodeValue::EscapedTag(text) | NodeValue::Raw(text) => {
                Some(text.clone())
            }
            NodeValue::Code(code) => {
                style.role = Role::Code;
                Some(code.literal.clone())
            }
            NodeValue::SoftBreak => Some(" ".into()),
            NodeValue::LineBreak => Some("\n".into()),
            NodeValue::Math(formula) => {
                style.role = Role::Code;
                Some(
                    math::inline(&formula.literal)
                        .unwrap_or_else(|| format!("${}$", formula.literal)),
                )
            }
            NodeValue::Link(link) => {
                style.role = Role::Link;
                style.underline = true;
                target = Some(Target::Link(link.url.clone()));
                None
            }
            NodeValue::WikiLink(link) => {
                style.role = Role::Link;
                style.underline = true;
                target = Some(Target::Wiki(link.url.clone()));
                None
            }
            NodeValue::Image(link) => {
                let alt = text::plain(&self.inlines(node));
                let mut span = TextImage.render(&alt, &link.url);
                span.source = source;
                output.push(span);
                return;
            }
            NodeValue::FootnoteReference(note) => {
                let label = if note.name.chars().all(|c| c.is_ascii_digit()) {
                    note.name.clone()
                } else {
                    note.ix.to_string()
                };
                style.role = Role::Link;
                target = Some(Target::Footnote(note.name.clone()));
                text::superscript(&label)
            }
            NodeValue::Strong => {
                style.bold = true;
                None
            }
            NodeValue::Emph => {
                style.italic = true;
                None
            }
            NodeValue::Strikethrough => {
                style.strike = true;
                None
            }
            NodeValue::Underline => {
                style.underline = true;
                None
            }
            NodeValue::Superscript => text::superscript(&text::plain(&self.inlines(node))),
            NodeValue::Subscript => text::subscript(&text::plain(&self.inlines(node))),
            NodeValue::HtmlInline(html) if html.to_ascii_lowercase().starts_with("<br") => {
                Some("\n".into())
            }
            NodeValue::HtmlInline(_) | NodeValue::TaskItem(_) => return,
            _ => None,
        };
        if let Some(text) = text {
            output.push(Span {
                text: text::safe(&text),
                style,
                target,
                source,
                decoration: false,
            });
        } else {
            for child in node.children() {
                self.inline(child, style, target.clone(), output);
            }
        }
    }
}

pub trait ImageRenderer {
    fn render(&self, alt: &str, url: &str) -> Span;
}

pub struct TextImage;

impl ImageRenderer for TextImage {
    fn render(&self, alt: &str, url: &str) -> Span {
        Span {
            target: Some(Target::Link(url.into())),
            ..Span::styled(
                format!(
                    "[IMG] {} — {url}",
                    if alt.is_empty() { "Image" } else { alt }
                ),
                Role::Link,
            )
        }
    }
}
