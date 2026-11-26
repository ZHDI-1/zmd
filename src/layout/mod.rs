mod code;
pub mod table;

use std::{collections::HashSet, ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

pub use code::HighlightCache;

use crate::{
    config::{Alignment, CodeWidth, Config, Frontmatter},
    diagram,
    document::{Block, BlockId, Document, FoldId, FoldKind, FoldState, Kind, Prefix, SectionId},
    math,
    text::{self, Glyph, Span, Target},
    theme::{Role, Surface},
};

#[derive(Clone, Debug, Default)]
pub enum CopyLine {
    #[default]
    None,
    Text {
        logical: usize,
        text: Arc<str>,
        bytes: Range<usize>,
    },
    Table {
        id: BlockId,
        row: usize,
    },
    Snippet(BlockId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LargeHeading {
    First(u8),
    Second(u8),
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub x: usize,
    pub prefix: Vec<Glyph>,
    pub content: Vec<Glyph>,
    pub width: usize,
    pub source: usize,
    pub block: Option<BlockId>,
    pub section: Option<SectionId>,
    pub fold: Option<FoldId>,
    pub surface: Option<Surface>,
    pub cap: Option<u8>,
    pub table_cards: bool,
    pub large: Option<LargeHeading>,
    pub copy: CopyLine,
}

impl Line {
    pub fn content_start(&self) -> usize {
        let leading = self
            .content
            .iter()
            .position(|g| g.copy.is_some() || g.target.is_some())
            .unwrap_or(0);
        self.x
            + self.prefix.iter().map(|glyph| glyph.width).sum::<usize>()
            + self.content[..leading]
                .iter()
                .map(|glyph| glyph.width)
                .sum::<usize>()
    }

    pub fn content_width(&self) -> usize {
        self.content.iter().map(|g| g.width).sum()
    }

    pub fn decorate(&mut self, text: impl Into<String>, role: Role) {
        self.content
            .extend(text::glyphs(&[Span::decoration(text, role)], false));
    }

    pub fn target(&self, col: usize) -> Option<&Target> {
        let mut x = 0;
        let mut first = None;
        let mut count = 0;
        let mut prior = None;
        for g in &self.content {
            if let Some(target) = &g.target {
                first.get_or_insert(target);
                count += usize::from(prior != Some(target));
                if (x..x + g.width).contains(&col) {
                    return Some(target);
                }
                prior = Some(target);
            } else if g.copy.is_some() {
                prior = None;
            }
            x += g.width;
        }
        if count == 1 { first } else { None }
    }

    pub fn plain(&self, pan: usize, viewport: usize) -> String {
        let mut result = " ".repeat(self.x.min(viewport));
        let mut screen = self.x;
        for g in &self.prefix {
            if screen + g.width > viewport {
                return result;
            }
            result.push_str(&g.text);
            screen += g.width;
        }
        let mut column = 0;
        for g in &self.content {
            if column >= pan {
                if screen + g.width > viewport {
                    break;
                }
                result.push_str(&g.text);
                screen += g.width;
            } else if column + g.width > pan {
                let gap = column + g.width - pan;
                if screen + gap > viewport {
                    break;
                }
                result.push_str(&" ".repeat(gap));
                screen += gap;
            }
            column += g.width;
        }
        result
    }
}

#[derive(Clone, Copy)]
pub struct LayoutOptions<'a> {
    pub config: &'a Config,
    pub width: usize,
    pub osc66: bool,
    pub light: bool,
    pub source_blocks: &'a HashSet<BlockId>,
    pub zoom: Option<BlockId>,
    pub raw: Option<BlockId>,
}

struct LineContext {
    x: usize,
    width: usize,
    source: usize,
    block: BlockId,
    section: Option<SectionId>,
    fold: Option<FoldId>,
    first: Vec<Glyph>,
    continuation: Vec<Glyph>,
    surface: Option<Surface>,
}

impl LineContext {
    fn line(&self, first: bool) -> Line {
        Line {
            x: self.x,
            width: self.width,
            source: self.source,
            block: Some(self.block),
            section: self.section,
            fold: self.fold,
            surface: self.surface,
            prefix: if first {
                self.first.clone()
            } else {
                self.continuation.clone()
            },
            ..Line::default()
        }
    }

    fn limit(&self) -> usize {
        self.width
            .saturating_sub(self.first.iter().map(|glyph| glyph.width).sum::<usize>())
            .max(1)
    }
}

pub struct Layout<'a> {
    pub lines: Vec<Line>,
    options: LayoutOptions<'a>,
    logical: usize,
}

pub fn build(
    doc: &Document,
    folds: &FoldState,
    options: LayoutOptions<'_>,
    syntax: &mut HighlightCache,
) -> Vec<Line> {
    let mut layout = Layout {
        lines: Vec::new(),
        options,
        logical: 0,
    };
    if let Some(id) = options.zoom.or(options.raw) {
        if let Some(block) = doc.blocks.get(id) {
            let context = layout.context(doc, id, block, true);
            layout.block(doc, block, &context, folds, syntax);
        }
    } else {
        let closed: Vec<_> = doc
            .folds
            .iter()
            .map(|fold| {
                !(fold.kind == FoldKind::Frontmatter
                    && options.config.frontmatter == Frontmatter::Open
                    && !folds.0.contains_key(&fold.key))
                    && (folds.closed(fold)
                        || (fold.kind == FoldKind::Frontmatter
                            && options.config.frontmatter == Frontmatter::Closed
                            && !folds.0.contains_key(&fold.key)))
            })
            .collect();
        let mut unavailable = Vec::with_capacity(doc.folds.len());
        for (id, fold) in doc.folds.iter().enumerate() {
            let hidden = fold.kind == FoldKind::Frontmatter
                && options.config.frontmatter == Frontmatter::Hidden;
            unavailable.push(
                hidden || closed[id] || fold.parent.is_some_and(|parent| unavailable[parent]),
            );
        }
        for (id, block) in doc.blocks.iter().enumerate() {
            if block.owner.is_some_and(|id| unavailable[id])
                || block.fold.is_some_and(|id| {
                    doc.folds[id].kind == FoldKind::Frontmatter
                        && options.config.frontmatter == Frontmatter::Hidden
                })
            {
                continue;
            }
            let context = layout.context(doc, id, block, false);
            if block.separated && !layout.lines.is_empty() {
                let mut empty = context.line(false);
                empty.block = None;
                empty.width = 0;
                empty.surface = None;
                if empty.prefix.iter().all(|g| g.text.trim().is_empty()) {
                    empty.prefix.clear();
                    empty.x = 0;
                }
                layout.lines.push(empty);
            }
            layout.block(doc, block, &context, folds, syntax);
        }
    }
    if layout.lines.is_empty() {
        layout.lines.push(Line {
            source: 1,
            ..Line::default()
        });
    }
    layout.lines
}

impl Layout<'_> {
    fn context(&self, doc: &Document, id: usize, block: &Block, isolated: bool) -> LineContext {
        let config = self.options.config;
        let width = self.options.width.max(1);
        let margins = usize::from(width >= 12);
        let body = if config.alignment == Alignment::Full {
            width.saturating_sub(margins * 2)
        } else {
            config.measure.min(width.saturating_sub(margins * 2))
        }
        .max(1);
        let mut x = if config.alignment == Alignment::Center {
            (width - body) / 2
        } else {
            margins
        };
        let mut budget = body;
        let mut prefix = Vec::new();
        let mut continuation = Vec::new();
        let mut surface = None;
        let full_code = config.code_width == CodeWidth::Full
            && block.kind.snippet().is_some()
            && block.prefixes.is_empty();
        if isolated || full_code {
            x = 0;
            budget = width;
        } else {
            if matches!(block.kind, Kind::Table(_)) {
                budget = width
                    .saturating_sub(margins * 2)
                    .min(config.max_table_width);
                x = if config.alignment == Alignment::Center {
                    (width - budget) / 2
                } else {
                    margins
                };
            }
            if config.org_indent {
                let level = block
                    .section
                    .map_or(1, |section| doc.sections[section].level);
                let indent = config.indent_width.max(1);
                let max = budget.saturating_sub(8) / indent;
                let n = usize::from(level.saturating_sub(1)).min(max);
                let guide = format!("│{}", " ".repeat(indent - 1)).repeat(n);
                prefix.push(Span::decoration(&guide, Role::Guide));
                continuation.push(Span::decoration(guide, Role::Guide));
            }
            for item in &block.prefixes {
                let (first, next, role) = match item {
                    Prefix::Quote => ("▋ ".into(), "▋ ".into(), Role::Guide),
                    Prefix::Callout(slot) => {
                        surface = Some(Surface::Callout(*slot));
                        ("▋ ".into(), "▋ ".into(), Role::Callout(*slot))
                    }
                    Prefix::List(marker) => {
                        (marker.clone(), " ".repeat(text::width(marker)), Role::Muted)
                    }
                };
                let used: usize = prefix.iter().map(|s: &Span| text::width(&s.text)).sum();
                if used + text::width(&first) + 2 > budget {
                    break;
                }
                prefix.push(Span::decoration(first, role));
                continuation.push(Span::decoration(next, role));
            }
        }
        LineContext {
            x,
            width: budget,
            source: block.source,
            block: id,
            section: block.section,
            fold: block.fold.or(block.owner),
            first: text::glyphs(&prefix, false),
            continuation: text::glyphs(&continuation, false),
            surface,
        }
    }

    fn block(
        &mut self,
        doc: &Document,
        block: &Block,
        ctx: &LineContext,
        folds: &FoldState,
        syntax: &mut HighlightCache,
    ) {
        let badge = block.fold.and_then(|id| {
            let fold = &doc.folds[id];
            let closed = folds.0.get(&fold.key).copied().unwrap_or_else(|| {
                if fold.kind == FoldKind::Frontmatter {
                    self.options.config.frontmatter == Frontmatter::Closed
                } else {
                    fold.closed
                }
            });
            closed.then(|| {
                let lines = fold.lines.end().saturating_sub(*fold.lines.start());
                let sections = fold.sections;
                format!(
                    "  ▸ {sections} {} · {lines} {}",
                    if sections == 1 { "section" } else { "sections" },
                    if lines == 1 { "line" } else { "lines" }
                )
            })
        });
        match &block.kind {
            Kind::Prose(spans) => self.prose(ctx, spans, None, None),
            Kind::Heading { level, title } => self.heading(ctx, title, *level, badge.as_deref()),
            Kind::Rule => {
                let mut line = ctx.line(true);
                line.decorate("─".repeat(ctx.limit().min(24)), Role::Rule);
                self.lines.push(line);
            }
            Kind::Summary { title, callout } => {
                let mut spans = Vec::new();
                let mut surface = Some(Surface::Header);
                let role = if let Some(callout) = callout {
                    let role = Role::Callout(callout.color);
                    spans.push(Span::decoration(
                        format!("┃ {} ", callout.icon(self.options.config.icons)),
                        role,
                    ));
                    surface = Some(Surface::Callout(callout.color));
                    role
                } else {
                    spans.push(Span::decoration(
                        if block
                            .fold
                            .is_some_and(|id| doc.folds[id].kind == FoldKind::Frontmatter)
                        {
                            "╭─ "
                        } else {
                            "⌄ "
                        },
                        Role::Link,
                    ));
                    Role::Link
                };
                let mut label = Span::styled(title, role);
                label.style.bold = true;
                spans.push(label);
                if let Some(badge) = badge {
                    spans.push(Span::decoration(badge, Role::Muted));
                }
                self.prose(ctx, &spans, surface, None);
            }
            Kind::Properties(values) => {
                for (key, value, source) in values {
                    let spans = [
                        Span::styled(format!("{key}  "), Role::Link),
                        Span {
                            source: *source,
                            ..Span::new(value)
                        },
                    ];
                    let at = self.lines.len();
                    self.prose(ctx, &spans, Some(Surface::Code), None);
                    for line in &mut self.lines[at..] {
                        line.source = *source;
                    }
                }
            }
            Kind::Table(table) => table::render(
                self,
                ctx,
                table,
                self.options.config.table_style,
                self.options.zoom.is_some(),
            ),
            Kind::Code {
                language,
                file,
                text,
                first_line,
            } => {
                let raw = self.options.raw.is_some();
                if !raw {
                    self.code_header(ctx, language, file, text);
                }
                let styled = if raw {
                    None
                } else {
                    Some(syntax.get(
                        language,
                        file,
                        text,
                        self.options.light,
                        self.options.config.highlight_line_limit,
                    ))
                };
                self.code_lines(
                    ctx,
                    text,
                    *first_line,
                    styled.as_deref().map(Vec::as_slice),
                    if language == "diff" && !raw {
                        CodeDisplay::Diff
                    } else if raw {
                        CodeDisplay::Raw
                    } else {
                        CodeDisplay::Normal
                    },
                );
            }
            Kind::Diagram { text, first_line } => {
                let source = self.options.source_blocks.contains(&ctx.block);
                let rendered = (!(source || self.options.raw.is_some()))
                    .then(|| diagram::render(text, ctx.limit()))
                    .flatten();
                self.figure(ctx, rendered, "Mermaid", text, *first_line, source);
            }
            Kind::Math { text, first_line } => {
                let source = self.options.source_blocks.contains(&ctx.block);
                let rendered = (!(source || self.options.raw.is_some()))
                    .then(|| math::display(text, ctx.limit()))
                    .flatten()
                    .map(|rows| {
                        rows.into_iter()
                            .map(|row| vec![Span::styled(row, Role::Code)])
                            .collect()
                    });
                self.figure(ctx, rendered, "LaTeX", text, *first_line, source);
            }
        }
    }

    fn prose(
        &mut self,
        ctx: &LineContext,
        spans: &[Span],
        surface: Option<Surface>,
        width: Option<usize>,
    ) {
        let glyphs = text::glyphs(spans, self.options.config.pangu);
        let rendered = text::wrap(&glyphs, width.unwrap_or_else(|| ctx.limit()));
        self.logical += 1;
        let original: Arc<str> = Arc::from(text::safe(&text::plain(spans)));
        for (i, part) in rendered.iter().enumerate() {
            let mut line = ctx.line(i == 0);
            line.surface = surface.or(ctx.surface);
            line.content = glyphs[part.clone()].to_vec();
            line.source = line
                .content
                .iter()
                .find(|g| g.source > 0 && !g.text.trim().is_empty())
                .map_or(ctx.source, |g| g.source);
            let start = glyphs[..part.start]
                .last()
                .and_then(|g| g.copy.as_ref().map(|range| range.end))
                .or_else(|| {
                    glyphs
                        .get(part.start)
                        .and_then(|g| g.copy.as_ref().map(|range| range.start))
                })
                .unwrap_or_else(|| {
                    glyphs[..part.start]
                        .iter()
                        .rev()
                        .find_map(|g| g.copy.as_ref().map(|range| range.end))
                        .unwrap_or(0)
                });
            let end = rendered.get(i + 1).map_or(original.len(), |next| {
                glyphs[next.start..]
                    .iter()
                    .find_map(|g| g.copy.as_ref().map(|range| range.start))
                    .unwrap_or(original.len())
            });
            if start < end {
                line.copy = CopyLine::Text {
                    logical: self.logical,
                    text: Arc::clone(&original),
                    bytes: start..end,
                };
            }
            self.lines.push(line);
        }
    }

    fn heading(&mut self, ctx: &LineContext, title: &[Span], level: u8, badge: Option<&str>) {
        let scaled =
            self.options.osc66 && level <= self.options.config.osc66_levels && ctx.limit() >= 8;
        let role = Role::Heading(level);
        let band = (level <= 2).then_some(Surface::Heading(level));
        let mut title = title.to_vec();
        for span in &mut title {
            if span.style.role == Role::Text {
                span.style.role = role;
            }
            span.style.bold = true;
            if band.is_none() && !scaled {
                span.style.underline = true;
            }
        }
        if scaled {
            let start = self.lines.len();
            self.prose(ctx, &title, band, Some(ctx.limit() / 2));
            let headings: Vec<_> = self.lines.drain(start..).collect();
            for mut line in headings {
                let mut second = line.clone();
                line.large = Some(LargeHeading::First(level));
                second.large = Some(LargeHeading::Second(level));
                second.copy = CopyLine::None;
                self.lines.extend([line, second]);
            }
            if let Some(badge) = badge {
                let mut line = ctx.line(false);
                line.decorate(badge.trim_start(), Role::Muted);
                self.lines.push(line);
            }
        } else {
            if band.is_some() {
                let mut cap = ctx.line(true);
                cap.cap = Some(level);
                cap.decorate("▄".repeat(ctx.limit()), role);
                self.lines.push(cap);
            }
            let mark =
                ["▰ ", "▰ ", "▸ ", "▹ ", "│ ", "╎ "][usize::from(level.saturating_sub(1)).min(5)];
            title.insert(0, Span::decoration(mark, role));
            if let Some(badge) = badge {
                title.push(Span::decoration(badge, Role::Muted));
            }
            self.prose(ctx, &title, band, None);
            if band.is_some() {
                let mut cap = ctx.line(false);
                cap.cap = Some(level);
                cap.decorate("▀".repeat(ctx.limit()), role);
                self.lines.push(cap);
            }
        }
    }

    fn code_header(&mut self, ctx: &LineContext, lang: &str, file: &str, code: &str) {
        let detail = if file.is_empty() {
            String::new()
        } else {
            format!(" · {file}")
        };
        let count = code.split('\n').count();
        let mut line = ctx.line(true);
        line.surface = Some(Surface::Header);
        line.decorate(
            format!(
                "╭─ {lang}{detail} · {count} {}",
                if count == 1 { "line" } else { "lines" }
            ),
            Role::Link,
        );
        self.lines.push(line);
    }

    fn figure(
        &mut self,
        ctx: &LineContext,
        rendered: Option<Vec<Vec<Span>>>,
        lang: &str,
        code: &str,
        first: usize,
        source: bool,
    ) {
        self.code_header(
            ctx,
            lang,
            if rendered.is_some() {
                "s · source"
            } else if source {
                "s · render"
            } else {
                "source fallback · s to retry"
            },
            code,
        );
        if let Some(rows) = rendered {
            for spans in rows {
                let mut line = ctx.line(false);
                line.surface = Some(Surface::Code);
                line.content = text::glyphs(&spans, false);
                line.copy = CopyLine::Snippet(ctx.block);
                self.lines.push(line);
            }
        } else {
            self.code_lines(ctx, code, first, None, CodeDisplay::Normal);
        }
    }

    fn code_lines(
        &mut self,
        ctx: &LineContext,
        code: &str,
        first_line: usize,
        stylings: Option<&[Vec<Span>]>,
        display: CodeDisplay,
    ) {
        let options = self.options.config;
        let raw = matches!(display, CodeDisplay::Raw);
        let numbers = options.line_numbers && !raw;
        let digits = code.split('\n').count().to_string().len();
        let wrap = options.code_wrap && !raw;
        for (index, source) in code.split('\n').enumerate() {
            let mut fallback = [Span::default()];
            let spans = if let Some(spans) = stylings.and_then(|lines| lines.get(index)) {
                spans
            } else {
                fallback[0].text = source.into();
                &fallback[..]
            };
            let mut glyphs = text::glyphs(spans, false);
            let original: Arc<str> = Arc::from(text::safe(source));
            let mut column = 0;
            for glyph in &mut glyphs {
                if glyph
                    .copy
                    .as_ref()
                    .and_then(|range| original.as_bytes().get(range.start).copied())
                    == Some(b'\t')
                {
                    let tab = options.tab_width.max(1);
                    glyph.width = tab - column % tab;
                    glyph.text = " ".repeat(glyph.width);
                }
                column += glyph.width;
            }
            let surface = match display {
                CodeDisplay::Diff if source.starts_with('+') && !source.starts_with("+++ ") => {
                    Some(Surface::Insert)
                }
                CodeDisplay::Diff if source.starts_with('-') && !source.starts_with("--- ") => {
                    Some(Surface::Delete)
                }
                CodeDisplay::Raw => None,
                _ => Some(Surface::Code),
            };
            self.logical += 1;
            let margin = if numbers { digits + 2 } else { 0 };
            let mut from = 0;
            loop {
                let marker = usize::from(from > 0) * 2;
                let limit = ctx.limit().saturating_sub(margin + marker).max(1);
                let mut end = glyphs.len();
                if wrap {
                    let mut measured = 0;
                    end = from
                        + glyphs[from..]
                            .iter()
                            .take_while(|g| {
                                measured += g.width;
                                measured <= limit
                            })
                            .count()
                            .max(usize::from(from < glyphs.len()));
                }
                let mut line = ctx.line(false);
                line.source = first_line + index;
                line.surface = surface.or(ctx.surface);
                if numbers {
                    let number = if from == 0 {
                        format!("{:>digits$}  ", index + 1)
                    } else {
                        " ".repeat(margin)
                    };
                    line.prefix.extend(text::glyphs(
                        &[Span::decoration(number, Role::Muted)],
                        false,
                    ));
                }
                if marker > 0 {
                    line.prefix
                        .extend(text::glyphs(&[Span::decoration("↪ ", Role::Muted)], false));
                }
                line.content.extend_from_slice(&glyphs[from..end]);
                let start = glyphs
                    .get(from)
                    .and_then(|g| g.copy.as_ref().map(|range| range.start))
                    .unwrap_or(0);
                let stop = glyphs
                    .get(end)
                    .and_then(|g| g.copy.as_ref().map(|range| range.start))
                    .unwrap_or(original.len());
                line.copy = CopyLine::Text {
                    logical: self.logical,
                    text: Arc::clone(&original),
                    bytes: start..stop,
                };
                self.lines.push(line);
                if end == glyphs.len() {
                    break;
                }
                from = end;
            }
        }
    }
}

