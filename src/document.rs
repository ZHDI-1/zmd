mod html;
mod html_lower;
mod prepass;

use std::{collections::HashMap, ops::RangeInclusive, path::Path, sync::LazyLock};

use comrak::{
    Arena, Options,
    nodes::{AstNode, ListType, NodeValue},
    parse_document,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    config::Config,
    icons::{CalloutKind, IconSet, TaskState},
    layout::code,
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
    ListItem(u8),
    Code,
    Quote,
    Details,
    Callout,
    Frontmatter,
}

#[derive(Clone, Debug)]
pub struct Fold {
    pub key: HeadingKey,
    pub title: String,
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

fn blank_list_prefixes(prefixes: &mut [Prefix]) {
    for prefix in prefixes {
        match prefix {
            Prefix::List(marker) => *marker = " ".repeat(text::width(marker)),
            Prefix::Bullet { shown, .. } | Prefix::Task { shown, .. } => *shown = false,
            Prefix::Quote | Prefix::Callout(_) | Prefix::Description => (),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Prefix {
    Quote,
    Callout(u8),
    List(String),
    Bullet { depth: usize, shown: bool },
    Task { state: TaskState, shown: bool },
    Description,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Callout {
    pub name: &'static str,
    pub color: u8,
    pub kind: CalloutKind,
}

impl Callout {
    pub fn icon(self, icons: &IconSet) -> &str {
        icons.callout(self.kind)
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
    ($name:literal, $color:literal, $kind:ident) => {
        Callout {
            name: $name,
            color: $color,
            kind: CalloutKind::$kind,
        }
    };
}

pub const CALLOUTS: [Callout; 27] = [
    callout!("Note", 1, Note),
    callout!("Tip", 2, Tip),
    callout!("Important", 3, Important),
    callout!("Warning", 4, Warning),
    callout!("Caution", 0, Caution),
    callout!("Abstract", 1, Abstract),
    callout!("Summary", 1, Abstract),
    callout!("TLDR", 1, Abstract),
    callout!("Info", 1, Info),
    callout!("Todo", 1, Todo),
    callout!("Hint", 2, Tip),
    callout!("Success", 2, Success),
    callout!("Check", 2, Success),
    callout!("Done", 2, Success),
    callout!("Question", 4, Question),
    callout!("Help", 4, Question),
    callout!("FAQ", 4, Question),
    callout!("Attention", 4, Warning),
    callout!("Failure", 0, Failure),
    callout!("Fail", 0, Failure),
    callout!("Missing", 0, Failure),
    callout!("Danger", 0, Danger),
    callout!("Error", 0, Danger),
    callout!("Bug", 0, Bug),
    callout!("Example", 3, Example),
    callout!("Quote", 5, Quote),
    callout!("Cite", 5, Quote),
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Table {
    pub markdown: Vec<Vec<String>>,
    pub rows: Vec<Vec<Vec<Span>>>,
    pub aligns: Vec<TableAlignment>,
    pub sources: Vec<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Kind {
    Prose(Vec<Span>),
    Heading {
        level: u8,
        title: Vec<Span>,
    },
    Rule,
    Summary {
        title: Vec<Span>,
        callout: Option<Callout>,
    },
    Properties(Vec<(String, String, usize)>),
    Code {
        language: String,
        file: String,
        text: String,
        first_line: usize,
        hl_lines: Vec<RangeInclusive<usize>>,
    },
    SourceFile {
        language: String,
        file: String,
        text: String,
        hl_lines: Vec<RangeInclusive<usize>>,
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
            Self::Code { text, .. }
            | Self::SourceFile { text, .. }
            | Self::Diagram { text, .. }
            | Self::Math { text, .. } => Some(text),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub source: usize,
    pub section: Option<SectionId>,
    pub owner: Option<FoldId>,
    pub fold: Option<FoldId>,
    pub prefixes: Vec<Prefix>,
    pub list_path: Vec<(usize, usize)>,
    pub container_path: Vec<usize>,
    pub separated: bool,
}

#[derive(Debug)]
pub struct Footnote {
    pub source: usize,
    pub mark: String,
    pub text: String,
    pub blocks: Vec<Block>,
    pub folds: Vec<Fold>,
}

#[derive(Debug)]
pub struct Document {
    pub source: String,
    line_starts: Vec<usize>,
    pub blocks: Vec<Block>,
    pub folds: Vec<Fold>,
    pub sections: Vec<Section>,
    pub footnotes: HashMap<String, Footnote>,
    pub anchors: HashMap<String, usize>,
    pub github_slugs: HashMap<String, usize>,
    pub is_source: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub heading: Option<HeadingKey>,
    pub relative: usize,
    pub source: usize,
    #[serde(default)]
    pub context: String,
}

impl Document {
    pub fn parse(source: String) -> Self {
        Self::parse_with_config(source, &Config::default())
    }

    pub fn parse_with_config(source: String, config: &Config) -> Self {
        let icons = IconSet::from_config(config);
        Self::parse_markdown(source, config, &icons, true)
    }

    pub fn parse_with_icons(source: String, config: &Config, icons: &IconSet) -> Self {
        Self::parse_markdown(source, config, icons, true)
    }

    pub(crate) fn parse_headless(source: String, config: &Config) -> Self {
        let icons = IconSet::from_config(config);
        Self::parse_markdown(source, config, &icons, false)
    }

    fn parse_markdown(
        source: String,
        config: &Config,
        icons: &IconSet,
        retain_table_source: bool,
    ) -> Self {
        let mut options = Options::default();
        options.extension.strikethrough = true;
        options.extension.table = true;
        options.extension.tasklist = true;
        options.extension.autolink = true;
        options.extension.footnotes = true;
        options.extension.description_lists = true;
        options.extension.math_dollars = true;
        options.extension.math_code = true;
        options.extension.shortcodes = true;
        options.extension.spoiler = true;
        options.extension.wikilinks_title_before_pipe = config.wikilinks_title_before_pipe;
        options.extension.wikilinks_title_after_pipe = !config.wikilinks_title_before_pipe;
        options.extension.multiline_block_quotes = true;
        options.extension.subscript = config.subscript;
        options.extension.superscript = config.superscript;
        options.extension.underline = config.underline;
        options.extension.greentext = config.greentext;
        options.parse.smart = config.smart_punctuation;
        options.parse.relaxed_tasklist_matching = true;
        options.render.sourcepos = true;
        options.render.escaped_char_spans = true;
        let starts = line_starts(&source);
        let input = prepass::Input::new(&source, &starts, &options);
        let arena = Arena::new();
        let root = parse_document(&arena, &input.text, &options);
        fill_missing_source_lines(root);
        let mut builder = Builder::new(
            &input,
            &options,
            icons,
            retain_table_source,
            config.math_glyphs,
        );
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
                    title: vec![Span::new(title)],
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
        builder.children(root, context, starts.len());
        for node in root.descendants() {
            if let NodeValue::FootnoteReference(note) = &node.data.borrow().value {
                let label = if note.name.chars().all(|c| c.is_ascii_digit()) {
                    note.name.clone()
                } else {
                    note.ix.to_string()
                };
                let mark = icons.footnote_mark(&label);
                if let Some(footnote) = builder.doc.footnotes.get_mut(&note.name) {
                    footnote.mark = mark;
                }
            }
        }
        builder.count_fold_sections();
        let mut doc = builder.doc;
        doc.source = source;
        doc.line_starts = starts;
        doc
    }

    pub fn from_source_file(
        source: String,
        path: &Path,
        highlight_lines: Option<RangeInclusive<usize>>,
    ) -> Self {
        let mut language = code::detect_language_for_path(path);
        if language == "text" {
            language = code::infer_language(&source).unwrap_or("text").into();
        }
        let file = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let block = Block {
            kind: Kind::SourceFile {
                language,
                file: file.into_owned(),
                text: source.clone(),
                hl_lines: highlight_lines.into_iter().collect(),
            },
            source: 1,
            section: None,
            owner: None,
            fold: None,
            prefixes: Vec::new(),
            list_path: Vec::new(),
            container_path: Vec::new(),
            separated: false,
        };
        Self {
            line_starts: line_starts(&source),
            source,
            blocks: vec![block],
            is_source: true,
            ..Self::empty()
        }
    }

    fn empty() -> Self {
        Self {
            source: String::new(),
            line_starts: vec![0],
            blocks: Vec::new(),
            folds: Vec::new(),
            sections: Vec::new(),
            footnotes: HashMap::new(),
            anchors: HashMap::new(),
            github_slugs: HashMap::new(),
            is_source: false,
        }
    }

    pub(crate) fn footnote_view(&self, name: &str) -> Option<Self> {
        let note = self.footnotes.get(name)?;
        Some(Self {
            source: self.source.clone(),
            line_starts: self.line_starts.clone(),
            blocks: note.blocks.clone(),
            folds: note.folds.clone(),
            ..Self::empty()
        })
    }

    pub(crate) fn highlight_lines(&self) -> Option<RangeInclusive<usize>> {
        match self.blocks.first().map(|block| &block.kind) {
            Some(Kind::SourceFile { hl_lines, .. }) => hl_lines.first().cloned(),
            _ => None,
        }
    }

    pub(crate) fn link_spans(&self) -> impl Iterator<Item = (Option<&str>, usize, &Span)> {
        let mut notes: Vec<_> = self.footnotes.iter().collect();
        notes.sort_by_key(|(_, note)| note.source);
        self.blocks
            .iter()
            .map(|block| (None, block))
            .chain(notes.into_iter().flat_map(|(name, note)| {
                note.blocks
                    .iter()
                    .map(move |block| (Some(name.as_str()), block))
            }))
            .flat_map(|(note, block)| {
                let (spans, table): (&[Span], Option<&Table>) = match &block.kind {
                    Kind::Prose(spans)
                    | Kind::Heading { title: spans, .. }
                    | Kind::Summary { title: spans, .. } => (spans, None),
                    Kind::Table(table) => (&[], Some(table)),
                    _ => (&[], None),
                };
                let cells = table
                    .into_iter()
                    .flat_map(|table| table.rows.iter().flatten().flatten());
                spans
                    .iter()
                    .chain(cells)
                    .filter(|span| span.target.is_some())
                    .map(move |span| (note, span.source.max(block.source), span))
            })
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    pub fn source_range(&self, start: usize, end: usize) -> &str {
        source_range(&self.source, &self.line_starts, start, end)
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

fn line_starts(source: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(
            source
                .match_indices('\n')
                .map(|(i, _)| i + 1)
                .filter(|&i| i < source.len()),
        )
        .collect()
}

fn source_range<'a>(source: &'a str, starts: &[usize], start: usize, end: usize) -> &'a str {
    let start = starts[start.saturating_sub(1).min(starts.len() - 1)];
    let end = starts.get(end).copied().unwrap_or(source.len());
    &source[start..end.max(start)]
}

/// GitHub strips symbols, non-letter superscripts, and most punctuation.
pub fn github_slug(text: &str) -> String {
    static REMOVED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\p{No}\p{Pe}\p{Pf}\p{Pi}\p{Ps}\p{Po}\p{Pd}\p{S}\p{Cc}\p{Co}\p{Cf}\p{Cn}\p{Z}&&[^\p{Alphabetic} -]]").unwrap()
    });
    REMOVED
        .replace_all(&text.to_lowercase(), "")
        .replace(' ', "-")
}

static CALLOUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[!([\w-]+)\]([-+]?)[\t ]*(.*)$").unwrap());

use html_lower::HtmlInline;
use prepass::{Container, Input};

const MAX_AST_DEPTH: usize = 64;

// Comrak creates bare links and their text with line 0. Descendants visit
// parents and earlier siblings first, so generated nodes can inherit a line.
fn fill_missing_source_lines<'n>(root: &'n AstNode<'n>) {
    for node in root.descendants().skip(1) {
        if node.data.borrow().sourcepos.start.line != 0 {
            continue;
        }
        let line = if let Some(previous) = node.previous_sibling() {
            let data = previous.data.borrow();
            data.sourcepos.end.line.max(data.sourcepos.start.line)
                + usize::from(matches!(
                    data.value,
                    NodeValue::SoftBreak | NodeValue::LineBreak
                ))
        } else {
            node.parent().unwrap().data.borrow().sourcepos.start.line
        };
        let mut data = node.data.borrow_mut();
        data.sourcepos.start.line = line;
        data.sourcepos.end.line = line;
    }
}

fn plain_ast<'n>(node: &'n AstNode<'n>, mut append: impl FnMut(&str, usize)) {
    for child in node.descendants() {
        let data = child.data.borrow();
        let text = match &data.value {
            NodeValue::Text(value) | NodeValue::Raw(value) => value,
            NodeValue::Code(code) => &code.literal,
            NodeValue::CodeBlock(code) => &code.literal,
            NodeValue::Math(math) => &math.literal,
            NodeValue::ShortCode(shortcode) => &shortcode.emoji,
            NodeValue::SoftBreak => " ",
            NodeValue::LineBreak | NodeValue::Paragraph | NodeValue::Heading(_) => "\n",
            _ => continue,
        };
        append(text, data.sourcepos.start.line);
    }
}

#[derive(Clone, Default)]
struct Context {
    depth: usize,
    section: Option<SectionId>,
    owner: Option<FoldId>,
    prefixes: Vec<Prefix>,
    list_path: Vec<(usize, usize)>,
    container_path: Vec<usize>,
    separated: bool,
}

struct Builder<'a> {
    doc: Document,
    input: &'a Input<'a>,
    options: &'a Options<'a>,
    icons: &'a IconSet,
    retain_table_source: bool,
    math_glyphs: crate::config::MathGlyphs,
    occurrences: HashMap<String, usize>,
    slug_counts: HashMap<String, usize>,
    next_spoiler: usize,
    next_link: usize,
    next_list_id: usize,
    next_container_id: usize,
}

impl<'a> Builder<'a> {
    fn new(
        input: &'a Input<'a>,
        options: &'a Options<'a>,
        icons: &'a IconSet,
        retain_table_source: bool,
        math_glyphs: crate::config::MathGlyphs,
    ) -> Self {
        Self {
            doc: Document::empty(),
            input,
            options,
            icons,
            retain_table_source,
            math_glyphs,
            occurrences: HashMap::new(),
            slug_counts: HashMap::new(),
            next_spoiler: 0,
            next_link: 0,
            next_list_id: 0,
            next_container_id: 0,
        }
    }

    fn count_fold_sections(&mut self) {
        for i in (0..self.doc.folds.len()).rev() {
            let fold = &self.doc.folds[i];
            let headings = fold.sections + usize::from(matches!(fold.kind, FoldKind::Heading(_)));
            if let Some(parent) = fold.parent {
                self.doc.folds[parent].sections += headings;
            }
        }
    }

    fn link_id(&mut self) -> usize {
        let id = self.next_link;
        self.next_link += 1;
        id
    }

    fn anchor_id(&mut self, id: String, source: usize) {
        if !id.is_empty() {
            let line = self.doc.anchors.entry(id).or_insert(source);
            *line = (*line).min(source);
        }
    }

    fn heading_slug(&mut self, title: &str, source: usize) -> String {
        let base = github_slug(title);
        let mut slug = base.clone();
        let count = self.slug_counts.entry(base.clone()).or_default();
        while self.doc.github_slugs.contains_key(&slug) {
            *count += 1;
            slug = format!("{base}-{count}");
        }
        self.doc.github_slugs.insert(slug.clone(), source);
        slug
    }

    fn titled_inline(&mut self, text: &str, source: usize) -> Vec<Span> {
        let arena = Arena::new();
        // An inline-only paragraph keeps leading Markdown block syntax and
        // summary HTML in the same parsing context as ordinary inline spans.
        let text = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        let wrapped = format!("x {text}");
        let root = parse_document(&arena, &wrapped, self.options);
        let Some(paragraph) = root.first_child() else {
            return Vec::new();
        };
        let mut spans = self.inlines_at(paragraph, Some(source));
        if let Some(first) = spans.first_mut() {
            first.text = first
                .text
                .strip_prefix("x ")
                .unwrap_or(&first.text)
                .to_owned();
        }
        trim_spans(&mut spans);
        spans
    }

    fn heading_title(&mut self, mut title: Vec<Span>, source: usize) -> Vec<Span> {
        if let Some(last) = title.last_mut()
            && last.style == Style::default()
            && last.target.is_none()
            && last.spoiler.is_none()
            && let Some(capture) = HEADING_ID.captures(&last.text)
        {
            let from = capture.get(0).unwrap().start();
            self.anchor_id(capture[1].to_owned(), source);
            last.text.truncate(from);
            trim_spans(&mut title);
        }
        title
    }

    fn prose_block(&mut self, mut spans: Vec<Span>, source: usize, ctx: &Context) {
        if let Some(last) = spans.last_mut()
            && last.style == Style::default()
            && last.target.is_none()
            && last.spoiler.is_none()
            && let Some(capture) = BLOCK_ID.captures(&last.text)
        {
            let from = capture.get(0).unwrap().start();
            self.anchor_id(capture[1].to_owned(), source);
            last.text.truncate(from);
            trim_spans(&mut spans);
        }
        if spans.iter().any(|span| !span.text.trim().is_empty()) {
            self.push(Kind::Prose(spans), source, ctx, None);
        }
    }

    fn math_block(
        &mut self,
        text: String,
        source: usize,
        first_line: usize,
        ctx: &Context,
        fold: Option<FoldId>,
    ) {
        let labels =
            math::display_rich(&text).map_or_else(|_| math_labels(&text), |display| display.labels);
        for label in labels {
            self.anchor_id(label, source);
        }
        self.push(Kind::Math { text, first_line }, source, ctx, fold);
    }

    fn fold(
        &mut self,
        title: String,
        kind: FoldKind,
        ctx: &Context,
        lines: RangeInclusive<usize>,
        closed: bool,
    ) -> FoldId {
        self.fold_with_key(title.clone(), title, kind, ctx, lines, closed)
    }

    fn fold_with_key(
        &mut self,
        key_title: String,
        display_title: String,
        kind: FoldKind,
        ctx: &Context,
        lines: RangeInclusive<usize>,
        closed: bool,
    ) -> FoldId {
        let occurrence = self.occurrences.entry(key_title.clone()).or_default();
        let key = HeadingKey {
            title: key_title,
            occurrence: *occurrence,
        };
        *occurrence += 1;
        let id = self.doc.folds.len();
        self.doc.folds.push(Fold {
            key,
            title: display_title,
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
            list_path: ctx.list_path.clone(),
            container_path: ctx.container_path.clone(),
            separated: ctx.separated,
        });
    }

    fn trim_end(&self, start: usize, mut end: usize) -> usize {
        while end > start
            && self
                .input
                .source_range(end, end)
                .trim_start_matches(|c: char| c.is_whitespace() || c == '>')
                .is_empty()
        {
            end -= 1;
        }
        end
    }

    fn alloc_container(&mut self) -> usize {
        let id = self.next_container_id;
        self.next_container_id += 1;
        id
    }

    fn children<'n>(&mut self, node: &'n AstNode<'n>, base: Context, end: usize) {
        self.walk_from(node.children(), base, end, None, None);
    }

    fn walk_from<'n>(
        &mut self,
        children: impl Iterator<Item = &'n AstNode<'n>>,
        base: Context,
        end: usize,
        initial_prev_end: Option<usize>,
        container_fold: Option<(String, FoldKind, RangeInclusive<usize>)>,
    ) {
        let mut ctx = base;
        ctx.depth += 1;
        if ctx.depth > MAX_AST_DEPTH {
            for node in children {
                self.plain_block(node, &ctx);
            }
            return;
        }
        let mut scope: Vec<(FoldKind, FoldId, Context)> = Vec::new();
        let mut previous_end = initial_prev_end;
        let mut pending_fold = container_fold;
        let separated = ctx.separated;
        for child in children {
            let position = child.data.borrow().sourcepos;
            let start = self.input.source(position.start.line);
            let after = self.trim_end(start, self.input.source(position.end.line));
            ctx.separated = previous_end.map_or(separated, |line| start > line + 1);
            let detail = matches!(child.data.borrow().value, NodeValue::HtmlBlock(_))
                .then(|| self.input.containers.get(&position.start.line))
                .flatten();
            match detail {
                Some(Container::Open {
                    title,
                    closed,
                    callout,
                    summary_end,
                }) => {
                    pending_fold = None;
                    if ctx.depth + scope.len() >= MAX_AST_DEPTH {
                        let title = Span::new(text::safe(title));
                        self.prose_block(vec![title], start, &ctx);
                        previous_end = Some(*summary_end);
                        continue;
                    }
                    let callout = callout.as_deref().map(Callout::lookup);
                    let kind = if callout.is_some() {
                        FoldKind::Callout
                    } else {
                        FoldKind::Details
                    };
                    let title = self.titled_inline(title, start);
                    let fold = self.fold(
                        text::plain(&title),
                        kind,
                        &ctx,
                        start..=end.max(start),
                        *closed,
                    );
                    self.push(Kind::Summary { title, callout }, start, &ctx, Some(fold));
                    blank_list_prefixes(&mut ctx.prefixes);
                    scope.push((kind, fold, ctx.clone()));
                    ctx.owner = Some(fold);
                    ctx.prefixes
                        .push(callout.map_or(Prefix::Quote, |spec| Prefix::Callout(spec.color)));
                    ctx.container_path.push(self.alloc_container());
                    previous_end = Some(*summary_end);
                    continue;
                }
                Some(Container::Close { opening }) => {
                    pending_fold = None;
                    if let Some(index) = scope.iter().rposition(|(kind, id, _)| {
                        matches!(kind, FoldKind::Details | FoldKind::Callout)
                            && self.doc.folds[*id].lines.start() == opening
                    }) {
                        while scope.len() > index {
                            let (kind, id, prior) = scope.pop().unwrap();
                            self.close(
                                id,
                                if matches!(kind, FoldKind::Details | FoldKind::Callout) {
                                    start
                                } else {
                                    start.saturating_sub(1)
                                },
                            );
                            ctx = prior;
                        }
                    }
                }
                None => {
                    let data = child.data.borrow();
                    if let NodeValue::Heading(heading) = &data.value {
                        pending_fold = None;
                        let level = heading.level;
                        let separated = ctx.separated;
                        while scope.last().is_some_and(|(kind, _, _)| matches!(kind, FoldKind::Heading(open) if *open >= level)) {
                            let (_, id, prior) = scope.pop().unwrap();
                            self.close(id, start.saturating_sub(1));
                            ctx = prior;
                        }
                        ctx.separated = separated;
                        let title = self.inlines(child);
                        let title = self.heading_title(title, start);
                        let label = text::plain(&title);
                        let anchor_label = canonical_heading_label(&title);
                        let fold = self.fold_with_key(
                            anchor_label.clone(),
                            label,
                            FoldKind::Heading(level),
                            &ctx,
                            start..=end.max(start),
                            false,
                        );
                        let section = self.doc.sections.len();
                        let slug = self.heading_slug(&anchor_label, start);
                        self.doc.sections.push(Section {
                            fold,
                            level,
                            slug,
                            parent: ctx.section,
                        });
                        let mut prior = ctx.clone();
                        blank_list_prefixes(&mut prior.prefixes);
                        scope.push((FoldKind::Heading(level), fold, prior));
                        ctx.section = Some(section);
                        self.push(Kind::Heading { level, title }, start, &ctx, Some(fold));
                        ctx.owner = Some(fold);
                    } else {
                        let before_blocks = self.doc.blocks.len();
                        let before_folds = self.doc.folds.len();
                        self.block(child, &ctx);
                        if let Some((label, kind, range)) = pending_fold.take()
                            && scope.is_empty()
                            && before_blocks < self.doc.blocks.len()
                            && self.doc.blocks[before_blocks].fold.is_none()
                        {
                            let old_owner = ctx.owner;
                            let occurrence = self.occurrences.entry(label.clone()).or_default();
                            let key = HeadingKey {
                                title: label,
                                occurrence: *occurrence,
                            };
                            *occurrence += 1;
                            // Insert the deferred container fold at `before_folds` so `doc.folds`
                            // strictly preserves topological parent < child ordering even when the
                            // first child created nested folds (e.g. a quoted compound list).
                            for b in &mut self.doc.blocks[before_blocks..] {
                                if let Some(owner) = &mut b.owner
                                    && *owner >= before_folds
                                {
                                    *owner += 1;
                                }
                                if let Some(fid) = &mut b.fold
                                    && *fid >= before_folds
                                {
                                    *fid += 1;
                                }
                            }
                            for f in &mut self.doc.folds[before_folds..] {
                                if let Some(parent) = &mut f.parent
                                    && *parent >= before_folds
                                {
                                    *parent += 1;
                                }
                            }
                            for s in &mut self.doc.sections {
                                if s.fold >= before_folds {
                                    s.fold += 1;
                                }
                            }
                            self.doc.folds.insert(
                                before_folds,
                                Fold {
                                    title: key.title.clone(),
                                    key,
                                    kind,
                                    block: before_blocks,
                                    parent: old_owner,
                                    closed: false,
                                    lines: range,
                                    sections: 0,
                                },
                            );
                            let fold = before_folds;
                            self.doc.blocks[before_blocks].fold = Some(fold);
                            for b in &mut self.doc.blocks[before_blocks + 1..] {
                                if b.owner == old_owner {
                                    b.owner = Some(fold);
                                }
                            }
                            for f in &mut self.doc.folds[before_folds + 1..] {
                                if f.parent == old_owner {
                                    f.parent = Some(fold);
                                }
                            }
                            ctx.owner = Some(fold);
                        }
                    }
                }
            }
            if !matches!(child.data.borrow().value, NodeValue::FootnoteDefinition(_)) {
                previous_end = Some(after);
                blank_list_prefixes(&mut ctx.prefixes);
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

    fn plain_block<'n>(&mut self, node: &'n AstNode<'n>, ctx: &Context) {
        let start = self.input.source(node.data.borrow().sourcepos.start.line);
        let mut spans = Vec::new();
        plain_ast(node, |value, line| {
            spans.push(Inline::default().span(value, self.input.source(line)));
        });
        trim_spans(&mut spans);
        self.prose_block(spans, start, ctx);
    }

    fn block<'n>(&mut self, node: &'n AstNode<'n>, ctx: &Context) {
        if ctx.depth > MAX_AST_DEPTH {
            self.plain_block(node, ctx);
            return;
        }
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
                    self.math_block(
                        formula.literal.trim_matches('\n').into(),
                        start,
                        start
                            + usize::from(prepass::raw_math_delimiter(
                                self.input.source_range(start, start),
                            )),
                        ctx,
                        None,
                    );
                } else {
                    let spans = self.inlines(node);
                    self.prose_block(spans, start, ctx);
                }
            }
            NodeValue::CodeBlock(code) => {
                let CodeInfo {
                    language,
                    file,
                    id,
                    hl_lines,
                } = code_info(&code.info);
                if let Some(id) = id {
                    self.anchor_id(id, start);
                }
                let text = code
                    .literal
                    .strip_suffix('\n')
                    .unwrap_or(&code.literal)
                    .to_owned();
                let first_line = start + usize::from(code.fenced);
                let fold = (text.lines().count() >= 2).then(|| {
                    let key_language = if language.is_empty() {
                        "text"
                    } else {
                        &language
                    };
                    let key = if file.is_empty() {
                        format!("code:{key_language}")
                    } else {
                        format!("code:{key_language}:{file}")
                    };
                    self.fold(
                        key,
                        FoldKind::Code,
                        ctx,
                        start..=self.trim_end(start, end),
                        false,
                    )
                });
                if matches!(
                    language.to_ascii_lowercase().as_str(),
                    "math" | "latex" | "tex-math"
                ) {
                    self.math_block(text, start, first_line, ctx, fold);
                } else {
                    let kind = if language.eq_ignore_ascii_case("mermaid") {
                        Kind::Diagram { text, first_line }
                    } else {
                        Kind::Code {
                            language,
                            file,
                            text,
                            first_line,
                            hl_lines,
                        }
                    };
                    self.push(kind, start, ctx, fold);
                }
            }
            NodeValue::BlockQuote | NodeValue::MultilineBlockQuote(_) => {
                let mut inside = ctx.clone();
                inside.separated = false;
                let cid = self.alloc_container();
                inside.container_path.push(cid);
                let quote_end = self.trim_end(start, end);
                let marker = node.first_child().and_then(|first| {
                    let data = first.data.borrow();
                    if !matches!(data.value, NodeValue::Paragraph) {
                        return None;
                    }
                    let pos = data.sourcepos;
                    let raw = self.input.source_range(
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
                    let title = self.titled_inline(&title, start);
                    let fold = Some(self.fold(
                        text::plain(&title),
                        FoldKind::Callout,
                        ctx,
                        start..=quote_end,
                        sign == "-",
                    ));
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
                    blank_list_prefixes(&mut inside.prefixes);
                    inside.prefixes.push(Prefix::Callout(spec.color));
                    let body = first.children().find(|child| {
                        self.input.source(child.data.borrow().sourcepos.start.line) > start
                    });
                    let mut first_end = None;
                    if let Some(body) = body {
                        let source = self.input.source(body.data.borrow().sourcepos.start.line);
                        let pos = first.data.borrow().sourcepos;
                        first_end = Some(self.trim_end(start, self.input.source(pos.end.line)));
                        let data = body.data.borrow();
                        if let NodeValue::Math(formula) = &data.value
                            && formula.display_math
                            && body.next_sibling().is_none()
                        {
                            self.math_block(
                                formula.literal.trim_matches('\n').into(),
                                source,
                                source
                                    + usize::from(prepass::raw_math_delimiter(
                                        self.input.source_range(source, source),
                                    )),
                                &inside,
                                None,
                            );
                        } else {
                            drop(data);
                            let spans = self.inline_nodes(
                                std::iter::successors(Some(body), |node| node.next_sibling()),
                                None,
                            );
                            self.prose_block(spans, source, &inside);
                        }
                    }
                    self.walk_from(node.children().skip(1), inside, quote_end, first_end, None);
                } else {
                    inside.separated = ctx.separated;
                    inside.prefixes.push(Prefix::Quote);
                    let quote_children: Vec<_> = node.children().collect();
                    let foldable = quote_end > start || quote_children.len() >= 2;
                    let container_fold = if foldable && !quote_children.is_empty() {
                        let first_text = text::plain(&self.inlines(quote_children[0]));
                        let label = format!("quote:{}", text::clip(first_text.trim(), 40));
                        Some((label, FoldKind::Quote, start..=quote_end))
                    } else {
                        None
                    };
                    self.walk_from(
                        quote_children.into_iter(),
                        inside,
                        quote_end,
                        None,
                        container_fold,
                    );
                }
            }
            NodeValue::List(list) => {
                let list_id = self.next_list_id;
                self.next_list_id += 1;
                let depth = ctx
                    .prefixes
                    .iter()
                    .filter(|p| {
                        matches!(
                            p,
                            Prefix::List(_) | Prefix::Bullet { .. } | Prefix::Task { .. }
                        )
                    })
                    .count();
                let mut prev_item_end: Option<usize> = None;
                for (i, item) in node.children().enumerate() {
                    let item_pos = item.data.borrow().sourcepos;
                    let item_start = self.input.source(item_pos.start.line);
                    let item_end = self.trim_end(item_start, self.input.source(item_pos.end.line));
                    let item_separated = if i == 0 {
                        ctx.separated
                    } else {
                        prev_item_end.is_some_and(|prev| item_start > prev + 1)
                    };
                    let task = item
                        .first_child()
                        .and_then(|p| p.first_child())
                        .and_then(|t| match t.data.borrow().value {
                            NodeValue::TaskItem(done) => Some(done),
                            _ => None,
                        })
                        .or_else(|| match item.data.borrow().value {
                            NodeValue::TaskItem(done) => Some(done),
                            _ => None,
                        });
                    let prefix = match task {
                        Some(marker) => Prefix::Task {
                            state: TaskState::from_marker(marker),
                            shown: true,
                        },
                        None if list.list_type == ListType::Ordered => {
                            Prefix::List(format!("{}. ", list.start + i))
                        }
                        None => Prefix::Bullet { depth, shown: true },
                    };
                    let mut inside = ctx.clone();
                    if i > 0 {
                        blank_list_prefixes(&mut inside.prefixes);
                    }
                    inside.separated = item_separated;
                    inside.prefixes.push(prefix);
                    inside.list_path.push((list_id, i));
                    let item_children: Vec<_> = item.children().collect();
                    let container_fold = if item_children.len() >= 2 {
                        let first_text = text::plain(&self.inlines(item_children[0]));
                        let label = format!("item:{}", text::clip(first_text.trim(), 48));
                        Some((
                            label,
                            FoldKind::ListItem((depth + 1).min(255) as u8),
                            item_start..=item_end,
                        ))
                    } else {
                        None
                    };
                    self.walk_from(
                        item_children.into_iter(),
                        inside,
                        item_end,
                        None,
                        container_fold,
                    );
                    prev_item_end = Some(item_end);
                }
            }
            NodeValue::Table(spec) => {
                let mut rows = Vec::new();
                let mut sources = Vec::new();
                let mut markdown = Vec::new();
                for row in node.children() {
                    let source = self.input.source(row.data.borrow().sourcepos.start.line);
                    sources.push(source);
                    rows.push(row.children().map(|cell| self.inlines(cell)).collect());
                    if !self.retain_table_source {
                        continue;
                    }
                    let line = self.input.source_range(source, source);
                    markdown.push(
                        row.children()
                            .map(|cell| {
                                if cell.first_child().is_none() {
                                    return String::new();
                                }
                                let position = cell.data.borrow().sourcepos;
                                line.get(
                                    position.start.column.saturating_sub(1)..position.end.column,
                                )
                                .unwrap_or_default()
                                .trim()
                                .to_owned()
                            })
                            .collect(),
                    );
                }
                self.push(
                    Kind::Table(Table {
                        markdown,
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
            NodeValue::HtmlBlock(html) => self.html_blocks(&html.literal, start, ctx),
            NodeValue::FootnoteDefinition(note) => {
                let mut body = Self::new(
                    self.input,
                    self.options,
                    self.icons,
                    self.retain_table_source,
                    self.math_glyphs,
                );
                body.next_spoiler = self.next_spoiler;
                body.next_link = self.next_link;
                body.doc.github_slugs = std::mem::take(&mut self.doc.github_slugs);
                body.slug_counts = std::mem::take(&mut self.slug_counts);
                body.children(
                    node,
                    Context {
                        depth: ctx.depth,
                        ..Context::default()
                    },
                    end,
                );
                body.count_fold_sections();
                for block in &mut body.doc.blocks {
                    // Footnote headings have local folds but no document TOC section.
                    block.section = None;
                }
                self.next_spoiler = body.next_spoiler;
                self.next_link = body.next_link;
                self.doc.github_slugs = body.doc.github_slugs;
                self.slug_counts = body.slug_counts;
                for (id, line) in body.doc.anchors {
                    self.anchor_id(id, line);
                }
                self.doc.footnotes.extend(body.doc.footnotes);
                self.doc.footnotes.insert(
                    note.name.clone(),
                    Footnote {
                        source: start,
                        mark: self.icons.footnote_mark(&note.name),
                        text: footnote_text(&body.doc.blocks, self.icons),
                        blocks: body.doc.blocks,
                        folds: body.doc.folds,
                    },
                );
            }
            NodeValue::DescriptionList | NodeValue::DescriptionItem(_) => {
                self.children(node, ctx.clone(), end);
            }
            NodeValue::DescriptionTerm => {
                let mut inside = ctx.clone();
                if let Some(paragraph) = node.first_child() {
                    let source = self
                        .input
                        .source(paragraph.data.borrow().sourcepos.start.line);
                    let mut spans = self.inlines(paragraph);
                    for span in &mut spans {
                        span.style.bold = true;
                    }
                    inside.separated = ctx.separated;
                    self.prose_block(spans, source, &inside);
                }
            }
            NodeValue::DescriptionDetails => {
                let mut inside = ctx.clone();
                inside.prefixes.push(Prefix::Description);
                self.children(node, inside, end);
            }
            _ => self.children(node, ctx.clone(), end),
        }
    }

    fn inlines<'n>(&mut self, node: &'n AstNode<'n>) -> Vec<Span> {
        self.inlines_at(node, None)
    }

    fn inlines_at<'n>(&mut self, node: &'n AstNode<'n>, source: Option<usize>) -> Vec<Span> {
        self.inline_nodes(node.children(), source)
    }

    fn inline_nodes<'n>(
        &mut self,
        nodes: impl Iterator<Item = &'n AstNode<'n>>,
        source: Option<usize>,
    ) -> Vec<Span> {
        let mut nodes = nodes.peekable();
        let mut output = Vec::with_capacity(usize::from(nodes.peek().is_some()));
        self.inline_children(nodes, Inline::default(), source, true, &mut output);
        output
    }

    fn inline_children<'n>(
        &mut self,
        nodes: impl Iterator<Item = &'n AstNode<'n>>,
        base: Inline,
        source: Option<usize>,
        extensions: bool,
        output: &mut Vec<Span>,
    ) {
        let mut html = HtmlInline::new(base);
        let mut nodes = nodes.peekable();
        while let Some(child) = nodes.next() {
            let data = child.data.borrow();
            let line = source.unwrap_or_else(|| self.input.source(data.sourcepos.start.line));
            if let NodeValue::HtmlInline(markup) = &data.value {
                if let Some(tag) = html::tag(markup) {
                    self.html_tag(&tag, line, &mut html, output);
                    if source.is_none()
                        && !tag.closing
                        && !tag.self_closing
                        && tag.is("code")
                        && let Some(close) = prepass::inline_code_end(child)
                        && let Some(raw) = self.input.inline_code(
                            data.sourcepos.start,
                            markup,
                            close.data.borrow().sourcepos.start,
                        )
                    {
                        for (_, token) in html::tokens(raw) {
                            match token {
                                html::Token::Text(value) => {
                                    output.push(
                                        html.current()
                                            .span(&html::decode(value).replace('\n', " "), line),
                                    );
                                }
                                html::Token::Tag(tag) => {
                                    self.html_tag(&tag, line, &mut html, output)
                                }
                                html::Token::Comment => (),
                            }
                        }
                        // Leave the closing tag for the normal stack handling.
                        while nodes.next_if(|next| !std::ptr::eq(*next, close)).is_some() {}
                    }
                }
            } else {
                drop(data);
                self.inline(child, html.current().clone(), source, extensions, output);
            }
        }
    }

    fn inline<'n>(
        &mut self,
        node: &'n AstNode<'n>,
        mut inline: Inline,
        source: Option<usize>,
        extensions: bool,
        output: &mut Vec<Span>,
    ) {
        let data = node.data.borrow();
        let position = data.sourcepos.start;
        let line = source.unwrap_or_else(|| self.input.source(position.line));
        if inline.depth >= MAX_AST_DEPTH {
            plain_ast(node, |value, _| {
                output.push(Inline::default().span(value, line));
            });
            return;
        }
        inline.depth += 1;
        let literal = match &data.value {
            NodeValue::Text(value)
                if extensions && inline.style.role != Role::Code && inline.target.is_none() =>
            {
                inline.extensions(value, line, output, &mut self.next_link, self.icons);
                return;
            }
            NodeValue::Text(value) | NodeValue::Raw(value) => Some(value.clone()),
            NodeValue::EscapedTag(value) => {
                output.push(inline.span(value, line));
                self.inline_children(node.children(), inline.clone(), source, false, output);
                if node.first_child().is_some() {
                    output.push(inline.span(value, line));
                }
                return;
            }
            NodeValue::Escaped => {
                self.inline_children(node.children(), inline, source, false, output);
                return;
            }
            NodeValue::ShortCode(shortcode) => Some(shortcode.emoji.clone()),
            NodeValue::Code(code) => {
                inline.style.role = Role::Code;
                Some(code.literal.clone())
            }
            NodeValue::SoftBreak => Some(" ".into()),
            NodeValue::LineBreak => Some("\n".into()),
            NodeValue::Math(formula) => {
                inline.style.role = Role::Code;
                if let Ok(value) = math::inline_rich(&formula.literal) {
                    Some(math::apply_glyphs(value, self.math_glyphs))
                } else {
                    let (open, close) = if formula.display_math {
                        ("$$", "$$")
                    } else if formula.dollar_math {
                        ("$", "$")
                    } else if source.is_none()
                        && self
                            .input
                            .tex_inline
                            .contains(&(position.line, position.column))
                    {
                        ("\\(", "\\)")
                    } else {
                        ("$`", "`$")
                    };
                    Some(format!("{open}{}{close}", formula.literal))
                }
            }
            NodeValue::Link(link) => {
                inline.link(
                    Target::Link(link.url.clone()),
                    Some(&link.title),
                    self.link_id(),
                );
                None
            }
            NodeValue::WikiLink(link) => {
                inline.link(Target::Wiki(link.url.clone()), None, self.link_id());
                None
            }
            NodeValue::Image(link) => {
                let mut alt = Vec::new();
                self.inline_children(
                    node.children(),
                    Inline {
                        depth: inline.depth,
                        ..Inline::default()
                    },
                    source,
                    true,
                    &mut alt,
                );
                let alt = text::plain(&alt);
                output.push(inline.image(
                    &alt,
                    &link.url,
                    title(&link.title),
                    line,
                    self.link_id(),
                    self.icons,
                ));
                return;
            }
            NodeValue::FootnoteReference(note) => {
                let label = if note.name.chars().all(|c| c.is_ascii_digit()) {
                    note.name.clone()
                } else {
                    note.ix.to_string()
                };
                inline.style.role = Role::Link;
                inline.target = Some(Target::Footnote(note.name.clone()));
                inline.link_id = Some(self.link_id());
                Some(self.icons.footnote_mark(&label))
            }
            NodeValue::Strong => {
                inline.style.bold = true;
                None
            }
            NodeValue::Emph => {
                inline.style.italic = true;
                None
            }
            NodeValue::Strikethrough => {
                inline.style.strike = true;
                None
            }
            NodeValue::Underline => {
                inline.style.underline = true;
                None
            }
            NodeValue::Superscript | NodeValue::Subscript => {
                let mut spans = Vec::new();
                self.inline_children(node.children(), inline.clone(), source, false, &mut spans);
                let text = text::plain(&spans);
                let converted = if matches!(data.value, NodeValue::Superscript) {
                    text::superscript(&text)
                } else {
                    text::subscript(&text)
                };
                if let Some(text) = converted {
                    output.push(inline.span(&text, line));
                } else {
                    output.extend(spans);
                }
                return;
            }
            NodeValue::SpoileredText => {
                inline.spoiler = Some(self.next_spoiler);
                self.next_spoiler += 1;
                None
            }
            NodeValue::TaskItem(_) => return,
            _ => None,
        };
        if let Some(value) = literal {
            output.push(inline.span(&value, line));
        } else {
            self.inline_children(node.children(), inline, source, extensions, output);
        }
    }
}

#[derive(Clone, Default)]
struct Inline {
    depth: usize,
    style: Style,
    target: Option<Target>,
    link_id: Option<usize>,
    title: Option<String>,
    spoiler: Option<usize>,
    script: Option<bool>,
}

impl Inline {
    fn span(&self, value: &str, source: usize) -> Span {
        let value = match self.script {
            Some(true) => text::superscript(value).unwrap_or_else(|| format!("^({value})")),
            Some(false) => text::subscript(value).unwrap_or_else(|| format!("_({value})")),
            None => value.to_owned(),
        };
        Span {
            text: text::safe(&value),
            style: self.style,
            target: self.target.clone(),
            link_id: self.link_id,
            title: self.title.clone(),
            spoiler: self.spoiler,
            media: None,
            source,
            decoration: false,
        }
    }

