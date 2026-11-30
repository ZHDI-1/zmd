use std::{collections::HashMap, io};

use super::{Layout, Line, LineContext};
use crate::{
    config::{Alignment, CardStyle, Separators, TableBorder, TableStyle},
    document::{Block, Document, Table, TableAlignment},
    text::{self, Glyph, Span},
    theme::{Role, Surface},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Class {
    Numeric,
    Compact,
    Narrative,
    TokenHeavy,
}

#[derive(Debug)]
struct Column {
    class: Class,
    natural: usize,
    header: usize,
    minimum: usize,
    min_glyph: usize,
}

#[derive(Clone, Copy, Debug)]
enum CardReason {
    Manual,
    Narrow,
    DenseProse { cols: usize },
}

#[derive(Clone, Copy, Debug)]
struct GridGeometry {
    border: TableBorder,
    /// Booktabs: column gutter (2 or 3 spaces).
    /// Minimal: padding on each side of inner `│` (1 or 2 spaces).
    /// Box: unused (fixed `│ cell │` = 1 space each side).
    spacing: usize,
}

impl GridGeometry {
    fn for_budget(border: TableBorder, columns: &[Column], max_width: usize) -> Self {
        let n = columns.len();
        let natural_cells: usize = columns.iter().map(|c| c.natural).sum();
        let min_cells: usize = columns.iter().map(|c| c.min_glyph).sum();
        let spacing = match border {
            TableBorder::Booktabs => {
                let wide_overhead = 2 + n.saturating_sub(1) * 3;
                if n > 1
                    && max_width >= 48
                    && (natural_cells + wide_overhead <= max_width
                        || (max_width >= 60 && min_cells + wide_overhead + n * 2 <= max_width))
                {
                    3
                } else {
                    2
                }
            }
            TableBorder::Minimal => {
                let wide_overhead = 2 + n.saturating_sub(1) * 5;
                if n > 1 && max_width >= 56 && natural_cells + wide_overhead <= max_width {
                    2
                } else {
                    1
                }
            }
            TableBorder::Box => 1,
        };
        Self { border, spacing }
    }

    fn overhead(self, cols: usize) -> usize {
        match self.border {
            TableBorder::Booktabs => 2 + cols.saturating_sub(1) * self.spacing,
            TableBorder::Minimal => 2 + cols.saturating_sub(1) * (self.spacing * 2 + 1),
            TableBorder::Box => cols * 3 + 1,
        }
    }

    fn total_width(self, widths: &[usize]) -> usize {
        widths.iter().sum::<usize>() + self.overhead(widths.len())
    }
}

fn numeric(value: &str) -> bool {
    let value = value
        .trim()
        .trim_matches(crate::char_tables::NUMERIC_WRAPPER_CHARS);
    value.chars().any(|ch| ch.is_ascii_digit())
        && value.chars().all(crate::char_tables::is_numeric_body_char)
}

fn is_token_break(c: char) -> bool {
    c.is_whitespace() || text::cjk(c) || crate::char_tables::is_table_token_break_punct(c)
}

fn analyze(table: &Table, glyphs: &[Vec<Vec<Glyph>>]) -> Vec<Column> {
    (0..table.aligns.len())
        .map(|col| {
            let mut natural = 1;
            let mut header = 1;
            let mut token = 1;
            let mut min_glyph = 1;
            let mut values = 0;
            let mut numbers = 0;
            let mut long_token_cells = 0;
            for (row, cells) in glyphs.iter().enumerate() {
                let Some(glyphs) = cells.get(col) else {
                    continue;
                };
                let value: String = glyphs.iter().map(|g| g.text.as_str()).collect();
                let cell_w: usize = glyphs.iter().map(|g| g.width()).sum();
                natural = natural.max(cell_w);
                if row == 0 {
                    header = header.max(cell_w);
                }
                let mut cell_max_token = 0;
                let mut word = 0;
                for g in glyphs {
                    min_glyph = min_glyph.max(g.width().min(2));
                    let c = g.text.chars().next().unwrap_or(' ');
                    if is_token_break(c) {
                        cell_max_token = cell_max_token.max(word).max(g.width());
                        word = 0;
                    } else {
                        word += g.width();
                    }
                }
                cell_max_token = cell_max_token.max(word);
                token = token.max(cell_max_token);
                if row > 0 && !value.trim().is_empty() {
                    values += 1;
                    numbers += usize::from(numeric(&value));
                    if cell_max_token >= 18 {
                        long_token_cells += 1;
                    }
                }
            }
            let class = if values > 0 && numbers * 5 >= values * 4 {
                Class::Numeric
            } else if natural <= 14 {
                Class::Compact
            } else if values > 0 && long_token_cells * 2 >= values {
                Class::TokenHeavy
            } else {
                Class::Narrative
            };
            let minimum = match class {
                Class::Numeric => natural.min(18),
                Class::Compact => natural,
                Class::Narrative => header.max(token.min(10)).clamp(6, 14).min(natural),
                Class::TokenHeavy => token.clamp(6, 14).min(natural),
            };
            Column {
                class,
                natural,
                header,
                minimum,
                min_glyph: min_glyph.min(natural).max(1),
            }
        })
        .collect()
}

fn col_wrap_stats(glyphs: &[Vec<Vec<Glyph>>], col: usize, width: usize) -> (usize, usize) {
    let mut total = 0;
    let mut max_lines = 1;
    for row in glyphs {
        if let Some(cell) = row.get(col) {
            let count = text::wrap(cell, width.max(1)).len().max(1);
            total += count;
            max_lines = max_lines.max(count);
        }
    }
    (total, max_lines)
}

struct WrapStats<'a> {
    glyphs: &'a [Vec<Vec<Glyph>>],
    heights: HashMap<(usize, usize), (usize, usize)>,
}