#[derive(Clone, Copy)]
enum CodeDisplay {
    Normal,
    Diff,
    Raw,
}

pub fn closest(lines: &[Line], source: usize) -> usize {
    lines
        .iter()
        .enumerate()
        .min_by_key(|(_, line)| (line.source.abs_diff(source), line.copy_is_empty()))
        .map_or(0, |(i, _)| i)
}

impl Line {
    fn copy_is_empty(&self) -> bool {
        matches!(self.copy, CopyLine::None)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub anchor: Cursor,
    pub end: Cursor,
    pub linewise: bool,
}

impl Selection {
    pub fn columns(self, row: usize) -> Option<Range<usize>> {
        let (a, b) = (self.anchor.min(self.end), self.anchor.max(self.end));
        if !(a.row..=b.row).contains(&row) {
            return None;
        }
        let from = if row == a.row && !self.linewise {
            a.col
        } else {
            0
        };
        let to = if row == b.row && !self.linewise {
            b.col.saturating_add(1)
        } else {
            usize::MAX
        };
        Some(from..to)
    }
}

pub fn semantic_copy(doc: &Document, lines: &[Line], selection: Selection, tsv: bool) -> String {
    enum Part {
        Text(usize, String),
        Table(BlockId, Vec<usize>),
        Snippet(BlockId),
        Gap,
    }
    let mut parts = Vec::new();
    let first = selection.anchor.row.min(selection.end.row);
    let last = selection.anchor.row.max(selection.end.row);
    for (row, line) in lines.iter().enumerate().take(last + 1).skip(first) {
        let Some(columns) = selection.columns(row) else {
            continue;
        };
        match &line.copy {
            CopyLine::Text {
                logical,
                text,
                bytes,
            } => {
                let left_partial = columns.start > 0;
                let right_partial = columns.end < line.content_width();
                let mut col = 0;
                let first = line
                    .content
                    .iter()
                    .filter_map(|g| {
                        let start = col;
                        col += g.width;
                        (col > columns.start && start < columns.end)
                            .then_some(g.copy.clone())
                            .flatten()
                    })
                    .collect::<Vec<_>>();
                if first.is_empty() && (left_partial || right_partial) {
                    continue;
                }
                let start = if left_partial {
                    first.first().map_or(bytes.start, |r| r.start)
                } else {
                    bytes.start
                };
                let end = if right_partial {
                    first.last().map_or(bytes.end, |r| r.end)
                } else {
                    bytes.end
                };
                let Some(piece) = text.get(start..end) else {
                    continue;
                };
                if let Some(Part::Text(id, accumulated)) = parts.last_mut()
                    && id == logical
                {
                    accumulated.push_str(piece);
                } else {
                    parts.push(Part::Text(*logical, piece.to_owned()));
                }
            }
            CopyLine::Table { id, row } => {
                if let Some(Part::Table(last, rows)) = parts.last_mut()
                    && last == id
                {
                    if rows.last() != Some(row) {
                        rows.push(*row);
                    }
                } else {
                    parts.push(Part::Table(*id, vec![*row]));
                }
            }
            CopyLine::Snippet(id) => {
                if !matches!(parts.last(), Some(Part::Snippet(prev)) if prev == id) {
                    parts.push(Part::Snippet(*id));
                }
            }
            CopyLine::None if line.block.is_none() && !parts.is_empty() => parts.push(Part::Gap),
            CopyLine::None => (),
        }
    }
    while matches!(parts.last(), Some(Part::Gap)) {
        parts.pop();
    }
    parts
        .into_iter()
        .filter_map(|part| match part {
            Part::Text(_, text) => Some(text),
            Part::Table(id, rows) => match &doc.blocks[id].kind {
                Kind::Table(table) => Some(table::copy(table, rows, tsv)),
                _ => None,
            },
            Part::Snippet(id) => doc.blocks[id].kind.snippet().map(str::to_owned),
            Part::Gap => Some(String::new()),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn word_at(line: &Line, column: usize) -> String {
    let mut at = 0;
    let mut current = String::new();
    let mut previous = String::new();
    for glyph in &line.content {
        let ch = glyph.text.chars().next().unwrap_or(' ');
        let word = glyph.copy.is_some() && (ch.is_alphanumeric() || ch == '_');
        if !current.is_empty() && (!word || text::cjk(ch)) {
            if column < at {
                return current;
            }
            previous = std::mem::take(&mut current);
        }
        if word {
            if text::cjk(ch) {
                if column < at + glyph.width {
                    return glyph.text.clone();
                }
                previous.clone_from(&glyph.text);
            } else {
                current.push_str(&glyph.text);
            }
        }
        at += glyph.width;
    }
    if current.is_empty() {
        previous
    } else {
        current
    }
}

pub fn word_starts(line: &Line) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut previous = None;
    for glyph in &line.content {
        let ch = glyph
            .text
            .graphemes(true)
            .next()
            .and_then(|g| g.chars().next())
            .unwrap_or(' ');
        if !ch.is_whitespace() && glyph.copy.is_some() {
            if previous.is_none_or(|p: char| {
                p.is_whitespace()
                    || p.is_alphanumeric() != ch.is_alphanumeric()
                    || text::cjk(p)
                    || text::cjk(ch)
            }) {
                out.push(at);
            }
            previous = Some(ch);
        } else {
            previous = None;
        }
        at += glyph.width;
    }
    out
}
