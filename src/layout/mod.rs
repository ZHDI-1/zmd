pub(crate) mod code;
pub mod table;

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io,
    ops::{Range, RangeInclusive},
    sync::Arc,
};
use unicode_segmentation::UnicodeSegmentation;

pub use code::HighlightCache;

use crate::{
    config::{Alignment, CodeWidth, Config, Frontmatter, ListSpacing, RuleStyle},
    diagram,
    document::{Block, BlockId, Document, FoldId, FoldKind, FoldState, Kind, Prefix, SectionId},
    icons::{HeaderKind, IconSet},
    math, terminal,
    text::{self, Glyph, Span, Target},
    theme::{Role, Surface, SyntaxTheme},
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
    pub prefix_surfaces: Vec<Option<Surface>>,
    pub container_ends: Vec<(usize, Option<Surface>)>,
    pub cursor_x: Option<usize>,
    pub content: Vec<Glyph>,
    pub width: usize,
    pub source: usize,
    pub block: Option<BlockId>,
    pub section: Option<SectionId>,
    pub fold: Option<FoldId>,
    pub surface: Option<Surface>,
    pub table_cards: bool,
    pub large: Option<LargeHeading>,
    pub copy: CopyLine,
}

impl Line {
    pub fn content_start(&self) -> usize {
        let leading = self
            .content
            .iter()
            .position(|g| g.copy.is_some() || g.target().is_some())
            .unwrap_or(0);
        self.x
            + self.prefix.iter().map(|glyph| glyph.width()).sum::<usize>()
            + self.content[..leading]
                .iter()
                .map(|glyph| glyph.width())
                .sum::<usize>()
    }

    pub fn content_width(&self) -> usize {
        self.content.iter().map(|g| g.width()).sum()
    }

    pub(crate) fn horizontal_overflow(&self) -> usize {
        let prefix: usize = self.prefix.iter().map(Glyph::width).sum();
        self.content_width()
            .saturating_sub(self.width.saturating_sub(prefix))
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
            if let Some(target) = g.target() {
                first.get_or_insert(target);
                count += usize::from(prior != Some(target));
                if (x..x + g.width()).contains(&col) {
                    return Some(target);
                }
                prior = Some(target);
            } else if g.copy.is_some() {
                prior = None;
            }
            x += g.width();
        }
        if count == 1 { first } else { None }
    }

    pub fn plain(&self, pan: usize, viewport: usize) -> String {
        let mut result = " ".repeat(self.x.min(viewport));
        let mut screen = self.x;
        for g in &self.prefix {
            if screen + g.width() > viewport {
                return result;
            }
            result.push_str(&g.text);
            screen += g.width();
        }
        let mut column = 0;
        for g in &self.content {
            if column >= pan {
                if screen + g.width() > viewport {
                    break;
                }
                result.push_str(&g.text);
                screen += g.width();
            } else if column + g.width() > pan {
                let gap = column + g.width() - pan;
                if screen + gap > viewport {
                    break;
                }
                result.push_str(&" ".repeat(gap));
                screen += gap;
            }
            column += g.width();
        }
        result
    }
}

#[derive(Clone, Copy)]
pub struct LayoutOptions<'a> {
    pub config: &'a Config,
    pub icons: Option<&'a IconSet>,
    pub width: usize,
    pub osc66: bool,
    pub syntax: SyntaxTheme,
    pub source_blocks: &'a HashSet<BlockId>,
    pub zoom: Option<BlockId>,
    pub raw: Option<BlockId>,
    pub headless: bool,
    pub revealed_spoilers: Option<&'a HashSet<usize>>,
}

pub(crate) fn glyphs_with_icons(icons: &IconSet, spans: &[Span], pangu: bool) -> Vec<Glyph> {
    if spans.iter().any(|span| span.media.is_some()) {
        let resolved: Vec<Span> = spans
            .iter()
            .map(|span| match &span.media {
                Some(media) => Span {
                    text: icons.format_media(media),
                    ..span.clone()
                },
                None => span.clone(),
            })
            .collect();
        text::glyphs(&resolved, pangu)
    } else {
        text::glyphs(spans, pangu)
    }
}

pub fn document_margins(width: usize) -> usize {
    usize::from(width >= 12) + usize::from(width >= 40)
}

pub fn document_x(config: &Config, width: usize, isolated: bool) -> usize {
    if isolated {
        return 0;
    }
    let width = width.max(1);
    let margins = document_margins(width);
    let body = if config.alignment == Alignment::Full {
        width.saturating_sub(margins * 2)
    } else {
        config.measure.min(width.saturating_sub(margins * 2))
    }
    .max(1);
    if config.alignment == Alignment::Center {
        (width - body) / 2
    } else {
        margins
    }
}

#[derive(Clone)]
struct LineContext {
    x: usize,
    width: usize,
    source: usize,
    block: BlockId,
    section: Option<SectionId>,
    fold: Option<FoldId>,
    first: Vec<Glyph>,
    continuation: Vec<Glyph>,
    first_surfaces: Vec<Option<Surface>>,
    cont_surfaces: Vec<Option<Surface>>,
    container_ends: Vec<(usize, Option<Surface>)>,
    surface: Option<Surface>,
    quoted: bool,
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
            prefix_surfaces: if first {
                self.first_surfaces.clone()
            } else {
                self.cont_surfaces.clone()
            },
            container_ends: self.container_ends.clone(),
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
            .saturating_sub(self.first.iter().map(|glyph| glyph.width()).sum::<usize>())
            .max(1)
    }
}

pub struct Layout<'a> {
    pub lines: Vec<Line>,
    options: LayoutOptions<'a>,
    pub(crate) icons: IconSet,
    logical: usize,
    stream: Option<LineStream<'a>>,
    stream_block: bool,
}

struct LineStream<'a> {
    write: &'a mut dyn FnMut(&Line) -> io::Result<()>,
    has_lines: bool,
    trailing_blanks: usize,
    last_cards: bool,
}

pub fn build(
    doc: &Document,
    folds: &FoldState,
    options: LayoutOptions<'_>,
    syntax: &mut HighlightCache,
) -> Vec<Line> {
    build_inner(doc, folds, options, syntax, None).expect("in-memory layout has no writer")
}

pub(crate) fn stream(
    doc: &Document,
    folds: &FoldState,
    options: LayoutOptions<'_>,
    syntax: &mut HighlightCache,
    write: &mut dyn FnMut(&Line) -> io::Result<()>,
) -> io::Result<()> {
    debug_assert!(options.headless);
    build_inner(doc, folds, options, syntax, Some(write))?;
    Ok(())
}