    fn link(&mut self, target: Target, tooltip: Option<&str>, id: usize) {
        self.style.role = Role::Link;
        self.style.underline = true;
        self.target = Some(target);
        self.link_id = Some(id);
        if let Some(tooltip) = tooltip.and_then(title) {
            self.title = Some(tooltip);
        }
    }

    fn image(
        &self,
        alt: &str,
        src: &str,
        title: Option<String>,
        source: usize,
        id: usize,
        icons: &IconSet,
    ) -> Span {
        let mut span = TextImage.render_with(icons, alt, src);
        span.text = text::safe(&span.text);
        span.style = Style {
            role: Role::Link,
            ..self.style
        };
        span.title = title.or_else(|| self.title.clone());
        span.spoiler = self.spoiler;
        span.source = source;
        span.link_id = Some(id);
        span
    }

    fn extensions(
        &self,
        value: &str,
        source: usize,
        output: &mut Vec<Span>,
        next_link: &mut usize,
        icons: &IconSet,
    ) {
        static EXTENSIONS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"==([^=\n]+)==|!\[\[([^\[\]\n]+)\]\]").unwrap());
        let mut last = 0;
        for matched in EXTENSIONS.captures_iter(value) {
            let whole = matched.get(0).unwrap();
            let mut inline = self.clone();
            let mut media = None;
            let rendered = if let Some(mark) = matched.get(1) {
                if mark.as_str().trim().is_empty()
                    || value[..whole.start()].ends_with('=')
                    || value[whole.end()..].starts_with('=')
                {
                    continue;
                }
                inline.style.highlight = true;
                mark.as_str().to_owned()
            } else {
                let body = matched.get(2).unwrap().as_str();
                let (target, alias) = body.split_once('|').unwrap_or((body, ""));
                let target = target.trim();
                if target.is_empty() {
                    continue;
                }
                let image = target.rsplit_once('.').is_some_and(|(_, ext)| {
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "png" | "jpg" | "jpeg" | "svg" | "gif" | "webp"
                    )
                });
                let label = if alias.trim().is_empty() {
                    target
                } else {
                    alias.trim()
                };
                inline.link(Target::Embed(target.into()), None, *next_link);
                *next_link += 1;
                let kind = if image {
                    text::MediaKind::EmbedImage {
                        label: label.to_owned(),
                    }
                } else {
                    text::MediaKind::EmbedDoc {
                        label: label.to_owned(),
                    }
                };
                let formatted = icons.format_media(&kind);
                media = Some(kind);
                formatted
            };
            if last < whole.start() {
                output.push(self.span(&value[last..whole.start()], source));
            }
            let mut span = inline.span(&rendered, source);
            span.media = media;
            output.push(span);
            last = whole.end();
        }
        if last < value.len() {
            output.push(self.span(&value[last..], source));
        }
    }
}