impl WrapStats<'_> {
    fn height(&mut self, col: usize, width: usize) -> (usize, usize) {
        *self
            .heights
            .entry((col, width))
            .or_insert_with(|| col_wrap_stats(self.glyphs, col, width))
    }
}

fn squeeze(
    columns: &[Column],
    wrap_stats: &mut WrapStats<'_>,
    budget: usize,
    force_grid: bool,
    headless: bool,
    narrative_cap: Option<usize>,
) -> Option<Vec<usize>> {
    let targets: Vec<usize> = columns
        .iter()
        .map(|c| match (narrative_cap, c.class) {
            (Some(cap), Class::Narrative) => c.natural.min(cap).max(c.minimum),
            _ => c.natural,
        })
        .collect();
    let total_target: usize = targets.iter().sum();
    if total_target <= budget {
        return Some(targets);
    }
    let min_floor: usize = columns.iter().map(|c| c.min_glyph).sum();
    if budget < min_floor {
        if headless {
            return None;
        }
        return force_grid.then(|| {
            columns
                .iter()
                .map(|c| c.natural.min(6).max(c.min_glyph))
                .collect()
        });
    }
    let mut widths: Vec<usize> = columns.iter().map(|c| c.minimum).collect();
    if widths.iter().sum::<usize>() > budget {
        // Even protected minimums exceed budget: fall back to fair floors if forced, else cards.
        if !force_grid {
            return None;
        }
        widths = columns
            .iter()
            .map(|c| {
                let floor = match c.class {
                    Class::Numeric => c.natural.min(10),
                    Class::Compact => c.natural.min(8),
                    _ => c.header.min(6),
                };
                floor.max(c.min_glyph).min(c.natural)
            })
            .collect();
        while widths.iter().sum::<usize>() > budget {
            let Some(widest) = (0..widths.len())
                .filter(|&i| widths[i] > columns[i].min_glyph)
                .max_by_key(|&i| widths[i])
            else {
                break;
            };
            widths[widest] -= 1;
        }
    }
    let mut remaining = budget.saturating_sub(widths.iter().sum::<usize>());
    let mut stats: Vec<(usize, usize)> = (0..columns.len())
        .map(|col| wrap_stats.height(col, widths[col]))
        .collect();
    // Greedily allocate remaining budget to the column with the heaviest wrapped line height,
    // balancing narrative/dense columns instead of leaving wide empty voids in sparse columns.
    while remaining > 0 {
        let best = (0..columns.len())
            .filter(|&c| widths[c] < targets[c])
            .max_by_key(|&c| {
                let (total_lines, max_lines) = stats[c];
                let deficit = targets[c] - widths[c];
                (total_lines, max_lines, deficit)
            });
        let Some(col) = best else {
            break;
        };
        widths[col] += 1;
        remaining -= 1;
        stats[col] = wrap_stats.height(col, widths[col]);
    }
    Some(widths)
}

type WrappedGrid = Vec<Vec<Vec<std::ops::Range<usize>>>>;

fn wrap_cells(glyphs: &[Vec<Vec<Glyph>>], widths: &[usize]) -> (WrappedGrid, bool) {
    let wrapped: WrappedGrid = glyphs
        .iter()
        .map(|cells| {
            cells
                .iter()
                .zip(widths)
                .map(|(glyphs, &limit)| text::wrap(glyphs, limit))
                .collect::<Vec<_>>()
        })
        .collect();
    let overflow = wrapped.iter().zip(glyphs).any(|(row, cells)| {
        row.iter()
            .zip(cells)
            .zip(widths)
            .any(|((segments, cell), &limit)| {
                segments.iter().any(|range| {
                    cell[range.clone()].iter().map(|g| g.width()).sum::<usize>() > limit
                })
            })
    });
    (wrapped, overflow)
}

