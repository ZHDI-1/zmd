use super::{Layout, Line, LineContext};
use crate::{
    config::{Separators, TableStyle},
    document::{Table, TableAlignment},
    text::{self, Glyph},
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
    minimum: usize,
}

fn numeric(value: &str) -> bool {
    let value = value
        .trim()
        .trim_matches(['(', ')', '$', '¥', '￥', '€', '£', '%', '~', '≈']);
    value.chars().any(|ch| ch.is_ascii_digit())
        && value
            .chars()
            .all(|ch| ch.is_ascii_digit() || "−-+.,/_: eE×".contains(ch))
}

fn analyze(table: &Table, glyphs: &[Vec<Vec<Glyph>>]) -> Vec<Column> {
    (0..table.aligns.len())
        .map(|col| {
            let mut natural = 1;
            let mut token = 1;
            let mut values = 0;
            let mut numbers = 0;
            for (row, cells) in glyphs.iter().enumerate() {
                let Some(glyphs) = cells.get(col) else {
                    continue;
                };
                let value: String = glyphs.iter().map(|g| g.text.as_str()).collect();
                natural = natural.max(glyphs.iter().map(|g| g.width).sum());
                let mut word = 0;
                for g in glyphs {
                    let c = g.text.chars().next().unwrap_or(' ');
                    if c.is_whitespace() || text::cjk(c) || "/?&=_-.".contains(c) {
                        token = token.max(word).max(g.width);
                        word = 0;
                    } else {
                        word += g.width;
                    }
                }
                token = token.max(word);
                if row > 0 && !value.trim().is_empty() {
                    values += 1;
                    numbers += usize::from(numeric(&value));
                }
            }
            let class = if values > 0 && numbers * 5 >= values * 4 {
                Class::Numeric
            } else if natural <= 12 {
                Class::Compact
            } else if token > 18 {
                Class::TokenHeavy
            } else {
                Class::Narrative
            };
            let minimum = match class {
                Class::Numeric | Class::Compact => natural,
                Class::Narrative => token.clamp(4, 14).min(natural),
                Class::TokenHeavy => token.clamp(6, 14).min(natural),
            };
            Column {
                class,
                natural,
                minimum,
            }
        })
        .collect()
}

fn squeeze(columns: &[Column], budget: usize, force_grid: bool) -> Option<Vec<usize>> {
    let mut widths: Vec<_> = columns.iter().map(|c| c.natural).collect();
    let mut deficit = widths.iter().sum::<usize>().saturating_sub(budget);
    for class in [Class::TokenHeavy, Class::Narrative] {
        if deficit == 0 {
            break;
        }
        let available: usize = columns
            .iter()
            .filter(|c| c.class == class)
            .map(|c| c.natural - c.minimum)
            .sum();
        let target = deficit.min(available);
        let reduction = |cap: usize| {
            columns
                .iter()
                .filter(|c| c.class == class)
                .map(|c| c.natural - cap.clamp(c.minimum, c.natural))
                .sum::<usize>()
        };
        let mut low = 0;
        let mut high = columns.iter().map(|c| c.natural).max().unwrap_or(0);
        while low < high {
            let mid = (low + high) / 2;
            if reduction(mid) > target {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let mut remaining = target - reduction(low);
        for (width, column) in widths.iter_mut().zip(columns) {
            if column.class == class {
                *width = low.clamp(column.minimum, column.natural);
                if remaining != 0 && *width == low && *width > column.minimum {
                    *width -= 1;
                    remaining -= 1;
                }
            }
        }
        deficit -= target - remaining;
    }
    // Forced grid retains the protected widths and pans when the pane cannot contain them.
    (deficit == 0 || force_grid).then_some(widths)
}

pub(super) fn render(
    layout: &mut Layout,
    ctx: &LineContext,
    table: &Table,
    mode: TableStyle,
    zoom: bool,
) {
    if table.aligns.is_empty() || table.rows.is_empty() {
        return;
    }
    let glyphs: Vec<Vec<Vec<Glyph>>> = table
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| text::glyphs(cell, layout.options.config.pangu))
                .collect()
        })
        .collect();
    let columns = analyze(table, &glyphs);
    let natural = columns.iter().map(|c| c.natural).sum::<usize>() + columns.len() * 3 + 1;
    let max_width = if zoom {
        natural.max(ctx.limit())
    } else {
        ctx.limit()
    };
    let content = max_width.saturating_sub(columns.len() * 3 + 1);
    let widths = squeeze(&columns, content, mode == TableStyle::Grid || zoom);
    if mode == TableStyle::Cards && !zoom {
        cards(layout, ctx, table, &glyphs);
        return;
    }
    if let Some(widths) = widths {
        let wrapped: Vec<_> = glyphs
            .iter()
            .map(|cells| {
                cells
                    .iter()
                    .zip(&widths)
                    .map(|(glyphs, &limit)| text::wrap(glyphs, limit))
                    .collect::<Vec<_>>()
            })
            .collect();
        let overflow = wrapped.iter().zip(&glyphs).any(|(row, cells)| {
            row.iter()
                .zip(cells)
                .zip(&widths)
                .any(|((segments, cell), &limit)| {
                    segments.iter().any(|range| {
                        cell[range.clone()].iter().map(|g| g.width).sum::<usize>() > limit
                    })
                })
        });
        let tall = wrapped
            .iter()
            .skip(1)
            .filter(|cells| cells.iter().any(|lines| lines.len() >= 5))
            .count();
        let excessive_wrap = tall > 0 && tall * 3 >= table.rows.len().saturating_sub(1);
        if zoom || mode == TableStyle::Grid || (!overflow && !excessive_wrap) {
            grid(layout, ctx, table, &glyphs, &widths, &wrapped);
            return;
        }
    }
    cards(layout, ctx, table, &glyphs);
}