fn title(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| text::safe(value))
}

static HEADING_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[ \t]+)\{#([^{}\s]+)\}[ \t]*$").unwrap());
static BLOCK_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t]+(\^[A-Za-z0-9-]+)[ \t]*$").unwrap());

fn trim_spans(spans: &mut Vec<Span>) {
    while let Some(first) = spans.first_mut() {
        first.text = first.text.trim_start().to_owned();
        if !first.text.is_empty() {
            break;
        }
        spans.remove(0);
    }
    while let Some(last) = spans.last_mut() {
        last.text.truncate(last.text.trim_end().len());
        if !last.text.is_empty() {
            break;
        }
        spans.pop();
    }
}

fn math_labels(text: &str) -> Vec<String> {
    static LABEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\\+)label\s*\{([^{}]+)\}").unwrap());
    LABEL
        .captures_iter(text)
        .filter(|capture| capture[1].len() % 2 == 1)
        .map(|capture| capture[2].trim().to_owned())
        .collect()
}

fn footnote_text(blocks: &[Block], icons: &IconSet) -> String {
    blocks
        .iter()
        .filter_map(|block| {
            let line = match &block.kind {
                Kind::Prose(spans)
                | Kind::Heading { title: spans, .. }
                | Kind::Summary { title: spans, .. } => text::plain(spans),
                Kind::Table(table) => table
                    .rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| text::plain(cell))
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                other => other.snippet()?.to_owned(),
            };
            let mut prefix = String::new();
            for part in &block.prefixes {
                match part {
                    Prefix::List(mark) => prefix.push_str(mark),
                    Prefix::Bullet { depth, shown: true } => {
                        prefix.push_str(&icons.bullet_prefix(*depth));
                    }
                    Prefix::Bullet {
                        depth,
                        shown: false,
                    } => {
                        prefix.push_str(&" ".repeat(icons.bullet_indent_width(*depth)));
                    }
                    Prefix::Task { state, shown: true } => {
                        prefix.push_str(&icons.task_prefix(*state));
                    }
                    Prefix::Task {
                        state,
                        shown: false,
                    } => {
                        prefix.push_str(&" ".repeat(icons.task_indent_width(*state)));
                    }
                    Prefix::Quote | Prefix::Callout(_) => {
                        prefix.push_str(&icons.typo.quote_inline);
                        prefix.push(' ');
                    }
                    Prefix::Description => prefix.push_str("  "),
                }
            }
            Some(format!("{prefix}{line}"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Default)]
struct CodeInfo {
    language: String,
    file: String,
    id: Option<String>,
    hl_lines: Vec<RangeInclusive<usize>>,
}

fn line_highlights(value: &str) -> impl Iterator<Item = RangeInclusive<usize>> {
    value
        .trim_matches(['{', '}'])
        .split([',', ' ', '\t'])
        .filter_map(|range| {
            let (first, last) = range.split_once('-').unwrap_or((range, range));
            let (first, last) = (first.parse::<usize>().ok()?, last.parse::<usize>().ok()?);
            (first > 0 && first <= last).then_some(first..=last)
        })
}

fn code_info(info: &str) -> CodeInfo {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"[^\s{}=]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|\{[^{}]*\}|[^\s{}]+))?|\{[0-9, \t-]+\}"#,
        )
        .unwrap()
    });
    let mut spec = CodeInfo::default();
    let mut legacy = Vec::new();
    let pandoc = info.trim_start().starts_with('{');
    for (index, token) in TOKEN.find_iter(info).map(|m| m.as_str()).enumerate() {
        if let Some((key, value)) = token.split_once('=') {
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(value);
            match key.trim() {
                "title" => spec.file = value.into(),
                "hl_lines" | "hl" => spec.hl_lines.extend(line_highlights(value)),
                _ => (),
            }
        } else if let Some(class) = token.strip_prefix('.') {
            if spec.language.is_empty() {
                spec.language = class.into();
            }
        } else if let Some(id) = token.strip_prefix('#') {
            spec.id = Some(id.into());
        } else if token.starts_with('{') {
            spec.hl_lines.extend(line_highlights(token));
        } else if index == 0 && !pandoc {
            let (language, file) = token.split_once(':').unwrap_or((token, ""));
            spec.language = language.into();
            spec.file = file.into();
        } else if !pandoc {
            legacy.push(token);
        }
    }
    if spec.file.is_empty() {
        spec.file = legacy.join(" ");
    }
    spec
}