fn solve_at(
    columns: &[Column],
    wrap_stats: &mut WrapStats<'_>,
    border: TableBorder,
    max_width: usize,
    force_grid: bool,
    headless: bool,
    narrative_cap: Option<usize>,
) -> Option<(GridGeometry, Vec<usize>, WrappedGrid, bool)> {
    let geom = GridGeometry::for_budget(border, columns, max_width);
    let overhead = geom.overhead(columns.len());
    let content = max_width.saturating_sub(overhead);
    let widths = squeeze(
        columns,
        wrap_stats,
        content,
        force_grid,
        headless,
        narrative_cap,
    )?;
    let (wrapped, overflow) = wrap_cells(wrap_stats.glyphs, &widths);
    Some((geom, widths, wrapped, overflow))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    layout: &mut Layout,
    doc: &Document,
    block: &Block,
    ctx: &LineContext,
    table: &Table,
    mode: TableStyle,
    zoom: bool,
) -> io::Result<()> {
    if table.aligns.is_empty() || table.rows.is_empty() {
        return Ok(());
    }
    if mode == TableStyle::Cards && !zoom {
        return cards(layout, ctx, table, CardReason::Manual);
    }
    let glyphs: Vec<Vec<Vec<Glyph>>> = table
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| layout.glyphs(cell, layout.options.config.pangu))
                .collect()
        })
        .collect();
    let mut wrap_stats = WrapStats {
        glyphs: &glyphs,
        heights: HashMap::new(),
    };

    let config = layout.options.config;
    let border = config.table_border;
    let columns = analyze(table, &glyphs);
    let top_level = block.container_path.is_empty() && block.prefixes.is_empty();
    let pane = layout.options.width.max(1);
    let margins = super::document_margins(pane);
    let body = if config.alignment == Alignment::Full {
        pane.saturating_sub(margins * 2)
    } else {
        config.measure.min(pane.saturating_sub(margins * 2))
    }
    .max(1);
    let avail = ctx.limit();
    let headless = layout.options.headless && !zoom;

    let solved = if zoom {
        let geom = GridGeometry::for_budget(border, &columns, usize::MAX / 2);
        let natural =
            columns.iter().map(|c| c.natural).sum::<usize>() + geom.overhead(columns.len());
        solve_at(
            &columns,
            &mut wrap_stats,
            border,
            natural.max(avail),
            true,
            false,
            None,
        )
    } else if mode == TableStyle::Grid {
        solve_at(
            &columns,
            &mut wrap_stats,
            border,
            avail,
            true,
            headless,
            None,
        )
    } else {
        // Auto mode: prefer fitting gracefully inside the prose reading measure (`body`, capped at
        // 104 cols in ultra-wide Full mode) with a comfortable Narrative soft cap so a single long
        // remark never stretches a table across a wide screen. Only break out (with a stricter
        // Narrative cap and controlled ceiling) when genuine multi-column width demands it.
        const MEASURE_NARRATIVE_CAP: usize = 64;
        const BREAKOUT_NARRATIVE_CAP: usize = 46;
        let primary_limit = if top_level {
            body.min(104).min(avail)
        } else {
            avail
        };
        let primary = solve_at(
            &columns,
            &mut wrap_stats,
            border,
            primary_limit,
            false,
            headless,
            Some(MEASURE_NARRATIVE_CAP),
        );
        let primary_hard_fail = match &primary {
            None => true,
            Some((_, _, _, overflow)) => *overflow,
        };
        let primary_cards = primary.as_ref().is_some_and(|(_, _, wrapped, overflow)| {
            !*overflow && auto_card_reason(table, &columns, &glyphs, wrapped, avail).is_some()
        });
        let breakout_limit = (body + 28).min(124).min(avail).max(primary_limit);
        if top_level && breakout_limit > primary_limit && (primary_hard_fail || primary_cards) {
            let breakout = solve_at(
                &columns,
                &mut wrap_stats,
                border,
                breakout_limit,
                false,
                headless,
                Some(BREAKOUT_NARRATIVE_CAP),
            );
            if primary_hard_fail {
                breakout.or(primary)
            } else if breakout.as_ref().is_some_and(|(_, _, wrapped, overflow)| {
                !*overflow && auto_card_reason(table, &columns, &glyphs, wrapped, avail).is_none()
            }) {
                breakout
            } else {
                primary
            }
        } else {
            primary
        }
    };

    let mut reason = CardReason::Narrow;
    if let Some((geom, widths, wrapped, overflow)) = solved {
        if zoom || mode == TableStyle::Grid {
            return grid(
                layout, doc, block, ctx, table, glyphs, geom, &widths, &wrapped,
            );
        }
        if !overflow {
            match auto_card_reason(table, &columns, &glyphs, &wrapped, avail) {
                Some(dense) => reason = dense,
                None => {
                    return grid(
                        layout, doc, block, ctx, table, glyphs, geom, &widths, &wrapped,
                    );
                }
            }
        }
    }
    drop(glyphs);
    cards(layout, ctx, table, reason)
}

fn auto_card_reason(
    table: &Table,
    columns: &[Column],
    glyphs: &[Vec<Vec<Glyph>>],
    wrapped: &[Vec<Vec<std::ops::Range<usize>>>],
    avail: usize,
) -> Option<CardReason> {
    let data_rows = table.rows.len().saturating_sub(1);
    let row_heights: Vec<usize> = wrapped
        .iter()
        .skip(1)
        .map(|cells| cells.iter().map(Vec::len).max().unwrap_or(1))
        .collect();
    let tall = row_heights.iter().filter(|&&h| h >= 5).count();
    let excessive_wrap = tall > 0 && tall * 3 >= data_rows;

    // Content-Aware Auto-Cards Engine:
    // Promote prose-dense comparison tables to Card View even on wide screens, while keeping
    // metric / structured data tables in crisp Booktabs Grid.
    let narrative_cols = columns
        .iter()
        .filter(|c| c.class == Class::Narrative)
        .count();
    let avg_row_height_x10 = if data_rows > 0 {
        row_heights.iter().sum::<usize>() * 10 / data_rows
    } else {
        0
    };
    let avg_row_text_w = if data_rows > 0 {
        glyphs
            .iter()
            .skip(1)
            .map(|row| {
                row.iter()
                    .map(|cell| cell.iter().map(|g| g.width()).sum::<usize>())
                    .sum::<usize>()
            })
            .sum::<usize>()
            / data_rows
    } else {
        0
    };
    let max_narrative_avg_x10 = (0..columns.len())
        .filter(|&c| columns[c].class == Class::Narrative)
        .map(|c| {
            if data_rows > 0 {
                wrapped
                    .iter()
                    .skip(1)
                    .map(|row| row.get(c).map_or(1, Vec::len))
                    .sum::<usize>()
                    * 10
                    / data_rows
            } else {
                0
            }
        })
        .max()
        .unwrap_or(0);
    let multi_narrative_dense = data_rows >= 2 && narrative_cols >= 2 && avg_row_height_x10 >= 30;
    let single_narrative_dense = data_rows >= 2
        && narrative_cols >= 1
        && avg_row_text_w >= 110
        && max_narrative_avg_x10 >= 30;

    if multi_narrative_dense
        || single_narrative_dense
        || (excessive_wrap && avail >= 60 && narrative_cols >= 1 && columns.len() >= 2)
    {
        Some(CardReason::DenseProse {
            cols: columns.len(),
        })
    } else if excessive_wrap {
        Some(CardReason::Narrow)
    } else {
        None
    }
}