fn row_line(ctx: &LineContext, table: &Table, index: usize) -> Line {
    let mut line = ctx.line(true);
    line.source = table.sources.get(index).copied().unwrap_or(ctx.source);
    line.copy = super::CopyLine::Table {
        id: ctx.block,
        row: index,
    };
    line
}

fn rule(
    left: char,
    mid: char,
    right: char,
    fill: char,
    widths: &[usize],
    aligns: Option<&[TableAlignment]>,
) -> String {
    let mut output = left.to_string();
    for (i, &cell) in widths.iter().enumerate() {
        if i > 0 {
            output.push(mid);
        }
        let length = cell + 2;
        let mut bar = vec![fill; length];
        if let Some(aligns) = aligns {
            match aligns[i] {
                TableAlignment::Left => bar[0] = '━',
                TableAlignment::Right => bar[length - 1] = '━',
                TableAlignment::Center => {
                    bar[0] = '━';
                    bar[length - 1] = '━';
                }
                TableAlignment::None => (),
            }
        }
        output.extend(bar);
    }
    output.push(right);
    output
}

fn grid(
    layout: &mut Layout,
    ctx: &LineContext,
    table: &Table,
    glyphs: &[Vec<Vec<Glyph>>],
    widths: &[usize],
    wrapped: &[Vec<Vec<std::ops::Range<usize>>>],
) {
    let border = |first, mid, last, fill, header: bool, index| {
        let mut line = ctx.line(true);
        line.source = table.sources.get(index).copied().unwrap_or(ctx.source);
        line.decorate(
            rule(
                first,
                mid,
                last,
                fill,
                widths,
                header.then_some(&table.aligns[..]),
            ),
            Role::Rule,
        );
        line
    };
    layout.lines.push(border('┌', '┬', '┐', '─', false, 0));
    let multiline = wrapped
        .iter()
        .any(|row| row.iter().any(|segments| segments.len() > 1));
    for (row, segments) in wrapped.iter().enumerate() {
        let height = segments.iter().map(Vec::len).max().unwrap_or(1);
        for y in 0..height {
            let mut line = row_line(ctx, table, row);
            line.surface = if row == 0 {
                Some(Surface::Header)
            } else if row % 2 == 1 && layout.options.config.zebra {
                Some(Surface::Zebra)
            } else {
                ctx.surface
            };
            line.decorate("│", Role::Rule);
            for (col, &limit) in widths.iter().enumerate() {
                let cell = segments
                    .get(col)
                    .and_then(|s| s.get(y))
                    .map_or(&[][..], |part| &glyphs[row][col][part.clone()]);
                let mut used = 0;
                let end = cell
                    .iter()
                    .take_while(|g| {
                        used += g.width;
                        used <= limit
                    })
                    .count();
                let padding = limit.saturating_sub(cell[..end].iter().map(|g| g.width).sum());
                let left = match table.aligns[col] {
                    TableAlignment::Right => padding,
                    TableAlignment::Center => padding / 2,
                    _ => 0,
                };
                line.decorate(" ".repeat(left + 1), Role::Rule);
                if row == 0 {
                    line.content
                        .extend(cell[..end].iter().cloned().map(|mut glyph| {
                            glyph.style.bold = true;
                            glyph
                        }));
                } else {
                    line.content.extend_from_slice(&cell[..end]);
                }
                line.decorate(format!("{}│", " ".repeat(padding - left + 1)), Role::Rule);
            }
            layout.lines.push(line);
        }
        if row == 0 && table.rows.len() > 1 {
            layout.lines.push(border('├', '┼', '┤', '─', true, row));
        } else if row + 1 < glyphs.len()
            && (layout.options.config.table_row_sep == Separators::Always
                || (layout.options.config.table_row_sep == Separators::Adaptive && multiline))
        {
            let fill = if layout.options.config.table_row_sep == Separators::Always {
                '─'
            } else {
                '╌'
            };
            layout.lines.push(border('├', '┼', '┤', fill, false, row));
        }
    }
    layout.lines.push(border(
        '└',
        '┴',
        '┘',
        '─',
        table.rows.len() == 1,
        table.rows.len() - 1,
    ));
}