/// Canonicalize semantic media placeholders inside a heading so generated
/// anchors and persisted fold keys stay invariant across icon presets and
/// custom `IconOverrides` without misclassifying ordinary links.
fn canonical_heading_label(title: &[Span]) -> String {
    let mut out = String::new();
    for span in title {
        match &span.media {
            Some(text::MediaKind::Image { alt, url }) => {
                out.push_str("[IMG] ");
                out.push_str(if alt.is_empty() { "Image" } else { alt });
                out.push_str(" \u{2014} ");
                out.push_str(&text::safe(url));
            }
            Some(text::MediaKind::EmbedImage { label }) => {
                out.push_str("[IMG] ");
                out.push_str(label);
            }
            Some(text::MediaKind::EmbedDoc { label }) => {
                out.push_str("[EMBED] ");
                out.push_str(label);
            }
            None => out.push_str(&span.text),
        }
    }
    out
}

pub trait ImageRenderer {
    fn render(&self, alt: &str, url: &str) -> Span;
}

pub struct TextImage;

impl TextImage {
    pub fn render_with(&self, icons: &IconSet, alt: &str, url: &str) -> Span {
        let media = text::MediaKind::Image {
            alt: alt.to_owned(),
            url: url.to_owned(),
        };
        Span {
            target: Some(Target::Link(url.into())),
            media: Some(media.clone()),
            ..Span::styled(icons.format_media(&media), Role::Link)
        }
    }
}

impl ImageRenderer for TextImage {
    fn render(&self, alt: &str, url: &str) -> Span {
        self.render_with(&IconSet::default(), alt, url)
    }
}

#[cfg(test)]
mod source_line_tests {
    use super::*;

    #[test]
    fn generated_nodes_inherit_valid_sibling_lines_even_when_end_is_missing() {
        for (input, expected) in [("abc *def*", 7), ("abc\nxyz", 8), ("abc  \nxyz", 8)] {
            let arena = Arena::new();
            let root = parse_document(&arena, input, &Options::default());
            let generated = root.first_child().unwrap().last_child().unwrap();
            let previous = generated.previous_sibling().unwrap();
            {
                let mut data = previous.data.borrow_mut();
                data.sourcepos.start.line = 7;
                data.sourcepos.end.line = 0;
            }
            {
                let mut data = generated.data.borrow_mut();
                data.sourcepos.start.line = 0;
                data.sourcepos.end.line = 0;
            }
            fill_missing_source_lines(root);
            let pos = generated.data.borrow().sourcepos;
            assert_eq!((pos.start.line, pos.end.line), (expected, expected), "{input:?}");
        }
    }
}