fn row_line(ctx: &LineContext, table: &Table, index: usize, first_row: bool) -> Line {
    let mut line = ctx.line(first_row);
    line.source = table.sources.get(index).copied().unwrap_or(ctx.source);
    line.copy = super::CopyLine::Table {
        id: ctx.block,
        row: index,
    };
    line
}

fn push_aligned_segment(
    spans: &mut Vec<text::Span>,
    length: usize,
    fill: &str,
    heavy: &str,
    align: Option<TableAlignment>,
    rule_role: Role,
) {
    let mut push = |text: String, role: Role| {
        if !text.is_empty() {
            spans.push(text::Span::decoration(text, role));
        }
    };
    if length == 0 {
        return;
    }
    match align {
        Some(TableAlignment::Left) => {
            push(heavy.to_owned(), Role::Muted);
            push(fill.repeat(length - 1), rule_role);
        }
        Some(TableAlignment::Right) => {
            push(fill.repeat(length - 1), rule_role);
            push(heavy.to_owned(), Role::Muted);
        }
        Some(TableAlignment::Center) => {
            push(heavy.to_owned(), Role::Muted);
            push(fill.repeat(length.saturating_sub(2)), rule_role);
            if length > 1 {
                push(heavy.to_owned(), Role::Muted);
            }
        }
        _ => push(fill.repeat(length), rule_role),
    }
}

fn box_rule_spans(
    left: &str,
    mid: &str,
    right: &str,
    fill: &str,
    heavy: &str,
    widths: &[usize],
    aligns: Option<&[TableAlignment]>,
) -> Vec<text::Span> {
    let mut spans = Vec::new();
    spans.push(text::Span::decoration(left, Role::Rule));
    for (i, &cell) in widths.iter().enumerate() {
        if i > 0 {
            spans.push(text::Span::decoration(mid, Role::Rule));
        }
        push_aligned_segment(
            &mut spans,
            cell + 2,
            fill,
            heavy,
            aligns.map(|a| a[i]),
            Role::Rule,
        );
    }
    spans.push(text::Span::decoration(right, Role::Rule));
    spans
}

fn booktabs_header_rule(
    bx: &crate::icons::BoxGlyphs,
    widths: &[usize],
    gutter: usize,
    aligns: &[TableAlignment],
) -> Vec<text::Span> {
    let mut spans = Vec::new();
    spans.push(text::Span::decoration(" ", Role::Guide));
    for (i, &cell) in widths.iter().enumerate() {
        if i > 0 {
            spans.push(text::Span::decoration(" ".repeat(gutter), Role::Guide));
        }
        push_aligned_segment(
            &mut spans,
            cell,
            &bx.horizontal,
            &bx.heavy_horizontal,
            Some(aligns[i]),
            Role::Rule,
        );
    }
    spans.push(text::Span::decoration(" ", Role::Guide));
    spans
}

fn minimal_rule_spans(
    bx: &crate::icons::BoxGlyphs,
    widths: &[usize],
    sep_pad: usize,
    fill: &str,
    aligns: Option<&[TableAlignment]>,
    rule_role: Role,
) -> Vec<text::Span> {
    let mut spans = Vec::new();
    let last_col = widths.len().saturating_sub(1);
    for (i, &cell) in widths.iter().enumerate() {
        if i > 0 {
            spans.push(text::Span::decoration(bx.cross.as_ref(), Role::Guide));
        }
        let left_extra = if i == 0 { 1 } else { sep_pad };
        let right_extra = if i == last_col { 1 } else { sep_pad };
        push_aligned_segment(
            &mut spans,
            left_extra + cell + right_extra,
            fill,
            &bx.heavy_horizontal,
            aligns.map(|a| a[i]),
            rule_role,
        );
    }
    spans
}

fn framed(
    layout: &Layout,
    doc: &Document,
    block: &Block,
    original: &LineContext,
    content_width: usize,
) -> LineContext {
    let mut context = original.clone();
    let config = layout.options.config;
    let prefix = context.first.iter().map(|glyph| glyph.width()).sum::<usize>();
    let pane = layout.options.width.max(1);
    let top_level = block.container_path.is_empty() && block.prefixes.is_empty();
    let natural = content_width + prefix;
    if layout.options.zoom.is_some() {
        context.width = natural.min(pane.saturating_sub(context.x)).max(1);
        return context;
    }
    if !top_level || prefix > 0 {
        context.width = natural
            .min(context.width)
            .min(pane.saturating_sub(context.x))
            .max(1);
        return context;
    }
    let margins = super::document_margins(pane);
    let body = if config.alignment == Alignment::Full {
        pane.saturating_sub(margins * 2)
    } else {
        config.measure.min(pane.saturating_sub(margins * 2))
    }
    .max(1);
    let wide_text = body > 104;
    let table_w = content_width.min(context.width).max(1);
    if !wide_text || table_w * 3 > body * 2 {
        // Normal/split text areas or large tables in wide areas: symmetrically centered.
        context.x = pane.saturating_sub(table_w) / 2;
    } else {
        // Small/medium tables in ultra-wide text areas: align with prose + section indent.
        let sec_pad = super::section_indent_width(doc, block, config, body);
        context.x = super::document_x(config, pane, false) + sec_pad;
    }
    context.width = table_w.min(pane.saturating_sub(context.x)).max(1);
    context
}