fn card_line(ctx: &LineContext, table: &Table, index: usize) -> Line {
    Line {
        table_cards: true,
        ..row_line(ctx, table, index)
    }
}

fn cards(layout: &mut Layout, ctx: &LineContext, table: &Table, glyphs: &[Vec<Vec<Glyph>>]) {
    let limit = ctx.limit();
    let headers = &glyphs[0];
    let widths: Vec<usize> = headers
        .iter()
        .map(|header| header.iter().map(|g| g.width).sum())
        .collect();
    let header_width = widths.iter().copied().max().unwrap_or(0).min(limit / 3);
    let mut label = card_line(ctx, table, 0);
    label.decorate("▤ Table · card view", Role::Muted);
    layout.lines.push(label);
    if glyphs.len() == 1 {
        // Header-only tables still show their values.
        for header in headers {
            for part in text::wrap(header, limit) {
                let mut line = card_line(ctx, table, 0);
                line.content.extend_from_slice(&header[part]);
                layout.lines.push(line);
            }
        }
        return;
    }
    for (row, values) in glyphs.iter().enumerate().skip(1) {
        let mut label = card_line(ctx, table, row);
        label.surface = Some(Surface::Header);
        label.decorate(format!("╭─ Row {row}"), Role::Link);
        layout.lines.push(label);
        for (col, value) in values.iter().enumerate() {
            let header = &headers[col];
            let stacked = limit < 26 || widths[col] > header_width;
            let key_col = if stacked { 4 } else { header_width + 4 };
            if stacked {
                for part in text::wrap(header, limit.saturating_sub(2)) {
                    let mut line = card_line(ctx, table, row);
                    line.decorate("│ ", Role::Rule);
                    line.content
                        .extend(header[part].iter().cloned().map(|mut g| {
                            g.style.bold = true;
                            g
                        }));
                    layout.lines.push(line);
                }
            }
            for (i, part) in text::wrap(value, limit.saturating_sub(key_col))
                .into_iter()
                .enumerate()
            {
                let mut line = card_line(ctx, table, row);
                if row % 2 == 1 && layout.options.config.zebra {
                    line.surface = Some(Surface::Zebra);
                }
                line.decorate("│ ", Role::Rule);
                if i == 0 && !stacked {
                    line.content.extend(header.iter().cloned().map(|mut g| {
                        g.style.bold = true;
                        g
                    }));
                    line.decorate(
                        " ".repeat(key_col.saturating_sub(widths[col] + 2)),
                        Role::Rule,
                    );
                } else {
                    line.decorate(" ".repeat(key_col.saturating_sub(2)), Role::Rule);
                }
                line.content.extend_from_slice(&value[part]);
                layout.lines.push(line);
            }
        }
    }
}

pub fn copy(table: &Table, rows: impl IntoIterator<Item = usize>, tsv: bool) -> String {
    use std::collections::BTreeSet;
    let rows: BTreeSet<_> = rows.into_iter().collect();
    let mut output = Vec::new();
    for index in std::iter::once(0).chain(rows.into_iter().filter(|&row| row != 0)) {
        let Some(row) = table.rows.get(index) else {
            continue;
        };
        let cells: Vec<_> = row
            .iter()
            .map(|cell| {
                let plain = text::plain(cell);
                if tsv {
                    plain.replace(['\t', '\r', '\n'], " ")
                } else {
                    plain
                        .replace('\\', "\\\\")
                        .replace('|', "\\|")
                        .replace('\n', "<br>")
                }
            })
            .collect();
        if tsv {
            output.push(cells.join("\t"));
        } else {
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
    output.join("\n")
}
