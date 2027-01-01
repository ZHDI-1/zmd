//! Translate between terminal columns and persistent byte offsets. A table
//! field is an independent text buffer even when its label and value share a row.
use crate::layout::{CopyLine, Cursor, Line, table::TableField};
use crate::text::Glyph;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SourceLine(pub usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct TextByte(pub usize);

pub(super) fn capture(
    line: &Line,
    col: usize,
) -> (SourceLine, Option<TextByte>, Option<TableField>) {
    let fallback = (SourceLine(line.source), None, None);
    let mut end = 0;
    let Some((index, glyph)) = line.content.iter().enumerate().find(|(_, glyph)| {
        end += glyph.width();
        col < end
    }) else {
        return fallback;
    };
    let Some(byte) = glyph.copy_range().map(|range| range.start) else {
        return fallback;
    };
    match &line.copy {
        CopyLine::Text { .. } => {
            // A paragraph can join several Markdown source lines. The first
            // glyph of this visual row can change when the viewport changes.
            let source = if glyph.source() == 0 {
                line.source
            } else {
                glyph.source()
            };
            (SourceLine(source), Some(TextByte(byte)), None)
        }
        CopyLine::Table { cells, .. } => cells
            .iter()
            .find(|cell| cell.glyphs.contains(&index))
            .map_or(fallback, |cell| {
                (
                    SourceLine(line.source),
                    Some(TextByte(byte)),
                    Some(cell.field),
                )
            }),
        _ => fallback,
    }
}

pub(super) fn resolve(
    lines: &[Line],
    SourceLine(source): SourceLine,
    byte: Option<TextByte>,
    field: Option<TableField>,
) -> Option<Cursor> {
    let TextByte(byte) = byte?;
    let mut fallback = None;
    for (row, line) in lines.iter().enumerate() {
        let range = match (&line.copy, field) {
            (CopyLine::Text { bytes, .. }, None) if bytes.contains(&byte) => 0..line.content.len(),
            (CopyLine::Table { cells, .. }, Some(field)) if line.source == source => {
                let Some(cell) = cells.iter().find(|cell| {
                    cell.field == field || (!line.table_cards && field.column == cell.field.column)
                }) else {
                    continue;
                };
                // A repeated label is absent in grid mode. Keep the row and
                // column by landing on its value, without reusing label bytes.
                fallback.get_or_insert_with(|| Cursor {
                    row,
                    col: line.content[..cell.glyphs.start]
                        .iter()
                        .map(Glyph::width)
                        .sum(),
                });
                if field != cell.field {
                    continue;
                }
                cell.glyphs.clone()
            }
            _ => continue,
        };
        if let Some(index) = range.into_iter().find(|&index| {
            let glyph = &line.content[index];
            (line.source == source || glyph.source() == source)
                && glyph.width() > 0
                && glyph.copy_range().is_some_and(|r| r.contains(&byte))
        }) {
            let col = line.content[..index].iter().map(Glyph::width).sum();
            return Some(Cursor { row, col });
        }
    }
    fallback
}