#[allow(clippy::too_many_arguments)]
fn grid(
    layout: &mut Layout,
    doc: &Document,
    block: &Block,
    ctx: &LineContext,
    table: &Table,
    glyphs: Vec<Vec<Vec<Glyph>>>,
    geom: GridGeometry,
    widths: &[usize],
    wrapped: &WrappedGrid,
) -> io::Result<()> {
    let content_width = geom.total_width(widths);
    let context = framed(layout, doc, block, ctx, content_width);
    let ctx = &context;
    let bx = layout.icons.box_chars.clone();

    let push_rule = |layout: &mut Layout, spans: Vec<text::Span>, index: usize, first_row: bool| {
        let mut line = ctx.line(first_row);
        line.source = table.sources.get(index).copied().unwrap_or(ctx.source);
        line.content.extend(text::glyphs(&spans, false));
        layout.lines.push(line);
    };

    // Top rule
    match geom.border {
        TableBorder::Booktabs | TableBorder::Minimal => {
            push_rule(
                layout,
                vec![text::Span::decoration(
                    bx.horizontal.repeat(content_width),
                    Role::Rule,
                )],
                0,
                true,
            );
        }
        TableBorder::Box => {
            push_rule(
                layout,
                box_rule_spans(
                    &bx.top_left,
                    &bx.tee_top,
                    &bx.top_right,
                    &bx.horizontal,
                    &bx.heavy_horizontal,
                    widths,
                    None,
                ),
                0,
                true,
            );
        }
    }

    let multiline = wrapped
        .iter()
        .any(|row| row.iter().any(|segments| segments.len() > 1));
    let sep_mode = layout.options.config.table_row_sep;

    for (row, (segments, cells)) in wrapped.iter().zip(glyphs).enumerate() {
        let mut cells: Vec<_> = cells
            .into_iter()
            .map(|cell| (0, cell.into_iter()))
            .collect();
        let height = segments.iter().map(Vec::len).max().unwrap_or(1);
        for y in 0..height {
            let mut line = row_line(ctx, table, row, false);
            line.surface = if row == 0 {
                Some(Surface::Header)
            } else if row % 2 == 1 && layout.options.config.zebra {
                Some(Surface::Zebra)
            } else {
                ctx.surface
            };
            match geom.border {
                TableBorder::Booktabs | TableBorder::Minimal => {
                    line.decorate(" ", Role::Guide);
                }
                TableBorder::Box => {
                    line.decorate(bx.vertical.as_ref(), Role::Rule);
                }
            }
            for (col, &limit) in widths.iter().enumerate() {
                if col > 0 {
                    match geom.border {
                        TableBorder::Booktabs => {
                            line.decorate(" ".repeat(geom.spacing), Role::Guide);
                        }
                        TableBorder::Minimal => {
                            let pad = " ".repeat(geom.spacing);
                            line.decorate(format!("{pad}{}{pad}", bx.vertical), Role::Guide);
                        }
                        TableBorder::Box => (),
                    }
                }
                let mut used = 0;
                let mut visible = Vec::new();
                if let Some(part) = segments.get(col).and_then(|s| s.get(y)) {
                    let (consumed, glyphs) = &mut cells[col];
                    if part.start > *consumed {
                        glyphs.nth(part.start - *consumed - 1);
                    }
                    let mut fits = true;
                    for mut glyph in glyphs.by_ref().take(part.len()) {
                        fits &= used + glyph.width() <= limit;
                        if fits {
                            used += glyph.width();
                            glyph.style.bold |= row == 0;
                            visible.push(glyph);
                        }
                    }
                    *consumed = part.end;
                }
                let padding = limit.saturating_sub(used);
                let left = match table.aligns[col] {
                    TableAlignment::Right => padding,
                    TableAlignment::Center => padding / 2,
                    _ => 0,
                };
                let right = padding - left;
                let box_pad = usize::from(geom.border == TableBorder::Box);
                if left + box_pad > 0 {
                    line.decorate(
                        " ".repeat(left + box_pad),
                        if geom.border == TableBorder::Box {
                            Role::Rule
                        } else {
                            Role::Guide
                        },
                    );
                }
                line.content.extend(visible);
                match geom.border {
                    TableBorder::Booktabs | TableBorder::Minimal => {
                        if right > 0 {
                            line.decorate(" ".repeat(right), Role::Guide);
                        }
                    }
                    TableBorder::Box => {
                        line.decorate(
                            format!("{}{}", " ".repeat(right + 1), bx.vertical),
                            Role::Rule,
                        );
                    }
                }
            }
            if geom.border != TableBorder::Box {
                line.decorate(" ", Role::Guide);
            }
            layout.lines.push(line);
        }

        // Header separator / body row separator
        if row == 0 && table.rows.len() > 1 {
            let spans = match geom.border {
                TableBorder::Booktabs => {
                    booktabs_header_rule(&bx, widths, geom.spacing, &table.aligns)
                }
                TableBorder::Minimal => minimal_rule_spans(
                    &bx,
                    widths,
                    geom.spacing,
                    &bx.horizontal,
                    Some(&table.aligns),
                    Role::Rule,
                ),
                TableBorder::Box => box_rule_spans(
                    &bx.tee_left,
                    &bx.cross,
                    &bx.tee_right,
                    &bx.horizontal,
                    &bx.heavy_horizontal,
                    widths,
                    Some(&table.aligns),
                ),
            };
            push_rule(layout, spans, row, false);
        } else if row + 1 < table.rows.len()
            && (sep_mode == Separators::Always || (sep_mode == Separators::Adaptive && multiline))
        {
            let spans = match geom.border {
                TableBorder::Booktabs => {
                    let ch = if sep_mode == Separators::Always {
                        bx.horizontal.as_ref()
                    } else {
                        bx.dotted_horizontal.as_ref()
                    };
                    vec![text::Span::decoration(
                        ch.repeat(content_width),
                        Role::Guide,
                    )]
                }
                TableBorder::Minimal => {
                    let ch = if sep_mode == Separators::Always {
                        bx.horizontal.as_ref()
                    } else {
                        bx.dashed_horizontal.as_ref()
                    };
                    minimal_rule_spans(&bx, widths, geom.spacing, ch, None, Role::Guide)
                }
                TableBorder::Box => {
                    let fill = if sep_mode == Separators::Always {
                        bx.horizontal.as_ref()
                    } else {
                        bx.dashed_horizontal.as_ref()
                    };
                    box_rule_spans(
                        &bx.tee_left,
                        &bx.cross,
                        &bx.tee_right,
                        fill,
                        &bx.heavy_horizontal,
                        widths,
                        None,
                    )
                }
            };
            push_rule(layout, spans, row, false);
        }
        layout.flush_rows()?;
    }

    // Bottom rule
    let last_idx = table.rows.len() - 1;
    let header_only = table.rows.len() == 1;
    let bottom_spans = match geom.border {
        TableBorder::Booktabs if header_only => {
            booktabs_header_rule(&bx, widths, geom.spacing, &table.aligns)
        }
        TableBorder::Booktabs => {
            vec![text::Span::decoration(
                bx.horizontal.repeat(content_width),
                Role::Rule,
            )]
        }
        TableBorder::Minimal if header_only => minimal_rule_spans(
            &bx,
            widths,
            geom.spacing,
            &bx.horizontal,
            Some(&table.aligns),
            Role::Rule,
        ),
        TableBorder::Minimal => {
            vec![text::Span::decoration(
                bx.horizontal.repeat(content_width),
                Role::Rule,
            )]
        }
        TableBorder::Box => box_rule_spans(
            &bx.bottom_left,
            &bx.tee_bottom,
            &bx.bottom_right,
            &bx.horizontal,
            &bx.heavy_horizontal,
            widths,
            header_only.then_some(&table.aligns[..]),
        ),
    };
    push_rule(layout, bottom_spans, last_idx, false);
    Ok(())
}