fn build_inner<'a>(
    doc: &Document,
    folds: &FoldState,
    options: LayoutOptions<'a>,
    syntax: &mut HighlightCache,
    write: Option<&'a mut dyn FnMut(&Line) -> io::Result<()>>,
) -> io::Result<Vec<Line>> {
    let icons = options
        .icons
        .cloned()
        .unwrap_or_else(|| IconSet::from_config(options.config));
    let mut layout = Layout {
        lines: Vec::new(),
        options,
        icons,
        logical: 0,
        stream: write.map(|write| LineStream {
            write,
            has_lines: false,
            trailing_blanks: 0,
            last_cards: false,
        }),
        stream_block: false,
    };
    if let Some(id) = options.zoom.or(options.raw) {
        if let Some(block) = doc.blocks.get(id) {
            let context = layout.context(doc, id, block, true);
            layout.block(doc, block, &context, folds, syntax)?;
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
        let mut unavailable = vec![false; doc.folds.len()];
        let mut computed = vec![false; doc.folds.len()];
        for start_id in 0..doc.folds.len() {
            let mut chain = Vec::new();
            let mut cur = start_id;
            let mut value = false;
            loop {
                if computed[cur] {
                    value = unavailable[cur];
                    break;
                }
                let fold = &doc.folds[cur];
                let hidden = fold.kind == FoldKind::Frontmatter
                    && options.config.frontmatter == Frontmatter::Hidden;
                if hidden || closed[cur] {
                    chain.push(cur);
                    value = true;
                    break;
                }
                chain.push(cur);
                match fold.parent {
                    Some(parent) if parent < doc.folds.len() && !chain.contains(&parent) => {
                        cur = parent;
                    }
                    _ => break,
                }
            }
            for id in chain {
                unavailable[id] = value;
                computed[id] = true;
            }
        }
        let mut prev_block: Option<BlockId> = None;
        for (id, block) in doc.blocks.iter().enumerate() {
            if block.owner.is_some_and(|id| unavailable[id])
                || block.fold.is_some_and(|id| {
                    doc.folds[id].kind == FoldKind::Frontmatter
                        && options.config.frontmatter == Frontmatter::Hidden
                })
            {
                continue;
            }
            let list_group = |block: &Block| {
                (options.config.list_spacing != ListSpacing::Source)
                    .then(|| block.list_path.first().map(|&(list, _)| list))
                    .flatten()
            };
            let list = list_group(block);
            if layout.stream.is_some()
                && prev_block.and_then(|id| list_group(&doc.blocks[id])) != list
            {
                apply_list_spacing(doc, &mut layout.lines, options.config.list_spacing);
                layout.flush()?;
            }
            layout.stream_block = layout.stream.is_some() && list.is_none();
            let context = layout.context(doc, id, block, false);
            let is_frontmatter = block
                .fold
                .is_some_and(|fid| doc.folds[fid].kind == FoldKind::Frontmatter);
            let is_card_block = matches!(
                block.kind,
                Kind::Table(_) | Kind::Code { .. } | Kind::Diagram { .. } | Kind::Math { .. }
            );
            let gap = if layout.lines.is_empty()
                && layout
                    .stream
                    .as_ref()
                    .is_none_or(|stream| !stream.has_lines)
            {
                usize::from(matches!(block.kind, Kind::Heading { level: 1, .. }) || is_frontmatter)
            } else if let Some(pid) = prev_block {
                let prev = &doc.blocks[pid];
                let prev_folded = prev.fold.is_some_and(|fid| unavailable[fid]);
                let prev_frontmatter = (matches!(prev.kind, Kind::Properties(_))
                    && prev
                        .owner
                        .is_some_and(|fid| doc.folds[fid].kind == FoldKind::Frontmatter))
                    || (prev
                        .fold
                        .is_some_and(|fid| doc.folds[fid].kind == FoldKind::Frontmatter)
                        && !matches!(block.kind, Kind::Properties(_)));
                let exited_list = !prev.list_path.is_empty()
                    && prev.list_path.first().map(|(l, _)| *l)
                        != block.list_path.first().map(|(l, _)| *l);
                let prev_card_table = matches!(prev.kind, Kind::Table(_))
                    && layout.lines.last().map_or_else(
                        || {
                            layout
                                .stream
                                .as_ref()
                                .is_some_and(|stream| stream.last_cards)
                        },
                        |line| line.table_cards,
                    );
                if prev_folded {
                    if matches!(block.kind, Kind::Heading { level: 1 | 2, .. })
                        && !matches!(prev.kind, Kind::Heading { .. })
                    {
                        2
                    } else {
                        1
                    }
                } else if let Kind::Heading { level: pl, .. } = prev.kind {
                    if let Kind::Heading { level: cl, .. } = block.kind {
                        if cl <= pl {
                            if cl <= 2 { 2 } else { 1 }
                        } else if pl <= 4 {
                            1
                        } else {
                            0
                        }
                    } else if pl <= 4 {
                        1
                    } else {
                        0
                    }
                } else if matches!(prev.kind, Kind::Rule) || prev_frontmatter {
                    1
                } else {
                    let prev_after = if prev_card_table
                        && !matches!(block.kind, Kind::Rule | Kind::Heading { .. })
                    {
                        2
                    } else if matches!(
                        prev.kind,
                        Kind::Table(_)
                            | Kind::Code { .. }
                            | Kind::Diagram { .. }
                            | Kind::Math { .. }
                    ) || exited_list
                    {
                        1
                    } else {
                        0
                    };
                    let curr_before = match block.kind {
                        Kind::Heading { level: 1 | 2, .. } => 2,
                        Kind::Heading { .. } | Kind::Rule => 1,
                        _ if is_card_block => 1,
                        _ if block.separated => 1,
                        _ => 0,
                    };
                    prev_after.max(curr_before)
                }
            } else {
                0
            };
            let mut existing_blanks = layout
                .lines
                .iter()
                .rev()
                .take_while(|l| l.block.is_none())
                .count();
            if existing_blanks == layout.lines.len() {
                existing_blanks += layout
                    .stream
                    .as_ref()
                    .map_or(0, |stream| stream.trailing_blanks);
            }
            let shared_containers = prev_block.map_or(0, |pid| {
                doc.blocks[pid]
                    .container_path
                    .iter()
                    .zip(&block.container_path)
                    .take_while(|(a, b)| a == b)
                    .count()
            });
            let micro_rule_width = if options.config.section_rule
                && shared_containers == 0
                && block.container_path.is_empty()
                && block.prefixes.is_empty()
                && gap >= 2
                && context.limit() >= 12
                && let Kind::Heading { level: 2, .. } = block.kind
                && prev_block.is_some_and(|pid| {
                    let prev = &doc.blocks[pid];
                    let prev_folded = prev.fold.is_some_and(|fid| unavailable[fid]);
                    !prev_folded
                        && !matches!(prev.kind, Kind::Rule)
                        && !matches!(prev.kind, Kind::Heading { level: 1, .. })
                }) {
                Some(context.limit())
            } else {
                None
            };
            let plain_gap = if micro_rule_width.is_some() {
                gap.saturating_sub(1)
            } else {
                gap
            };
            for _ in existing_blanks..plain_gap {
                let mut empty = context.line(false);
                empty.block = None;
                if shared_containers == 0 {
                    empty.width = 0;
                    empty.surface = None;
                    empty.prefix.clear();
                    empty.prefix_surfaces.clear();
                    empty.container_ends.clear();
                    empty.x = 0;
                } else {
                    trim_blank_to_containers(&mut empty, shared_containers);
                }
                layout.lines.push(empty);
            }
            if let Some(rule_w) = micro_rule_width {
                let mut hairline = context.line(false);
                hairline.block = None;
                hairline.width = 0;
                hairline.surface = None;
                hairline.decorate(layout.icons.rails.h2_hairline.repeat(rule_w), Role::Guide);
                layout.lines.push(hairline);
            }
            layout.block(doc, block, &context, folds, syntax)?;
            prev_block = Some(id);
            layout.flush_rows()?;
        }
        apply_list_spacing(doc, &mut layout.lines, options.config.list_spacing);
    }
    if layout.lines.is_empty()
        && layout
            .stream
            .as_ref()
            .is_none_or(|stream| !stream.has_lines)
    {
        layout.lines.push(Line {
            source: 1,
            ..Line::default()
        });
    }
    if layout.stream.is_some() {
        layout.flush()?;
    } else {
        assign_blank_cursors(
            &mut layout.lines,
            document_x(
                options.config,
                options.width,
                options.zoom.is_some() || options.raw.is_some(),
            ),
        );
        mask_spoilers(
            &mut layout.lines,
            options.revealed_spoilers,
            &layout.icons.rails.spoiler_shade,
        );
    }
    Ok(layout.lines)
}

fn mask_spoilers(lines: &mut [Line], revealed: Option<&HashSet<usize>>, shade: &str) {
    for glyph in lines
        .iter_mut()
        .flat_map(|line| line.content.iter_mut().chain(&mut line.prefix))
    {
        if glyph
            .spoiler()
            .is_some_and(|id| revealed.is_none_or(|revealed| !revealed.contains(&id)))
        {
            // Keep cell widths and copy ranges from the original text.
            let width = glyph.width();
            glyph.text = if width == 1 {
                shade.into()
            } else {
                shade.repeat(width).as_str().into()
            };
        }
    }
}

fn trim_blank_to_containers(line: &mut Line, shared_containers: usize) {
    let Some(&(keep_glyphs, container_surface)) = line
        .container_ends
        .get(shared_containers.saturating_sub(1))
        .or_else(|| line.container_ends.last())
    else {
        line.prefix.clear();
        line.prefix_surfaces.clear();
        line.container_ends.clear();
        line.width = 0;
        line.surface = None;
        line.x = 0;
        return;
    };
    let keep = keep_glyphs.min(line.prefix.len());
    line.prefix.truncate(keep);
    line.container_ends.truncate(shared_containers);
    while line
        .prefix
        .last()
        .is_some_and(|g| g.text.trim().is_empty())
    {
        line.prefix.pop();
    }
    line.prefix_surfaces.truncate(line.prefix.len());
    line.surface = container_surface;
    if container_surface.is_none() {
        line.width = 0;
    }
}

fn assign_blank_cursors(lines: &mut [Line], default_x: usize) {
    let text_col = |line: &Line| -> Option<usize> {
        if line.content.is_empty() {
            None
        } else {
            Some(line.x + line.prefix.iter().map(|g| g.width()).sum::<usize>())
        }
    };
    let n = lines.len();
    let mut prev_cols = vec![None; n];
    let mut last = None;
    for i in 0..n {
        prev_cols[i] = last;
        if let Some(col) = text_col(&lines[i]) {
            last = Some(col);
        }
    }
    let mut next_cols = vec![None; n];
    let mut next = None;
    for i in (0..n).rev() {
        next_cols[i] = next;
        if let Some(col) = text_col(&lines[i]) {
            next = Some(col);
        }
    }
    for i in 0..n {
        if !lines[i].content.is_empty() {
            continue;
        }
        let prefix_w: usize = lines[i].prefix.iter().map(|g| g.width()).sum();
        let anchor = match (prev_cols[i], next_cols[i]) {
            (Some(p), Some(nx)) => p.min(nx),
            (Some(p), None) => p,
            (None, Some(nx)) => nx,
            (None, None) => default_x,
        };
        let min_col = if lines[i].block.is_none() {
            default_x
        } else {
            lines[i].x.min(default_x)
        };
        let col = if lines[i].prefix.is_empty() {
            anchor.max(min_col)
        } else if lines[i]
            .prefix
            .last()
            .is_some_and(|g| !g.text.trim().is_empty())
        {
            anchor.max(lines[i].x + prefix_w + 1)
        } else {
            lines[i].x + prefix_w
        };
        lines[i].cursor_x = Some(col);
    }
}

/// List item spacing (configurable via `config.list_spacing`):
/// - `Structural` (default): plain single-block items stay compact uniformly at all depths;
///   compound items containing sub-blocks (nested lists, code blocks, multiple paragraphs)
///   separate from the following sibling with 1 blank line to cleanly close their subtree.
/// - `Source`: strictly follows explicit blank lines in the Markdown source (tight vs loose).
/// - `Wrapped`: inserts 1 blank line around any item that wraps to >= 2 visual rows at any depth.
fn apply_list_spacing(doc: &Document, lines: &mut Vec<Line>, mode: ListSpacing) {
    if mode == ListSpacing::Source {
        return;
    }
    let mut item_rows: HashMap<(usize, usize), usize> = HashMap::new();
    let mut item_blocks: HashMap<(usize, usize), HashSet<BlockId>> = HashMap::new();
    for line in lines.iter() {
        let Some(id) = line.block else {
            continue;
        };
        for &(list_id, item_idx) in &doc.blocks[id].list_path {
            *item_rows.entry((list_id, item_idx)).or_default() += 1;
            item_blocks.entry((list_id, item_idx)).or_default().insert(id);
        }
    }
    let compound: HashSet<(usize, usize)> = item_blocks
        .into_iter()
        .filter_map(|(key, blocks)| (blocks.len() >= 2).then_some(key))
        .collect();
    if mode == ListSpacing::Structural && compound.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(lines.len() + 32);
    let mut prev_block_id: Option<BlockId> = None;
    let mut last_was_blank = true;
    for line in std::mem::take(lines) {
        if let Some(curr_id) = line.block {
            if !last_was_blank
                && let Some(prev_id) = prev_block_id
            {
                let diverging = doc.blocks[prev_id]
                    .list_path
                    .iter()
                    .zip(&doc.blocks[curr_id].list_path)
                    .find(|((pl, pi), (cl, ci))| pl == cl && pi != ci)
                    .map(|(&p, &c)| (p, c));
                let needs_gap = match (mode, diverging) {
                    (ListSpacing::Structural, Some((prev_item, _))) => compound.contains(&prev_item),
                    (ListSpacing::Wrapped, Some((prev_item, curr_item))) => {
                        item_rows.get(&prev_item).copied().unwrap_or(0) >= 2
                            || item_rows.get(&curr_item).copied().unwrap_or(0) >= 2
                    }
                    _ => false,
                };
                if needs_gap {
                    let prev_block = &doc.blocks[prev_id];
                    let curr_block = &doc.blocks[curr_id];
                    let shared = prev_block
                        .container_path
                        .iter()
                        .zip(&curr_block.container_path)
                        .take_while(|(a, b)| a == b)
                        .count();
                    let mut blank = Line {
                        source: line.source,
                        section: line.section,
                        fold: line.fold,
                        ..Line::default()
                    };
                    if shared > 0 {
                        blank.x = line.x;
                        blank.width = line.width;
                        blank.prefix = line.prefix.clone();
                        blank.prefix_surfaces = line.prefix_surfaces.clone();
                        blank.container_ends = line.container_ends.clone();
                        trim_blank_to_containers(&mut blank, shared);
                    }
                    out.push(blank);
                }
            }
            prev_block_id = Some(curr_id);
            last_was_blank = false;
        } else {
            last_was_blank = true;
        }
        out.push(line);
    }
    *lines = out;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockFrame {
    pub x: usize,
    pub width: usize,
    pub space_above: usize,
    pub space_below: usize,
}

fn section_indent_for_level(
    level: u8,
    is_heading: bool,
    config: &Config,
    budget: usize,
) -> usize {
    if config.org_indent || !config.section_indent {
        return 0;
    }
    let indent = config.indent_width.max(1);
    let max_depth = if budget < 36 {
        0
    } else if budget < 52 {
        1
    } else if budget < 68 {
        2
    } else if budget < 84 {
        3
    } else {
        4
    };
    let depth = if is_heading {
        usize::from(level.saturating_sub(2)).min(3)
    } else {
        usize::from(level.saturating_sub(1)).max(1)
    }
    .min(max_depth);
    depth * indent
}

fn section_indent_width(doc: &Document, block: &Block, config: &Config, budget: usize) -> usize {
    let Some(section) = block.section else {
        return 0;
    };
    section_indent_for_level(
        doc.sections[section].level,
        matches!(block.kind, Kind::Heading { .. }),
        config,
        budget,
    )
}

/// Shared horizontal + vertical geometry for inline blocks (code, cards, inline review comments)
/// inside a document section, using the exact same `document_x` and `section_indent` rules.
pub fn section_body_frame(
    doc: &Document,
    section: Option<usize>,
    pane_width: usize,
    config: &Config,
    next_is_blank: bool,
) -> BlockFrame {
    let width = pane_width.max(1);
    let margins = document_margins(width);
    let body = if config.alignment == Alignment::Full {
        width.saturating_sub(margins * 2)
    } else {
        config.measure.min(width.saturating_sub(margins * 2))
    }
    .max(1);
    let base_x = document_x(config, width, false);
    let sec_pad = section.map_or(0, |sec| {
        section_indent_for_level(doc.sections[sec].level, false, config, body)
    });
    let x = base_x + sec_pad;
    let avail = width.saturating_sub(x);
    let block_w = body.saturating_sub(sec_pad).min(avail).max(16.min(avail));
    BlockFrame {
        x,
        width: block_w,
        space_above: 1,
        space_below: usize::from(!next_is_blank),
    }
}

impl Layout<'_> {
    fn context(&self, doc: &Document, id: usize, block: &Block, isolated: bool) -> LineContext {
        let config = self.options.config;
        let width = self.options.width.max(1);
        let margins = document_margins(width);
        let body = if config.alignment == Alignment::Full {
            width.saturating_sub(margins * 2)
        } else {
            config.measure.min(width.saturating_sub(margins * 2))
        }
        .max(1);
        let mut x = document_x(config, width, isolated);
        let mut budget = body;
        let mut first: Vec<Glyph> = Vec::new();
        let mut continuation: Vec<Glyph> = Vec::new();
        let mut first_surfaces: Vec<Option<Surface>> = Vec::new();
        let mut cont_surfaces: Vec<Option<Surface>> = Vec::new();
        let mut container_ends: Vec<(usize, Option<Surface>)> = Vec::new();
        let mut surface = None;
        let mut quoted = false;
        let push_seg = |first_text: &str,
                        cont_text: &str,
                        role: Role,
                        surf: Option<Surface>,
                        first: &mut Vec<Glyph>,
                        continuation: &mut Vec<Glyph>,
                        first_surfaces: &mut Vec<Option<Surface>>,
                        cont_surfaces: &mut Vec<Option<Surface>>| {
            let fg = text::glyphs(&[Span::decoration(first_text, role)], false);
            let cg = text::glyphs(&[Span::decoration(cont_text, role)], false);
            first_surfaces.resize(first_surfaces.len() + fg.len(), surf);
            cont_surfaces.resize(cont_surfaces.len() + cg.len(), surf);
            first.extend(fg);
            continuation.extend(cg);
        };
        let top_level = block.container_path.is_empty() && block.prefixes.is_empty();
        let full_code = config.code_width == CodeWidth::Full
            && block.kind.snippet().is_some()
            && block.prefixes.is_empty();
        if isolated || full_code {
            x = 0;
            budget = width;
        } else {
            if top_level
                && matches!(
                    block.kind,
                    Kind::Table(_) | Kind::Diagram { .. } | Kind::Math { .. }
                )
            {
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
                let guide = if matches!(block.kind, Kind::Heading { .. }) {
                    let n = usize::from(level.saturating_sub(2)).min(max);
                    " ".repeat(n * indent)
                } else {
                    let n = usize::from(level.saturating_sub(1)).min(max);
                    if n > 0 {
                        format!(
                            "{}{}{}",
                            " ".repeat((n - 1) * indent),
                            self.icons.box_chars.vertical,
                            " ".repeat(indent - 1)
                        )
                    } else {
                        String::new()
                    }
                };
                if !guide.is_empty() {
                    push_seg(
                        &guide,
                        &guide,
                        Role::Guide,
                        None,
                        &mut first,
                        &mut continuation,
                        &mut first_surfaces,
                        &mut cont_surfaces,
                    );
                }
            } else if !(top_level
                && matches!(
                    block.kind,
                    Kind::Table(_) | Kind::Diagram { .. } | Kind::Math { .. } | Kind::Rule
                ))
            {
                // Clean guide-free stepped indentation (outdented headings):
                // H1/H2 sit flush at 0; H1/H2 body + H3 align at +2; H3 body + H4 at +4, etc.
                let pad_w = section_indent_width(doc, block, config, budget);
                if pad_w > 0 {
                    let pad = " ".repeat(pad_w);
                    push_seg(
                        &pad,
                        &pad,
                        Role::Guide,
                        None,
                        &mut first,
                        &mut continuation,
                        &mut first_surfaces,
                        &mut cont_surfaces,
                    );
                }
            }
            let mut list_indented = false;
            for item in &block.prefixes {
                let (first_text, next_text, role, is_container) = match item {
                    Prefix::Quote => {
                        quoted = true;
                        let rail = format!("{} ", self.icons.rails.quote);
                        (rail.clone(), rail, Role::Rule, true)
                    }
                    Prefix::Callout(slot) => {
                        quoted = false;
                        surface = Some(Surface::Callout(*slot));
                        let rail = format!("{}   ", self.icons.rails.callout);
                        (rail.clone(), rail, Role::Callout(*slot), true)
                    }
                    Prefix::Description => ("  ".into(), "  ".into(), Role::Guide, false),
                    Prefix::List(marker) => {
                        if !list_indented
                            && config.section_indent
                            && !config.org_indent
                            && budget >= 40
                        {
                            let used: usize = first.iter().map(|g| g.width()).sum();
                            if used + 2 + text::width(marker) + 2 <= budget {
                                push_seg(
                                    "  ",
                                    "  ",
                                    Role::Guide,
                                    surface,
                                    &mut first,
                                    &mut continuation,
                                    &mut first_surfaces,
                                    &mut cont_surfaces,
                                );
                                list_indented = true;
                            }
                        }
                        (
                            marker.clone(),
                            " ".repeat(text::width(marker)),
                            Role::Muted,
                            false,
                        )
                    }
                    Prefix::Bullet { depth, shown } => {
                        let (marker, role) = if *shown {
                            (self.icons.bullet_prefix(*depth), Role::Muted)
                        } else {
                            (
                                " ".repeat(self.icons.bullet_indent_width(*depth)),
                                Role::Guide,
                            )
                        };
                        if !list_indented
                            && config.section_indent
                            && !config.org_indent
                            && budget >= 40
                        {
                            let used: usize = first.iter().map(|g| g.width()).sum();
                            if used + 2 + text::width(&marker) + 2 <= budget {
                                push_seg(
                                    "  ",
                                    "  ",
                                    Role::Guide,
                                    surface,
                                    &mut first,
                                    &mut continuation,
                                    &mut first_surfaces,
                                    &mut cont_surfaces,
                                );
                                list_indented = true;
                            }
                        }
                        let blank = " ".repeat(text::width(&marker));
                        (marker, blank, role, false)
                    }
                    Prefix::Task { state, shown } => {
                        let (marker, role) = if *shown {
                            (self.icons.task_prefix(*state), state.role())
                        } else {
                            (
                                " ".repeat(self.icons.task_indent_width(*state)),
                                Role::Guide,
                            )
                        };
                        if !list_indented
                            && config.section_indent
                            && !config.org_indent
                            && budget >= 40
                        {
                            let used: usize = first.iter().map(|g| g.width()).sum();
                            if used + 2 + text::width(&marker) + 2 <= budget {
                                push_seg(
                                    "  ",
                                    "  ",
                                    Role::Guide,
                                    surface,
                                    &mut first,
                                    &mut continuation,
                                    &mut first_surfaces,
                                    &mut cont_surfaces,
                                );
                                list_indented = true;
                            }
                        }
                        let blank = " ".repeat(text::width(&marker));
                        (marker, blank, role, false)
                    }
                };
                let used: usize = first.iter().map(|g| g.width()).sum();
                if used + text::width(&first_text) + 2 > budget {
                    break;
                }
                push_seg(
                    &first_text,
                    &next_text,
                    role,
                    surface,
                    &mut first,
                    &mut continuation,
                    &mut first_surfaces,
                    &mut cont_surfaces,
                );
                if is_container {
                    container_ends.push((continuation.len(), surface));
                }
            }
        }
        LineContext {
            x,
            width: budget,
            source: block.source,
            block: id,
            section: block.section,
            fold: block.fold.or(block.owner),
            first,
            continuation,
            first_surfaces,
            cont_surfaces,
            container_ends,
            surface,
            quoted,
        }
    }

    fn block(
        &mut self,
        doc: &Document,
        block: &Block,
        ctx: &LineContext,
        folds: &FoldState,
        syntax: &mut HighlightCache,
    ) -> io::Result<()> {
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
                let lines = fold.lines.end().saturating_sub(*fold.lines.start()).max(1);
                let sections = fold.sections;
                let line_word = if lines == 1 { "line" } else { "lines" };
                let section_word = if sections == 1 { "section" } else { "sections" };
                if matches!(fold.kind, FoldKind::Heading(_)) && sections > 0 {
                    format!(
                        "+{lines} {line_word} {} {sections} {section_word}",
                        self.icons.typo.mid_dot
                    )
                } else {
                    format!("+{lines} {line_word}")
                }
            })
        });
        match &block.kind {
            Kind::Prose(spans) => {
                if let Some(badge) = badge.as_deref() {
                    let mut folded_ctx = ctx.clone();
                    let mut mark =
                        Span::decoration(format!("{} ", self.icons.fold.collapsed), Role::Link);
                    mark.style.bold = true;
                    folded_ctx.first.extend(text::glyphs(&[mark], false));
                    let mut folded_spans = spans.to_vec();
                    if ctx.quoted {
                        for span in &mut folded_spans {
                            if span.style.role == Role::Text {
                                span.style.italic = true;
                            }
                        }
                    }
                    let start = self.lines.len();
                    self.prose(&folded_ctx, &folded_spans, Some(Surface::Folded), None);
                    if self.lines.len() > start {
                        self.lines.truncate(start + 1);
                        let line = &mut self.lines[start];
                        let pill_sep = Span::decoration(self.icons.fold_separator(), Role::Rule);
                        let mut pill = Span::decoration(badge, Role::Link);
                        pill.style.bold = true;
                        let pill_glyphs = text::glyphs(&[pill_sep, pill], false);
                        let pill_w: usize = pill_glyphs.iter().map(|g| g.width()).sum();
                        let prefix_w: usize = line.prefix.iter().map(|g| g.width()).sum();
                        let max_body = line.width.saturating_sub(prefix_w + pill_w);
                        let mut used = 0;
                        let mut keep = 0;
                        for g in &line.content {
                            if used + g.width() > max_body {
                                break;
                            }
                            used += g.width();
                            keep += 1;
                        }
                        line.content.truncate(keep);
                        line.content.extend(pill_glyphs);
                    }
                } else {
                    let mut quoted_spans;
                    let spans = if ctx.quoted {
                        quoted_spans = spans.to_vec();
                        for span in &mut quoted_spans {
                            if span.style.role == Role::Text {
                                span.style.italic = true;
                            }
                        }
                        &quoted_spans
                    } else {
                        spans
                    };
                    for line in self.prose_lines(ctx, spans, None, None) {
                        self.lines.push(line);
                        if self.lines.len() >= 128 {
                            self.flush_rows()?;
                        }
                    }
                }
            }
            Kind::Heading { level, title } => self.heading(ctx, title, *level, badge.as_deref()),
            Kind::Rule => self.rule(ctx),
            Kind::Summary { title, callout } => {
                let mut spans = Vec::new();
                let mut surface = badge.is_some().then_some(Surface::Folded);
                let role = if let Some(callout) = callout {
                    let role = Role::Callout(callout.color);
                    let icon = if badge.is_some() {
                        self.icons.fold.collapsed.as_ref()
                    } else {
                        callout.icon(&self.icons)
                    };
                    spans.push(Span::decoration(
                        format!("{} {icon} ", self.icons.rails.callout),
                        role,
                    ));
                    if badge.is_none() {
                        surface = Some(Surface::Callout(callout.color));
                    }
                    role
                } else {
                    let is_frontmatter = block
                        .fold
                        .is_some_and(|id| doc.folds[id].kind == FoldKind::Frontmatter);
                    let mark = format!(
                        "{} ",
                        if badge.is_some() {
                            self.icons.fold.collapsed.as_ref()
                        } else {
                            self.icons.fold.expanded.as_ref()
                        }
                    );
                    let mut dec = Span::decoration(
                        mark,
                        if badge.is_some() {
                            Role::Link
                        } else {
                            Role::Muted
                        },
                    );
                    dec.style.bold = badge.is_some();
                    spans.push(dec);
                    if is_frontmatter {
                        let icon = self.icons.header(HeaderKind::Frontmatter);
                        if !icon.is_empty() {
                            spans.push(Span::decoration(format!("{icon} "), Role::Muted));
                        }
                        Role::Muted
                    } else {
                        Role::Text
                    }
                };
                spans.extend(title.iter().cloned().map(|mut span| {
                    if span.style.role == Role::Text {
                        span.style.role = role;
                    }
                    span.style.bold = true;
                    span
                }));
                if let Some(badge) = badge {
                    spans.push(Span::decoration(self.icons.fold_separator(), Role::Rule));
                    let mut pill = Span::decoration(badge, Role::Link);
                    pill.style.bold = true;
                    spans.push(pill);
                }
                self.prose(ctx, &spans, surface, None);
            }
            Kind::Properties(values) => self.properties(ctx, values),
            Kind::Table(table) => table::render(
                self,
                doc,
                block,
                ctx,
                table,
                self.options.config.table_style,
                self.options.zoom.is_some(),
            )?,
            Kind::Code {
                language,
                file,
                text,
                first_line,
                hl_lines,
            } => {
                let label = if language.is_empty() {
                    code::infer_language(text).unwrap_or("text")
                } else {
                    language
                };
                let header_kind = if code::is_diff_language(label) {
                    HeaderKind::Diff
                } else {
                    HeaderKind::Code
                };
                if let Some(badge) = badge.as_deref()
                    && self.options.raw.is_none()
                {
                    self.folded_code_header(ctx, header_kind, label, file, badge);
                    return Ok(());
                }
                self.code_block(
                    block,
                    ctx,
                    header_kind,
                    label,
                    language,
                    file,
                    text,
                    *first_line,
                    hl_lines,
                    false,
                    syntax,
                );
            }
            Kind::SourceFile {
                language,
                file,
                text,
                hl_lines,
            } => {
                let text = text.strip_suffix('\n').unwrap_or(text);
                let text = text.strip_suffix('\r').unwrap_or(text);
                let text = if text.contains("\r\n") {
                    Cow::Owned(text.replace("\r\n", "\n"))
                } else {
                    Cow::Borrowed(text)
                };
                let header_kind = if code::is_diff_language(language) {
                    HeaderKind::Diff
                } else {
                    HeaderKind::Code
                };
                self.code_block(
                    block,
                    ctx,
                    header_kind,
                    language,
                    language,
                    file,
                    &text,
                    1,
                    hl_lines,
                    true,
                    syntax,
                );
            }
            Kind::Diagram { text, first_line } => {
                if let Some(badge) = badge.as_deref()
                    && self.options.raw.is_none()
                    && self.options.zoom.is_none()
                {
                    let folded_ctx = self.measure_context(doc, block, ctx);
                    self.folded_code_header(&folded_ctx, HeaderKind::Mermaid, "Mermaid", "", badge);
                    return Ok(());
                }
                let source = self.options.source_blocks.contains(&ctx.block);
                let side_pad = usize::from(ctx.limit() > 4) * 2;
                let render_limit = if self.options.zoom.is_some() {
                    260
                } else {
                    ctx.limit().saturating_sub(side_pad).max(1)
                };
                let outcome = if source || self.options.raw.is_some() {
                    Err(None)
                } else {
                    diagram::render_detailed_with(text, render_limit, &self.icons.diagram)
                        .map_err(Some)
                };
                self.figure(
                    doc,
                    block,
                    ctx,
                    outcome,
                    HeaderKind::Mermaid,
                    "Mermaid",
                    text,
                    *first_line,
                    source,
                    None,
                );
            }
            Kind::Math { text, first_line } => {
                if let Some(badge) = badge.as_deref()
                    && self.options.raw.is_none()
                    && self.options.zoom.is_none()
                {
                    let folded_ctx = self.measure_context(doc, block, ctx);
                    self.folded_code_header(&folded_ctx, HeaderKind::Latex, "LaTeX", "", badge);
                    return Ok(());
                }
                let source = self.options.source_blocks.contains(&ctx.block);
                let side_pad = usize::from(ctx.limit() > 4) * 2;
                let limit = ctx.limit().saturating_sub(side_pad).max(1);
                let mut tag = None;
                let outcome = if source || self.options.raw.is_some() {
                    Err(None)
                } else {
                    math::display_rich(text)
                        .and_then(|display| {
                            let width = display
                                .lines
                                .iter()
                                .map(|row| text::width(row))
                                .max()
                                .unwrap_or(0);
                            if width > limit {
                                return Err(format!("too wide: need {width} cols, pane {limit}"));
                            }
                            tag = display.tag;
                            Ok(display
                                .lines
                                .into_iter()
                                .map(|row| vec![Span::styled(row, Role::Code)])
                                .collect())
                        })
                        .map_err(Some)
                };
                self.figure(
                    doc,
                    block,
                    ctx,
                    outcome,
                    HeaderKind::Latex,
                    "LaTeX",
                    text,
                    *first_line,
                    source,
                    tag.as_deref(),
                );
            }
        }
        Ok(())
    }

    fn prose(
        &mut self,
        ctx: &LineContext,
        spans: &[Span],
        surface: Option<Surface>,
        width: Option<usize>,
    ) {
        let lines = self.prose_lines(ctx, spans, surface, width);
        self.lines.extend(lines);
    }

    pub(crate) fn glyphs(&self, spans: &[Span], pangu: bool) -> Vec<Glyph> {
        glyphs_with_icons(&self.icons, spans, pangu)
    }

    fn prose_lines<'b>(
        &mut self,
        ctx: &'b LineContext,
        spans: &[Span],
        surface: Option<Surface>,
        width: Option<usize>,
    ) -> impl Iterator<Item = Line> + use<'b> {
        let glyphs = self.glyphs(spans, self.options.config.pangu);
        let rendered = text::wrap(&glyphs, width.unwrap_or_else(|| ctx.limit()));
        self.logical += 1;
        let logical = self.logical;
        let original: Option<Arc<str>> = self
            .stream
            .is_none()
            .then(|| Arc::from(text::safe(&text::plain(spans))));
        let copies = original.as_ref().map(|original| {
            let mut copies = vec![0..0; rendered.len()];
            let mut previous = None;
            let mut before = 0;
            let mut last_end = 0;
            // Each row owns the bytes between its start and the next row's first copyable
            // glyph, including spaces omitted at wrap boundaries.
            for (i, part) in rendered.iter().enumerate() {
                for glyph in &glyphs[before..part.start] {
                    previous = glyph.copy_range();
                    if let Some(copy) = &previous {
                        last_end = copy.end;
                    }
                }
                copies[i].start = previous
                    .as_ref()
                    .map(|copy| copy.end)
                    .or_else(|| glyphs.get(part.start)?.copy_range().map(|copy| copy.start))
                    .unwrap_or(last_end);
                before = part.start;
            }
            let mut next_start = original.len();
            let mut after = glyphs.len();
            for (i, part) in rendered.iter().enumerate().rev() {
                copies[i].end = next_start;
                for glyph in glyphs[part.start..after].iter().rev() {
                    if let Some(copy) = glyph.copy_range() {
                        next_start = copy.start;
                    }
                }
                after = part.start;
            }
            copies
        });
        let mut glyphs = glyphs.into_iter();
        let mut consumed = 0;
        rendered.into_iter().enumerate().map(move |(i, part)| {
            let mut line = ctx.line(i == 0);
            line.surface = surface.or(ctx.surface);
            if part.start > consumed {
                glyphs.nth(part.start - consumed - 1);
            }
            line.content = glyphs.by_ref().take(part.len()).collect();
            consumed = part.end;
            line.source = line
                .content
                .iter()
                .find(|g| g.source() > 0 && !g.text.trim().is_empty())
                .map_or(ctx.source, Glyph::source);
            if let (Some(original), Some(copies)) = (&original, &copies)
                && !copies[i].is_empty()
            {
                line.copy = CopyLine::Text {
                    logical,
                    text: Arc::clone(original),
                    bytes: copies[i].clone(),
                };
            }
            line
        })
    }

    fn flush_rows(&mut self) -> io::Result<()> {
        if self.stream_block {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some(stream) = &mut self.stream else {
            return Ok(());
        };
        mask_spoilers(
            &mut self.lines,
            self.options.revealed_spoilers,
            &self.icons.rails.spoiler_shade,
        );
        for line in self.lines.drain(..) {
            (stream.write)(&line)?;
            stream.has_lines = true;
            stream.last_cards = line.table_cards;
            if line.block.is_none() {
                stream.trailing_blanks += 1;
            } else {
                stream.trailing_blanks = 0;
            }
        }
        Ok(())
    }

    fn properties(&mut self, ctx: &LineContext, values: &[(String, String, usize)]) {
        let mut row = ctx.clone();
        row.width = row.width.min(74);
        if row.limit() > 4 {
            let rail = text::glyphs(
                &[Span::decoration(
                    format!("{} ", self.icons.rails.frontmatter),
                    Role::Guide,
                )],
                false,
            );
            row.first_surfaces
                .resize(row.first_surfaces.len() + rail.len(), row.surface);
            row.cont_surfaces
                .resize(row.cont_surfaces.len() + rail.len(), row.surface);
            row.first.extend(rail.iter().cloned());
            row.continuation.extend(rail);
        }
        let key_width = values
            .iter()
            .map(|(key, _, _)| text::width(key))
            .max()
            .unwrap_or(0)
            .min(row.limit() / 3);
        for (key, value, source) in values {
            let stacked = text::width(key) > key_width || row.limit() < 20;
            let at = self.lines.len();
            let label = Span::styled(format!("{key}:"), Role::Muted);
            if stacked {
                self.prose(&row, &[label], None, None);
            }
            let mut field = row.clone();
            let indent = if stacked { 2 } else { key_width + 3 };
            field.continuation.extend(text::glyphs(
                &[Span::decoration(" ".repeat(indent), Role::Guide)],
                false,
            ));
            if stacked {
                field
                    .first
                    .extend(text::glyphs(&[Span::decoration("  ", Role::Guide)], false));
            }
            for (index, line) in value.split('\n').enumerate() {
                let mut context = field.clone();
                if !stacked {
                    if index == 0 {
                        context.first.extend(text::glyphs(
                            &[
                                Span::styled(format!("{key}: "), Role::Muted),
                                Span::decoration(
                                    " ".repeat(indent.saturating_sub(text::width(key) + 2)),
                                    Role::Guide,
                                ),
                            ],
                            false,
                        ));
                    } else {
                        context.first.clone_from(&context.continuation);
                    }
                }
                self.prose(&context, &[Span::new(line)], None, None);
            }
            for line in &mut self.lines[at..] {
                line.source = *source;
            }
        }
    }

    fn rule(&mut self, ctx: &LineContext) {
        let mut line = ctx.line(true);
        let limit = ctx.limit();
        let horiz = self.icons.box_chars.horizontal.as_ref();
        let dashed = self.icons.box_chars.dashed_horizontal.as_ref();
        if limit < 9 {
            line.decorate(horiz.repeat(limit.max(1)), Role::Rule);
            self.lines.push(line);
            return;
        }
        let target = ((limit * 3) / 5).clamp(15, 56).min(limit);
        let ornament = self.icons.rule_ornament(self.options.config.rule_style);
        let ornament_w = text::width(&ornament);
        let side = target.saturating_sub(ornament_w) / 2;
        let total = side * 2 + ornament_w;
        let pad = limit.saturating_sub(total) / 2;
        if pad > 0 {
            line.decorate(" ".repeat(pad), Role::Guide);
        }
        match self.options.config.rule_style {
            RuleStyle::Tapered => {
                let fade = (side / 4).clamp(1, 4);
                let solid = side.saturating_sub(fade);
                line.decorate(dashed.repeat(fade), Role::Guide);
                if solid > 0 {
                    line.decorate(horiz.repeat(solid), Role::Rule);
                }
                line.decorate(&ornament, Role::Muted);
                if solid > 0 {
                    line.decorate(horiz.repeat(solid), Role::Rule);
                }
                line.decorate(dashed.repeat(fade), Role::Guide);
            }
            RuleStyle::Diamond | RuleStyle::Dot => {
                line.decorate(horiz.repeat(side), Role::Rule);
                line.decorate(&ornament, Role::Muted);
                line.decorate(horiz.repeat(side), Role::Rule);
            }
        }
        self.lines.push(line);
    }

    fn heading(&mut self, ctx: &LineContext, title: &[Span], level: u8, badge: Option<&str>) {
        let scaled = self.options.osc66
            && level <= self.options.config.osc66_levels
            && ctx.limit() >= 8
            && !title
                .iter()
                .any(|span| span.spoiler.is_some() || span.style.highlight)
            && (title.iter().map(|span| span.text.len()).sum::<usize>()
                <= terminal::MAX_OSC66_TEXT_BYTES
                || terminal::osc66_clusters_fit(&text::plain(title)));
        let role = if level >= 6 {
            Role::Muted
        } else {
            Role::Heading(level)
        };
        let mut title = title.to_vec();
        for span in &mut title {
            if span.style.role == Role::Text {
                span.style.role = role;
            }
            span.style.bold = true;
            if level >= 6 {
                span.style.italic = true;
            }
        }
        if scaled {
            let start = self.lines.len();
            self.prose(ctx, &title, None, Some(ctx.limit() / 2));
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
                line.surface = Some(Surface::Folded);
                line.decorate(format!("{}  ", self.icons.fold.collapsed), Role::Link);
                line.decorate(badge.trim_start(), Role::Link);
                self.lines.push(line);
            }
        } else {
            let mut context = ctx.clone();
            let mark = if badge.is_some() {
                format!("{} ", self.icons.fold.collapsed)
            } else {
                format!("{} ", self.icons.heading(level))
            };
            let mark_role = if badge.is_some() { Role::Link } else { role };
            if ctx.limit() > text::width(&mark) + 1 {
                let mark_w = text::width(&mark);
                let mut mark_span = Span::decoration(mark, mark_role);
                mark_span.style.bold = badge.is_some();
                context.first.extend(text::glyphs(&[mark_span], false));
                context.continuation.extend(text::glyphs(
                    &[Span::decoration(" ".repeat(mark_w), Role::Guide)],
                    false,
                ));
            }
            if let Some(badge) = badge {
                title.push(Span::decoration(self.icons.fold_separator(), Role::Rule));
                let mut pill = Span::decoration(badge, Role::Link);
                pill.style.bold = true;
                title.push(pill);
            }
            self.prose(
                &context,
                &title,
                badge.is_some().then_some(Surface::Folded),
                None,
            );
            if level == 1 && badge.is_none() && ctx.limit() >= 8 {
                let mut rule = ctx.line(false);
                rule.decorate(
                    self.icons.box_chars.horizontal.repeat(ctx.limit()),
                    Role::Guide,
                );
                self.lines.push(rule);
            }
        }
    }

    fn folded_code_header(
        &mut self,
        ctx: &LineContext,
        kind: HeaderKind,
        lang: &str,
        file: &str,
        badge: &str,
    ) {
        let mut line = ctx.line(true);
        line.surface = Some(Surface::Folded);
        let inner_pad = usize::from(ctx.limit() > 4);
        if inner_pad > 0 {
            line.prefix
                .extend(text::glyphs(&[Span::decoration(" ", Role::Guide)], false));
        }
        let mut mark = Span::decoration(format!("{} ", self.icons.fold.collapsed), Role::Link);
        mark.style.bold = true;
        let label = self.icons.format_header(kind, lang);
        let mut lang_span = Span::decoration(label, Role::Link);
        lang_span.style.bold = true;
        line.content
            .extend(text::glyphs(&[mark, lang_span], false));
        let limit = ctx.limit().saturating_sub(inner_pad * 2).max(1);
        let pill_sep = self.icons.fold_separator();
        let tail_w = text::width(&pill_sep) + text::width(badge);
        let remaining = limit.saturating_sub(line.content_width());
        if !file.is_empty() && remaining > tail_w + 4 {
            let detail = format!("  {file}");
            let shown = text::clip(&detail, remaining.saturating_sub(tail_w + 2));
            line.decorate(shown, Role::Muted);
        }
        if limit >= line.content_width() + tail_w {
            line.decorate(&pill_sep, Role::Rule);
            let mut pill = Span::decoration(badge, Role::Link);
            pill.style.bold = true;
            line.content.extend(text::glyphs(&[pill], false));
        }
        self.lines.push(line);
    }

    fn code_header(
        &mut self,
        ctx: &LineContext,
        kind: HeaderKind,
        lang: &str,
        file: &str,
        code: &str,
    ) {
        self.code_header_inner(ctx, kind, lang, file, code, false);
    }

    fn code_header_inner(
        &mut self,
        ctx: &LineContext,
        kind: HeaderKind,
        lang: &str,
        file: &str,
        code: &str,
        prioritize_detail: bool,
    ) {
        let count = code.split('\n').count();
        let count = format!("{count} {}", if count == 1 { "line" } else { "lines" });
        let count_w = text::width(&count);
        let mut line = ctx.line(true);
        line.surface = Some(Surface::CodeHeader);
        let inner_pad = usize::from(ctx.limit() > 4);
        if inner_pad > 0 {
            line.prefix
                .extend(text::glyphs(&[Span::decoration(" ", Role::Guide)], false));
        }
        let limit = ctx.limit().saturating_sub(inner_pad * 2).max(1);
        let formatted_label = self.icons.format_header(kind, lang);
        if prioritize_detail && !file.is_empty() {
            let detail = format!("  {file}");
            let detail_w = text::width(&detail);
            let label = if text::width(&formatted_label) + detail_w + count_w + 2 <= limit
                || text::width(&formatted_label) + detail_w <= limit
            {
                formatted_label
            } else {
                lang.to_owned()
            };
            let label_w = text::width(&label);
            line.decorate(label, Role::Link);
            let remaining = limit.saturating_sub(label_w);
            if remaining >= detail_w + count_w + 2 {
                line.decorate(detail, Role::Muted);
                let padding = limit.saturating_sub(line.content_width() + count_w);
                line.decorate(format!("{}{count}", " ".repeat(padding)), Role::Muted);
            } else if remaining > 2 {
                line.decorate(text::clip(&detail, remaining), Role::Muted);
            }
            self.lines.push(line);
            return;
        }
        let label = formatted_label;
        let label_w = text::width(&label);
        line.decorate(label, Role::Link);
        let remaining = limit.saturating_sub(label_w);
        if remaining > count_w + 2 {
            let detail_room = remaining - count_w - 2;
            if !file.is_empty() && detail_room > 3 {
                let detail = format!("  {file}");
                let shown = text::clip(&detail, detail_room);
                line.decorate(shown, Role::Muted);
            }
            let padding = limit.saturating_sub(line.content_width() + count_w);
            line.decorate(format!("{}{count}", " ".repeat(padding)), Role::Muted);
        } else if !file.is_empty() && remaining > 2 {
            let detail = format!("  {file}");
            line.decorate(text::clip(&detail, remaining), Role::Muted);
        }
        self.lines.push(line);
    }

    fn measure_context(&self, doc: &Document, block: &Block, ctx: &LineContext) -> LineContext {
        let config = self.options.config;
        let top_level = block.container_path.is_empty() && block.prefixes.is_empty();
        let isolated = self.options.zoom.is_some() || self.options.raw.is_some();
        if !top_level || isolated || config.code_width == CodeWidth::Full {
            return ctx.clone();
        }
        let pane = self.options.width.max(1);
        let margins = document_margins(pane);
        let body = if config.alignment == Alignment::Full {
            pane.saturating_sub(margins * 2)
        } else {
            config.measure.min(pane.saturating_sub(margins * 2))
        }
        .max(1);
        let mut out = ctx.clone();
        out.x = document_x(config, pane, false);
        out.width = body;
        let sec_pad = section_indent_width(doc, block, config, body);
        if sec_pad > 0 && out.first.is_empty() {
            let pad = text::glyphs(&[Span::decoration(" ".repeat(sec_pad), Role::Guide)], false);
            out.first_surfaces.resize(pad.len(), None);
            out.cont_surfaces.resize(pad.len(), None);
            out.first = pad.clone();
            out.continuation = pad;
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn figure_frame(
        &self,
        doc: &Document,
        block: &Block,
        ctx: &LineContext,
        rows: &[Vec<Span>],
        kind: HeaderKind,
        lang: &str,
        code: &str,
    ) -> (LineContext, usize, usize) {
        let config = self.options.config;
        let isolated = self.options.zoom.is_some() || self.options.raw.is_some();
        if isolated || config.code_width == CodeWidth::Full {
            return (ctx.clone(), 0, usize::from(ctx.limit() > 4));
        }
        let mut min_leading = usize::MAX;
        let mut max_end = 0_usize;
        for spans in rows {
            let plain: String = spans.iter().map(|s| s.text.as_str()).collect();
            if plain.trim().is_empty() {
                continue;
            }
            let lead = plain.bytes().take_while(|&b| b == b' ').count();
            min_leading = min_leading.min(lead);
            max_end = max_end.max(text::width(&plain));
        }
        if min_leading == usize::MAX {
            min_leading = 0;
        }
        let actual_w = max_end.saturating_sub(min_leading);
        let line_count = code.split('\n').count();
        let count_str = format!("{line_count} {}", if line_count == 1 { "line" } else { "lines" });
        let pad = if ctx.limit() >= 24 {
            2
        } else if ctx.limit() > 4 {
            1
        } else {
            0
        };
        let header_label = self.icons.format_header(kind, lang);
        let header_min = text::width(&header_label) + 2 + text::width(&count_str) + pad * 2;
        let natural_w = actual_w + pad * 2;
        let top_level = block.container_path.is_empty() && block.prefixes.is_empty();
        let prefix_w: usize = ctx.first.iter().map(|g| g.width()).sum();
        let mut out = ctx.clone();

        if !top_level || prefix_w > 0 {
            let avail = ctx.limit();
            if ctx.surface.is_none() {
                let min_w = (avail * 58).div_ceil(100).clamp(32, 56).min(avail);
                let frame_inner = natural_w.max(min_w).max(header_min).min(avail);
                out.width = (prefix_w + frame_inner).min(ctx.width).max(prefix_w + 1);
            }
            let target_left = out.limit().saturating_sub(actual_w) / 2;
            return (out, min_leading, target_left);
        }

        let pane = self.options.width.max(1);
        let margins = document_margins(pane);
        let max_avail = ctx.width;
        let body = if config.alignment == Alignment::Full {
            pane.saturating_sub(margins * 2)
        } else {
            config.measure.min(pane.saturating_sub(margins * 2))
        }
        .max(1);
        let wide_text = body > 104;
        if !wide_text {
            // Normal/split text area: centered B-mode with a body-proportional minimum width,
            // while wide figures can still break out up to full pane centered.
            let min_w = (body * 58).div_ceil(100).clamp(32, 56).min(body);
            let frame_w = natural_w.max(min_w).max(header_min).min(max_avail);
            out.width = frame_w;
            out.x = pane.saturating_sub(frame_w) / 2;
        } else {
            // Ultra-wide text area: small/medium figures align with prose + section indent,
            // while large figures center across the pane.
            let min_w = 40.min(max_avail);
            let frame_w = natural_w.max(min_w).max(header_min).min(max_avail);
            if frame_w * 3 > body * 2 {
                out.width = frame_w;
                out.x = pane.saturating_sub(frame_w) / 2;
            } else {
                let sec_pad = section_indent_width(doc, block, config, body);
                out.x = document_x(config, pane, false) + sec_pad;
                out.width = frame_w.min(pane.saturating_sub(out.x + margins)).max(1);
            }
        }
        let target_left = out.limit().saturating_sub(actual_w) / 2;
        (out, min_leading, target_left)
    }

    #[allow(clippy::too_many_arguments)]
    fn figure(
        &mut self,
        doc: &Document,
        block: &Block,
        ctx: &LineContext,
        outcome: Result<Vec<Vec<Span>>, Option<String>>,
        kind: HeaderKind,
        lang: &str,
        code: &str,
        first: usize,
        source: bool,
        tag: Option<&str>,
    ) {
        let dot = self.icons.typo.mid_dot.as_ref();
        let note = match &outcome {
            Ok(_) => String::new(),
            Err(_) if source => "source view".into(),
            Err(Some(reason)) => {
                let single = reason.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("{single} {dot} s retry")
            }
            Err(None) => format!("source fallback {dot} s retry"),
        };
        if let Ok(rows) = outcome {
            let (frame_ctx, strip_leading, target_left) =
                self.figure_frame(doc, block, ctx, &rows, kind, lang, code);
            self.code_header(&frame_ctx, kind, lang, &note, code);
            let tag = tag.map(|tag| format!("({})", text::safe(tag).replace(['\n', '\t'], " ")));
            let frame_width = frame_ctx.limit();
            let middle = rows.len() / 2;
            let inline_tag = tag.as_deref().and_then(|tag| {
                let column = frame_width.checked_sub(text::width(tag) + 1)?;
                let equation_width = rows
                    .iter()
                    .map(|row| text::width(&text::plain(row)))
                    .max()
                    .unwrap_or(0)
                    .saturating_sub(strip_leading);
                let room = column.checked_sub(equation_width + 2)?;
                Some((tag, column, room))
            });
            let target_left = inline_tag.map_or(target_left, |(_, _, room)| target_left.min(room));
            for (index, spans) in rows.into_iter().enumerate() {
                let mut line = frame_ctx.line(false);
                line.source = first;
                line.surface = Some(Surface::Code);
                let mut glyphs = text::glyphs(&spans, false);
                if strip_leading > 0 {
                    let strip = glyphs
                        .iter()
                        .take(strip_leading)
                        .take_while(|g| g.text == " ")
                        .count();
                    glyphs.drain(..strip);
                }
                let added_left = target_left > 0 && (!glyphs.is_empty() || !self.options.headless);
                if added_left {
                    line.prefix.extend(text::glyphs(
                        &[Span::decoration(" ".repeat(target_left), Role::Guide)],
                        false,
                    ));
                }
                line.content = glyphs;
                if let Some((tag, column, _)) = inline_tag.filter(|_| index == middle) {
                    let left = if added_left { target_left } else { 0 };
                    let padding = column.saturating_sub(left + line.content_width());
                    line.decorate(" ".repeat(padding), Role::Code);
                    line.decorate(tag, Role::Muted);
                }
                line.copy = CopyLine::Snippet(frame_ctx.block);
                self.lines.push(line);
            }
            if let Some(tag) = tag.as_deref().filter(|_| inline_tag.is_none()) {
                let mut line = frame_ctx.line(false);
                line.source = first;
                line.surface = Some(Surface::Code);
                let tag = text::clip(tag, frame_width);
                let padding = frame_width.saturating_sub(text::width(tag) + 1);
                line.decorate(" ".repeat(padding), Role::Code);
                line.decorate(tag, Role::Muted);
                line.copy = CopyLine::Snippet(frame_ctx.block);
                self.lines.push(line);
            }
        } else {
            let fallback_ctx = self.measure_context(doc, block, ctx);
            self.code_header_inner(&fallback_ctx, kind, lang, &note, code, true);
            self.code_lines(&fallback_ctx, code, first, None, CodeRows::default());
        }
    }

    fn code_frame(
        &self,
        block: &Block,
        ctx: &LineContext,
        text: &str,
        stylings: Option<&[Vec<Span>]>,
        ansi: bool,
        source_file: bool,
    ) -> LineContext {
        let config = self.options.config;
        let isolated = self.options.zoom.is_some() || self.options.raw.is_some();
        let top_level = block.container_path.is_empty() && block.prefixes.is_empty();
        if isolated || !top_level || config.code_width == CodeWidth::Full || config.org_indent {
            return ctx.clone();
        }
        let pane = self.options.width.max(1);
        let margins = document_margins(pane);
        let max_avail = pane
            .saturating_sub(margins * 2)
            .min(config.max_table_width)
            .max(1);
        let prose_limit = ctx.limit();
        if max_avail <= prose_limit {
            return ctx.clone();
        }
        let numbers = source_file || config.line_numbers;
        let digits = text.split('\n').count().to_string().len();
        let margin = if numbers { digits + 2 } else { 0 };
        let max_line_w = text
            .split('\n')
            .enumerate()
            .map(|(index, source)| {
                if ansi
                    && let Some(spans) = stylings.and_then(|lines| lines.get(index))
                {
                    expanded_line_width(&text::plain(spans), config.tab_width)
                } else {
                    expanded_line_width(source, config.tab_width)
                }
            })
            .max()
            .unwrap_or(0);
        // 1 cell left inner pad (matching code_lines) + 1 cell right breathing room.
        let natural_w = max_line_w + margin + 2;
        if natural_w <= prose_limit {
            return ctx.clone();
        }
        let body = if config.alignment == Alignment::Full {
            pane.saturating_sub(margins * 2)
        } else {
            config.measure.min(pane.saturating_sub(margins * 2))
        }
        .max(1);
        let frame_w = natural_w.max(body).min(max_avail);
        let mut out = ctx.clone();
        out.first.clear();
        out.continuation.clear();
        out.first_surfaces.clear();
        out.cont_surfaces.clear();
        out.container_ends.clear();
        match config.alignment {
            Alignment::Center => {
                out.width = frame_w;
                out.x = pane.saturating_sub(frame_w) / 2;
            }
            Alignment::Left | Alignment::Full => {
                let sec_pad: usize = ctx.first.iter().map(|g| g.width()).sum();
                let sec_x = ctx.x + sec_pad;
                let max_right = pane.saturating_sub(margins);
                out.x = if sec_x + frame_w <= max_right {
                    sec_x
                } else {
                    margins
                };
                out.width = frame_w.min(max_right.saturating_sub(out.x)).max(1);
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn code_block(
        &mut self,
        block: &Block,
        ctx: &LineContext,
        kind: HeaderKind,
        label: &str,
        language: &str,
        file: &str,
        text: &str,
        first_line: usize,
        highlights: &[RangeInclusive<usize>],
        source_file: bool,
        syntax: &mut HighlightCache,
    ) {
        let raw = self.options.raw.is_some();
        let ansi = code::is_ansi_language(label);
        let styled = (!raw).then(|| {
            syntax.get_with_theme(
                language,
                file,
                text,
                self.options.syntax,
                self.options.config.highlight_line_limit,
            )
        });
        let frame_ctx = if raw {
            ctx.clone()
        } else {
            self.code_frame(
                block,
                ctx,
                text,
                styled.as_deref().map(Vec::as_slice),
                ansi,
                source_file,
            )
        };
        if !raw {
            self.code_header(&frame_ctx, kind, label, file, text);
        }
        self.code_lines(
            &frame_ctx,
            text,
            first_line,
            styled.as_deref().map(Vec::as_slice),
            CodeRows {
                raw,
                diff: code::is_diff_language(label),
                ansi,
                source_file,
                highlights,
            },
        );
    }

    fn code_lines(
        &mut self,
        ctx: &LineContext,
        code: &str,
        first_line: usize,
        stylings: Option<&[Vec<Span>]>,
        display: CodeRows<'_>,
    ) {
        let options = self.options.config;
        let raw = display.raw;
        let numbers = display.source_file || (options.line_numbers && !raw);
        let digits = code.split('\n').count().to_string().len();
        let wrap = (options.code_wrap || self.options.headless) && !raw;
        let mut in_hunk = false;
        for (index, source) in code.split('\n').enumerate() {
            let mut fallback = [Span::default()];
            let spans = if let Some(spans) = stylings.and_then(|lines| lines.get(index)) {
                spans
            } else {
                fallback[0].text = source.into();
                &fallback[..]
            };
            let mut glyphs = text::glyphs(spans, false);
            let original: Arc<str> = if display.ansi && !raw {
                Arc::from(text::safe(&text::plain(spans)))
            } else {
                Arc::from(text::safe(source))
            };
            let mut column = 0;
            for glyph in &mut glyphs {
                if glyph
                    .copy_range()
                    .and_then(|range| original.as_bytes().get(range.start).copied())
                    == Some(b'\t')
                {
                    let tab = options.tab_width.max(1);
                    glyph.set_width(tab - column % tab);
                    let width = glyph.width();
                    glyph.text = "                "
                        .get(..width)
                        .map_or_else(|| " ".repeat(width).as_str().into(), Into::into);
                }
                column += glyph.width();
            }
            if display.diff {
                if source.starts_with("diff --git ") {
                    in_hunk = false;
                } else if source
                    .strip_prefix("@@ ")
                    .is_some_and(|hunk| hunk.contains(" @@"))
                    || source
                        .strip_prefix("@@@ ")
                        .is_some_and(|hunk| hunk.contains(" @@@"))
                {
                    in_hunk = true;
                }
            }
            let surface = if raw {
                None
            } else if display
                .highlights
                .iter()
                .any(|range| range.contains(&(index + 1)))
            {
                Some(Surface::LineHighlight)
            } else if display.diff
                && source.starts_with('+')
                && (in_hunk || !source.starts_with("+++ "))
            {
                Some(Surface::Insert)
            } else if display.diff
                && source.starts_with('-')
                && (in_hunk || !source.starts_with("--- "))
            {
                Some(Surface::Delete)
            } else {
                Some(Surface::Code)
            };
            self.logical += 1;
            let margin = if numbers { digits + 2 } else { 0 };
            let capacity = ctx.limit();
            let wrap_mark = format!("{} ", self.icons.code_wrap);
            let wrap_w = text::width(&wrap_mark);
            let mut from = 0;
            loop {
                let first_width = glyphs.get(from).map_or(1, |glyph| glyph.width().max(1));
                let inner_pad =
                    usize::from(!raw && capacity > 4 && capacity > margin + first_width);
                let marker = if from > 0 && capacity >= margin + inner_pad + first_width + wrap_w {
                    wrap_w
                } else {
                    0
                };
                let limit = capacity.saturating_sub(inner_pad + margin + marker).max(1);
                let mut end = glyphs.len();
                if wrap {
                    let mut measured = 0;
                    end = from
                        + glyphs[from..]
                            .iter()
                            .take_while(|g| {
                                measured += g.width();
                                measured <= limit
                            })
                            .count()
                            .max(usize::from(from < glyphs.len()));
                }
                let mut line = ctx.line(false);
                line.source = first_line + index;
                line.surface = surface.or(ctx.surface);
                if inner_pad > 0 {
                    line.prefix
                        .extend(text::glyphs(&[Span::decoration(" ", Role::Guide)], false));
                }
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
                    line.prefix.extend(text::glyphs(
                        &[Span::decoration(wrap_mark.as_str(), Role::Muted)],
                        false,
                    ));
                }
                line.content.extend_from_slice(&glyphs[from..end]);
                let start = glyphs
                    .get(from)
                    .and_then(|g| g.copy_range().map(|range| range.start))
                    .unwrap_or(0);
                let stop = glyphs
                    .get(end)
                    .and_then(|g| g.copy_range().map(|range| range.start))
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

fn expanded_line_width(line: &str, tab_width: usize) -> usize {
    let tab = tab_width.max(1);
    let safe = text::safe(line);
    let mut col = 0;
    for (i, part) in safe.split('\t').enumerate() {
        if i > 0 {
            col += tab - col % tab;
        }
        col += text::width(part);
    }
    col
}

#[derive(Default)]
struct CodeRows<'a> {
    raw: bool,
    diff: bool,
    ansi: bool,
    source_file: bool,
    highlights: &'a [RangeInclusive<usize>],
}

pub fn closest(lines: &[Line], source: usize) -> usize {
    lines
        .iter()
        .enumerate()
        .min_by_key(|(_, line)| {
            (
                line.source.abs_diff(source),
                line.block.is_none(),
                line.copy_is_empty(),
                line.content.is_empty(),
            )
        })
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
    semantic_copy_as(
        doc,
        lines,
        selection,
        if tsv {
            table::CopyFormat::Tsv
        } else {
            table::CopyFormat::Markdown
        },
    )
}

pub fn semantic_copy_as(
    doc: &Document,
    lines: &[Line],
    selection: Selection,
    format: table::CopyFormat,
) -> String {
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
                        col += g.width();
                        (col > columns.start && start < columns.end)
                            .then_some(g.copy_range())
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
                Kind::Table(table) => Some(table::copy_as(table, rows, format)),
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
                if column < at + glyph.width() {
                    return glyph.text.to_string();
                }
                previous.clear();
                previous.push_str(&glyph.text);
            } else {
                current.push_str(&glyph.text);
            }
        }
        at += glyph.width();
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
        at += glyph.width();
    }
    out
}