fn card_line(ctx: &LineContext, table: &Table, index: usize, first_row: bool) -> Line {
    Line {
        table_cards: true,
        ..row_line(ctx, table, index, first_row)
    }
}

fn key_glyph(mut glyph: Glyph) -> Glyph {
    glyph.style.bold = true;
    if glyph.style.role == Role::Text {
        glyph.style.role = Role::Link;
    }
    glyph
}

fn card_frame(layout: &Layout, original: &LineContext) -> LineContext {
    let mut context = original.clone();
    let config = layout.options.config;
    let prefix = context
        .first
        .iter()
        .map(|glyph| glyph.width())
        .sum::<usize>();
    let pane = layout.options.width;
    let margins = super::document_margins(pane);
    let max_avail = pane.saturating_sub(margins * 2).max(1);
    let target = match config.card_align {
        Alignment::Full => max_avail,
        Alignment::Center | Alignment::Left => config.card_width.min(max_avail),
    };
    if prefix > 0 {
        context.width = target.min(context.width).max(prefix + 1);
        return context;
    }
    let card_total = target.min(context.width).max(1);
    context.x = match config.card_align {
        Alignment::Center => pane.saturating_sub(card_total) / 2,
        Alignment::Left | Alignment::Full => margins,
    };
    context.width = card_total.min(pane.saturating_sub(context.x)).max(1);
    context
}

fn cards(
    layout: &mut Layout,
    ctx: &LineContext,
    table: &Table,
    reason: CardReason,
) -> io::Result<()> {
    let context = card_frame(layout, ctx);
    let ctx = &context;
    let limit = ctx.limit();
    let style = layout.options.config.card_style;
    let pangu = layout.options.config.pangu;
    let icons = layout.icons.clone();
    let row_glyphs = |row: &[Vec<Span>]| -> Vec<_> {
        row.iter()
            .map(|cell| super::glyphs_with_icons(&icons, cell, pangu))
            .collect()
    };
    let headers = row_glyphs(&table.rows[0]);
    let widths: Vec<usize> = headers
        .iter()
        .map(|header| header.iter().map(|g| g.width()).sum())
        .collect();
    let total_rows = table.rows.len().saturating_sub(1);
    let pad = if limit >= 24 { 2 } else { 0 };
    let inner = limit.saturating_sub(pad * 2).max(1);

    // Scheme C2 caption: primary column bold left-aligned (hanging `▤ ` aligns the title dead-above
    // card titles at col `pad`), secondary attributes muted right-aligned indented by `pad` to align
    // dead-above `1 / N`. Show `cols` ONLY when Auto-Cards triggered due to prose density.
    let col0_name: String = headers
        .first()
        .map(|h| h.iter().map(|g| g.text.as_str()).collect::<String>())
        .unwrap_or_default();
    let col0_name = col0_name.replace(['\n', '\r'], " ");
    let col0_name = col0_name.trim();
    let title_text = if headers.len() >= 2 && !col0_name.is_empty() {
        col0_name
    } else {
        "Table"
    };
    let item_word = if total_rows == 1 { "item" } else { "items" };
    let dot = layout.icons.typo.mid_dot.as_ref();
    let attr_candidates: Vec<String> = match reason {
        CardReason::DenseProse { cols } => {
            let col_word = if cols == 1 { "col" } else { "cols" };
            vec![
                format!("{total_rows} {item_word} {dot} {cols} {col_word} {dot} T grid"),
                format!("{total_rows} {item_word} {dot} {cols} {col_word}"),
                format!("{total_rows} {item_word}"),
            ]
        }
        CardReason::Narrow => vec![
            format!("{total_rows} {item_word} {dot} narrow {dot} T grid"),
            format!("{total_rows} {item_word} {dot} T grid"),
            format!("{total_rows} {item_word}"),
        ],
        CardReason::Manual => vec![
            format!("{total_rows} {item_word} {dot} T grid"),
            format!("{total_rows} {item_word}"),
        ],
    };
    let mut label = card_line(ctx, table, 0, true);
    let cap_budget = limit.saturating_sub(pad).max(1);
    let icon = if cap_budget >= 4 && !layout.icons.table_card.is_empty() {
        format!("{} ", layout.icons.table_card)
    } else {
        String::new()
    };
    let icon_w = text::width(&icon);
    let title_w = text::width(title_text);
    let chosen_attr = if icon_w + title_w + 2 < cap_budget {
        attr_candidates
            .into_iter()
            .find(|a| icon_w + title_w + 2 + text::width(a) <= cap_budget)
    } else {
        None
    };
    if !icon.is_empty() {
        label.decorate(icon, Role::Muted);
    }
    if let Some(attr) = chosen_attr {
        label.content.extend(
            text::glyphs(&[text::Span::new(title_text)], false)
                .into_iter()
                .map(key_glyph),
        );
        let gap = cap_budget.saturating_sub(icon_w + title_w + text::width(&attr));
        if gap > 0 {
            label.decorate(" ".repeat(gap), Role::Guide);
        }
        label.decorate(attr, Role::Muted);
    } else {
        let fitted = text::clip(title_text, cap_budget.saturating_sub(icon_w));
        label.content.extend(
            text::glyphs(&[text::Span::new(fitted)], false)
                .into_iter()
                .map(key_glyph),
        );
    }
    layout.lines.push(label);

    if total_rows == 0 {
        // Header-only tables still show their values.
        for header in &headers {
            for part in text::wrap(header, limit) {
                let mut line = card_line(ctx, table, 0, false);
                line.content.extend_from_slice(&header[part]);
                layout.lines.push(line);
            }
        }
        return Ok(());
    }

    let push_gap = |layout: &mut Layout, row: usize| {
        let mut gap = ctx.line(false);
        gap.source = table.sources.get(row).copied().unwrap_or(ctx.source);
        gap.surface = None;
        if gap.prefix.is_empty() {
            gap.width = 0;
        }
        layout.lines.push(gap);
    };
    let multiline = |cell: &[Glyph]| cell.iter().any(|g| g.text.contains(['\n', '\r']));
    let multiline_headers: Vec<_> = headers.iter().map(|header| multiline(header)).collect();
    for (row, values) in table.rows.iter().enumerate().skip(1) {
        let values = row_glyphs(values);
        let multiline_values: Vec<_> = values.iter().map(|value| multiline(value)).collect();
        if row > 1 {
            push_gap(layout, row);
        }
        // Swiss top accent rule (Direction 1): short accent bar + crisp hairline, zero outer box.
        let mut top = card_line(ctx, table, row, false);
        top.surface = None;
        let accent = 3.min(limit);
        top.decorate(
            layout.icons.box_chars.heavy_horizontal.repeat(accent),
            Role::Link,
        );
        if limit > accent {
            top.decorate(
                layout.icons.box_chars.horizontal.repeat(limit - accent),
                Role::Rule,
            );
        }
        layout.lines.push(top);

        // Card title line on floating card surface (Rule -> Card, Bands -> CodeHeader).
        let counter = if inner >= 24 {
            format!("{row} / {total_rows}")
        } else {
            format!("{row}/{total_rows}")
        };
        let counter_w = text::width(&counter);
        let identity = (headers.len() >= 2)
            .then(|| values.first())
            .flatten()
            .filter(|value| {
                let length: usize = value.iter().map(|g| g.width()).sum();
                !multiline(value) && length > 0 && length <= 36 && length + counter_w + 2 <= inner
            });
        let mut head = card_line(ctx, table, row, false);
        head.surface = Some(match style {
            CardStyle::Rule => Surface::Card,
            CardStyle::Bands => Surface::CodeHeader,
        });
        if pad > 0 {
            head.decorate(" ".repeat(pad), Role::Guide);
        }
        let title_w = if let Some(identity) = identity {
            head.content.extend(identity.iter().cloned().map(key_glyph));
            identity.iter().map(|g| g.width()).sum::<usize>()
        } else {
            let fallback = format!("Record {row}");
            head.content.extend(
                text::glyphs(&[text::Span::new(&fallback)], false)
                    .into_iter()
                    .map(key_glyph),
            );
            text::width(&fallback)
        };
        if inner >= title_w + counter_w + 1 {
            head.decorate(" ".repeat(inner - title_w - counter_w), Role::Guide);
            head.decorate(&counter, Role::Muted);
        }
        layout.lines.push(head);

        if style == CardStyle::Rule {
            let mut div = card_line(ctx, table, row, false);
            div.surface = Some(Surface::Card);
            if pad > 0 {
                div.decorate(" ".repeat(pad), Role::Guide);
            }
            div.decorate(layout.icons.box_chars.horizontal.repeat(inner), Role::Rule);
            layout.lines.push(div);
        }

        // Plan 5 adaptive body: compact inline for short 1-line fields, full-width stacked for long prose.
        let field_cols: Vec<usize> = (usize::from(identity.is_some())..values.len()).collect();
        let val_widths: Vec<usize> = values
            .iter()
            .map(|v| v.iter().map(|g| g.width()).sum())
            .collect();
        let max_key_cap = ((inner * 2) / 5).min(24);
        let inline_key_w = field_cols
            .iter()
            .copied()
            .filter(|&c| {
                inner >= 30
                    && !multiline_headers[c]
                    && !multiline_values[c]
                    && widths[c] <= max_key_cap
                    && widths[c] + 2 + val_widths[c] <= inner
            })
            .map(|c| widths[c])
            .max()
            .unwrap_or(0);
        let fits_inline = |c: usize| {
            inner >= 30
                && !multiline_headers[c]
                && !multiline_values[c]
                && inline_key_w > 0
                && widths[c] <= inline_key_w
                && inline_key_w + 2 + val_widths[c] <= inner
        };
        let long_count = field_cols.iter().filter(|&&c| !fits_inline(c)).count();
        let uniform_stack = field_cols.len() >= 3 && long_count * 2 >= field_cols.len();

        let mut prev_stacked = false;
        for (fi, &col) in field_cols.iter().enumerate() {
            let header = &headers[col];
            let value = &values[col];
            let stacked = uniform_stack || !fits_inline(col);
            let field_surface = Some(match style {
                CardStyle::Rule => Surface::Card,
                CardStyle::Bands => {
                    if fi % 2 == 0 {
                        Surface::CardAlt
                    } else {
                        Surface::CardBand
                    }
                }
            });
            if style == CardStyle::Rule && fi > 0 && (prev_stacked || stacked) {
                let mut sep = card_line(ctx, table, row, false);
                sep.surface = Some(Surface::Card);
                if pad > 0 {
                    sep.decorate(" ".repeat(pad), Role::Guide);
                }
                sep.decorate(
                    layout.icons.box_chars.dotted_horizontal.repeat(inner),
                    Role::Rule,
                );
                layout.lines.push(sep);
            }
            if stacked {
                for part in text::wrap(header, inner) {
                    let mut line = card_line(ctx, table, row, false);
                    line.surface = field_surface;
                    if pad > 0 {
                        line.decorate(" ".repeat(pad), Role::Guide);
                    }
                    line.content
                        .extend(header[part].iter().cloned().map(key_glyph));
                    layout.lines.push(line);
                }
                let rail = inner >= 10;
                let body_w = if rail {
                    inner.saturating_sub(2).max(1)
                } else {
                    inner
                };
                for part in text::wrap(value, body_w) {
                    let mut line = card_line(ctx, table, row, false);
                    line.surface = field_surface;
                    if pad > 0 {
                        line.decorate(" ".repeat(pad), Role::Guide);
                    }
                    if rail {
                        line.decorate(format!("{} ", layout.icons.box_chars.vertical), Role::Rule);
                    }
                    line.content.extend_from_slice(&value[part]);
                    layout.lines.push(line);
                }
            } else {
                let mut line = card_line(ctx, table, row, false);
                line.surface = field_surface;
                if pad > 0 {
                    line.decorate(" ".repeat(pad), Role::Guide);
                }
                line.content.extend(header.iter().cloned().map(key_glyph));
                line.decorate(
                    " ".repeat((inline_key_w + 2).saturating_sub(widths[col]).max(2)),
                    Role::Guide,
                );
                line.content.extend_from_slice(value);
                layout.lines.push(line);
            }
            prev_stacked = stacked;
        }
        layout.flush_rows()?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CopyFormat {
    Markdown,
    Tsv,
    Csv,
}

pub fn copy(table: &Table, rows: impl IntoIterator<Item = usize>, tsv: bool) -> String {
    copy_as(
        table,
        rows,
        if tsv {
            CopyFormat::Tsv
        } else {
            CopyFormat::Markdown
        },
    )
}

fn csv_cell(plain: String) -> String {
    if plain.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", plain.replace('"', "\"\""))
    } else {
        plain
    }
}

pub fn copy_as(table: &Table, rows: impl IntoIterator<Item = usize>, format: CopyFormat) -> String {
    use std::collections::BTreeSet;
    let rows: BTreeSet<_> = rows.into_iter().collect();
    let mut output = Vec::new();
    for index in std::iter::once(0).chain(rows.into_iter().filter(|&row| row != 0)) {
        let Some(row) = table.rows.get(index) else {
            continue;
        };
        let cells: Vec<_> = row
            .iter()
            .enumerate()
            .map(|(column, cell)| {
                let plain = || text::plain(cell);
                match format {
                    CopyFormat::Tsv => plain().replace(['\t', '\r', '\n'], " "),
                    CopyFormat::Csv => csv_cell(plain()),
                    CopyFormat::Markdown => table
                        .markdown
                        .get(index)
                        .and_then(|row| row.get(column))
                        .filter(|raw| !raw.is_empty())
                        .cloned()
                        .unwrap_or_else(|| {
                            plain()
                                .replace('\\', "\\\\")
                                .replace('|', "\\|")
                                .replace('\n', "<br>")
                        }),
                }
            })
            .collect();
        match format {
            CopyFormat::Tsv => output.push(cells.join("\t")),
            CopyFormat::Csv => output.push(cells.join(",")),
            CopyFormat::Markdown => {
                output.push(format!("| {} |", cells.join(" | ")));
                if index == 0 {
                    let separators: Vec<_> = table
                        .aligns
                        .iter()
                        .map(|a| match a {
                            TableAlignment::None => "---",
                            TableAlignment::Left => ":---",
                            TableAlignment::Center => ":---:",
                            TableAlignment::Right => "---:",
                        })
                        .collect();
                    output.push(format!("| {} |", separators.join(" | ")));
                }
            }
        }
    }
    output.join("\n")
}
