use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::{
    layout::{Cursor, Line, Selection},
    text::{self, Glyph},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotionKind {
    Exclusive,
    Inclusive,
    Linewise,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharSearch {
    pub ch: char,
    pub forward: bool,
    pub till: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CharClass {
    Space,
    Word,
    Cjk,
    Punct,
}

fn first_char(glyph: &Glyph) -> char {
    glyph
        .text
        .graphemes(true)
        .next()
        .and_then(|g| g.chars().next())
        .unwrap_or(' ')
}

fn classify(glyph: &Glyph, big_word: bool) -> CharClass {
    let ch = first_char(glyph);
    if ch.is_whitespace() || glyph.copy.is_none() {
        CharClass::Space
    } else if big_word {
        CharClass::Word
    } else if text::cjk(ch) {
        CharClass::Cjk
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    col: usize,
    width: usize,
    ch: char,
    class: CharClass,
    real: bool,
}

fn cells(line: &Line, big_word: bool) -> Vec<Cell> {
    let mut out = Vec::with_capacity(line.content.len());
    let mut col = 0;
    for glyph in &line.content {
        if glyph.width() > 0 {
            out.push(Cell {
                col,
                width: glyph.width(),
                ch: first_char(glyph),
                class: classify(glyph, big_word),
                real: glyph.copy.is_some(),
            });
            col += glyph.width();
        }
    }
    out
}

fn cell_index(cells: &[Cell], col: usize) -> Option<usize> {
    if cells.is_empty() {
        return None;
    }
    let idx = cells.partition_point(|cell| cell.col + cell.width <= col);
    Some(idx.min(cells.len() - 1))
}

fn same_run(a: CharClass, b: CharClass) -> bool {
    match (a, b) {
        (CharClass::Space, CharClass::Space) => true,
        (CharClass::Word, CharClass::Word) => true,
        (CharClass::Punct, CharClass::Punct) => true,
        // Each CJK character is its own word boundary for small-word motions,
        // while big-word motions merge all non-space characters into CharClass::Word.
        (CharClass::Cjk, CharClass::Cjk) => false,
        _ => false,
    }
}

fn word_ranges(line: &Line, big_word: bool) -> Vec<Range<usize>> {
    let items = cells(line, big_word);
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        if !items[i].real || items[i].class == CharClass::Space {
            i += 1;
            continue;
        }
        let start = i;
        let class = items[i].class;
        i += 1;
        while i < items.len() && items[i].real && same_run(class, items[i].class) {
            i += 1;
        }
        out.push(start..i);
    }
    out
}

pub fn first_non_blank(line: &Line) -> usize {
    let items = cells(line, false);
    items
        .iter()
        .find(|cell| cell.real && !cell.ch.is_whitespace())
        .or_else(|| items.iter().find(|cell| !cell.ch.is_whitespace()))
        .map_or(0, |cell| cell.col)
}

pub fn last_non_blank(line: &Line) -> usize {
    let items = cells(line, false);
    items
        .iter()
        .rfind(|cell| cell.real && !cell.ch.is_whitespace())
        .or_else(|| items.iter().rfind(|cell| !cell.ch.is_whitespace()))
        .map_or(0, |cell| cell.col)
}

pub fn line_end(line: &Line) -> usize {
    cells(line, false).last().map_or(0, |cell| cell.col)
}

pub fn step_word_forward(
    lines: &[Line],
    cursor: Cursor,
    big_word: bool,
    for_operator: bool,
) -> Cursor {
    if lines.is_empty() {
        return cursor;
    }
    let row = cursor.row.min(lines.len() - 1);
    let items = cells(&lines[row], big_word);
    let ranges = word_ranges(&lines[row], big_word);
    if let Some(next) = ranges
        .iter()
        .find(|range| items[range.start].col > cursor.col)
    {
        return Cursor {
            row,
            col: items[next.start].col,
        };
    }
    if for_operator {
        // Vim special case (motion.txt): `yw`/`yW` on the last word of a line ends at EOL
        // rather than pulling in the first word of the following line.
        return Cursor {
            row,
            col: lines[row].content_width(),
        };
    }
    for next_row in row + 1..lines.len() {
        let items = cells(&lines[next_row], big_word);
        let ranges = word_ranges(&lines[next_row], big_word);
        if let Some(first) = ranges.first() {
            return Cursor {
                row: next_row,
                col: items[first.start].col,
            };
        }
    }
    Cursor {
        row,
        col: line_end(&lines[row]),
    }
}

pub fn step_word_backward(lines: &[Line], cursor: Cursor, big_word: bool) -> Cursor {
    if lines.is_empty() {
        return cursor;
    }
    let row = cursor.row.min(lines.len() - 1);
    let items = cells(&lines[row], big_word);
    let ranges = word_ranges(&lines[row], big_word);
    if let Some(prev) = ranges
        .iter()
        .rfind(|range| items[range.start].col < cursor.col)
    {
        return Cursor {
            row,
            col: items[prev.start].col,
        };
    }
    for prev_row in (0..row).rev() {
        let items = cells(&lines[prev_row], big_word);
        let ranges = word_ranges(&lines[prev_row], big_word);
        if let Some(last) = ranges.last() {
            return Cursor {
                row: prev_row,
                col: items[last.start].col,
            };
        }
    }
    Cursor { row: 0, col: 0 }
}

pub fn step_word_end_forward(lines: &[Line], cursor: Cursor, big_word: bool) -> Cursor {
    if lines.is_empty() {
        return cursor;
    }
    let row = cursor.row.min(lines.len() - 1);
    let items = cells(&lines[row], big_word);
    let ranges = word_ranges(&lines[row], big_word);
    if let Some(target) = ranges
        .iter()
        .find(|range| items[range.end - 1].col > cursor.col)
    {
        return Cursor {
            row,
            col: items[target.end - 1].col,
        };
    }
    for next_row in row + 1..lines.len() {
        let items = cells(&lines[next_row], big_word);
        let ranges = word_ranges(&lines[next_row], big_word);
        if let Some(first) = ranges.first() {
            return Cursor {
                row: next_row,
                col: items[first.end - 1].col,
            };
        }
    }
    Cursor {
        row,
        col: line_end(&lines[row]),
    }
}

pub fn step_word_end_backward(lines: &[Line], cursor: Cursor, big_word: bool) -> Cursor {
    if lines.is_empty() {
        return cursor;
    }
    let row = cursor.row.min(lines.len() - 1);
    let items = cells(&lines[row], big_word);
    let ranges = word_ranges(&lines[row], big_word);
    if let Some(prev) = ranges
        .iter()
        .rfind(|range| items[range.end - 1].col < cursor.col)
    {
        return Cursor {
            row,
            col: items[prev.end - 1].col,
        };
    }
    for prev_row in (0..row).rev() {
        let items = cells(&lines[prev_row], big_word);
        let ranges = word_ranges(&lines[prev_row], big_word);
        if let Some(last) = ranges.last() {
            return Cursor {
                row: prev_row,
                col: items[last.end - 1].col,
            };
        }
    }
    Cursor { row: 0, col: 0 }
}

pub fn find_char(
    line: &Line,
    col: usize,
    search: CharSearch,
    count: usize,
) -> Option<usize> {
    let items = cells(line, false);
    let current = cell_index(&items, col)?;
    let count = count.max(1);
    if search.forward {
        let mut seen = 0;
        for idx in current + 1..items.len() {
            if items[idx].ch == search.ch {
                seen += 1;
                if seen == count {
                    let target = if search.till {
                        idx.saturating_sub(1)
                    } else {
                        idx
                    };
                    return (items[target].col >= col).then_some(items[target].col);
                }
            }
        }
    } else {
        let mut seen = 0;
        for idx in (0..current).rev() {
            if items[idx].ch == search.ch {
                seen += 1;
                if seen == count {
                    let target = if search.till {
                        (idx + 1).min(items.len() - 1)
                    } else {
                        idx
                    };
                    return (items[target].col <= col).then_some(items[target].col);
                }
            }
        }
    }
    None
}

const PAIRS: [(char, char); 9] = [
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('<', '>'),
    ('（', '）'),
    ('【', '】'),
    ('「', '」'),
    ('『', '』'),
    ('《', '》'),
];

pub fn matching_bracket(lines: &[Line], cursor: Cursor) -> Option<Cursor> {
    let row = cursor.row.min(lines.len().saturating_sub(1));
    let items = cells(lines.get(row)?, false);
    let idx = cell_index(&items, cursor.col)?;
    let start_idx = (idx..items.len()).find(|&i| {
        PAIRS
            .iter()
            .any(|&(open, close)| items[i].ch == open || items[i].ch == close)
    })?;
    let ch = items[start_idx].ch;
    let &(open, close) = PAIRS.iter().find(|&&(o, c)| o == ch || c == ch)?;
    let forward = ch == open;
    let mut depth = 0_usize;
    if forward {
        for (r, line) in lines.iter().enumerate().skip(row) {
            let row_cells = cells(line, false);
            let begin = if r == row { start_idx } else { 0 };
            for cell in &row_cells[begin..] {
                if cell.ch == open {
                    depth += 1;
                } else if cell.ch == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some(Cursor {
                            row: r,
                            col: cell.col,
                        });
                    }
                }
            }
        }
    } else {
        for r in (0..=row).rev() {
            let row_cells = cells(&lines[r], false);
            let end = if r == row {
                start_idx + 1
            } else {
                row_cells.len()
            };
            for cell in row_cells[..end].iter().rev() {
                if cell.ch == close {
                    depth += 1;
                } else if cell.ch == open {
                    depth -= 1;
                    if depth == 0 {
                        return Some(Cursor {
                            row: r,
                            col: cell.col,
                        });
                    }
                }
            }
        }
    }
    None
}

pub fn prev_cell_col(line: &Line, col: usize) -> Option<usize> {
    let items = cells(line, false);
    items
        .iter()
        .rfind(|cell| cell.col < col)
        .map(|cell| cell.col)
}

pub fn selection_for_motion(
    lines: &[Line],
    start: Cursor,
    end: Cursor,
    kind: MotionKind,
) -> Option<Selection> {
    if lines.is_empty() {
        return None;
    }
    match kind {
        MotionKind::Linewise => Some(Selection {
            anchor: Cursor {
                row: start.row.min(end.row),
                col: 0,
            },
            end: Cursor {
                row: start.row.max(end.row),
                col: 0,
            },
            linewise: true,
        }),
        MotionKind::Inclusive => Some(Selection {
            anchor: start,
            end,
            linewise: false,
        }),
        MotionKind::Exclusive => {
            if start == end {
                return None;
            }
            let (first, second) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            if second.col > 0 {
                let line = &lines[second.row];
                let end_col = prev_cell_col(line, second.col).unwrap_or(0);
                Some(Selection {
                    anchor: first,
                    end: Cursor {
                        row: second.row,
                        col: end_col,
                    },
                    linewise: false,
                })
            } else if second.row > first.row {
                let prev_row = second.row - 1;
                let end_col = line_end(&lines[prev_row]);
                Some(Selection {
                    anchor: first,
                    end: Cursor {
                        row: prev_row,
                        col: end_col,
                    },
                    linewise: false,
                })
            } else {
                None
            }
        }
    }
}

pub fn text_object(
    lines: &[Line],
    cursor: Cursor,
    around: bool,
    object: &str,
    count: usize,
) -> Option<Selection> {
    if lines.is_empty() {
        return None;
    }
    let row = cursor.row.min(lines.len() - 1);
    let count = count.max(1);
    match object {
        "w" | "W" => word_object(&lines[row], row, cursor.col, object == "W", around, count),
        "p" => paragraph_object(lines, row, around, count),
        "l" => line_object(lines, row, around),
        "\"" | "'" | "`" => quote_object(&lines[row], row, cursor.col, object.chars().next()?, around),
        "(" | ")" | "b" => pair_object(lines, cursor, ('(', ')'), around, count),
        "[" | "]" => pair_object(lines, cursor, ('[', ']'), around, count),
        "{" | "}" | "B" => pair_object(lines, cursor, ('{', '}'), around, count),
        "<" | ">" => pair_object(lines, cursor, ('<', '>'), around, count),
        "（" | "）" => pair_object(lines, cursor, ('（', '）'), around, count),
        "【" | "】" => pair_object(lines, cursor, ('【', '】'), around, count),
        "「" | "」" => pair_object(lines, cursor, ('「', '」'), around, count),
        "『" | "』" => pair_object(lines, cursor, ('『', '』'), around, count),
        "《" | "》" => pair_object(lines, cursor, ('《', '》'), around, count),
        _ => None,
    }
}

fn word_object(
    line: &Line,
    row: usize,
    col: usize,
    big_word: bool,
    around: bool,
    count: usize,
) -> Option<Selection> {
    let items = cells(line, big_word);
    let idx = cell_index(&items, col)?;
    let class = items[idx].class;
    let mut start = idx;
    while start > 0 && same_run(class, items[start - 1].class) && items[start - 1].real == items[idx].real
    {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < items.len() && same_run(class, items[end].class) && items[end].real == items[idx].real {
        end += 1;
    }
    // Extend for count > 1 across subsequent words/spaces
    for _ in 1..count {
        if end >= items.len() {
            break;
        }
        let next_class = items[end].class;
        end += 1;
        while end < items.len() && same_run(next_class, items[end].class) {
            end += 1;
        }
    }
    if around && class != CharClass::Space {
        let trailing = (end..items.len())
            .take_while(|&i| items[i].class == CharClass::Space)
            .count();
        if trailing > 0 {
            end += trailing;
        } else {
            let leading = (0..start)
                .rev()
                .take_while(|&i| items[i].class == CharClass::Space)
                .count();
            start -= leading;
        }
    }
    Some(Selection {
        anchor: Cursor {
            row,
            col: items[start].col,
        },
        end: Cursor {
            row,
            col: items[end - 1].col,
        },
        linewise: false,
    })
}

fn paragraph_object(lines: &[Line], row: usize, around: bool, count: usize) -> Option<Selection> {
    let is_blank = |i: usize| lines[i].block.is_none() || lines[i].content.is_empty();
    let target_blank = is_blank(row);
    let mut start = row;
    while start > 0 && is_blank(start - 1) == target_blank {
        start -= 1;
    }
    let mut end = row;
    while end + 1 < lines.len() && is_blank(end + 1) == target_blank {
        end += 1;
    }
    for _ in 1..count {
        if end + 1 >= lines.len() {
            break;
        }
        let next_blank = is_blank(end + 1);
        while end + 1 < lines.len() && is_blank(end + 1) == next_blank {
            end += 1;
        }
    }
    if around && !target_blank {
        if end + 1 < lines.len() && is_blank(end + 1) {
            while end + 1 < lines.len() && is_blank(end + 1) {
                end += 1;
            }
        } else if start > 0 && is_blank(start - 1) {
            while start > 0 && is_blank(start - 1) {
                start -= 1;
            }
        }
    }
    Some(Selection {
        anchor: Cursor { row: start, col: 0 },
        end: Cursor { row: end, col: 0 },
        linewise: true,
    })
}

fn line_object(lines: &[Line], row: usize, around: bool) -> Option<Selection> {
    if around {
        return Some(Selection {
            anchor: Cursor { row: 0, col: 0 },
            end: Cursor {
                row: lines.len().saturating_sub(1),
                col: 0,
            },
            linewise: true,
        });
    }
    let items = cells(&lines[row], false);
    let first = items.iter().find(|c| c.real && !c.ch.is_whitespace())?;
    let last = items.iter().rfind(|c| c.real && !c.ch.is_whitespace())?;
    Some(Selection {
        anchor: Cursor {
            row,
            col: first.col,
        },
        end: Cursor { row, col: last.col },
        linewise: false,
    })
}

fn quote_object(
    line: &Line,
    row: usize,
    col: usize,
    quote: char,
    around: bool,
) -> Option<Selection> {
    let items = cells(line, false);
    let idx = cell_index(&items, col)?;
    let positions: Vec<usize> = items
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (c.ch == quote).then_some(i))
        .collect();
    if positions.len() < 2 {
        return None;
    }
    // Pair quotes from left to right (Vim motion.txt:692-694)
    let mut chosen = None;
    for pair in positions.chunks_exact(2) {
        let (a, b) = (pair[0], pair[1]);
        if idx >= a && idx <= b {
            chosen = Some((a, b));
            break;
        }
        if a > idx && chosen.is_none() {
            chosen = Some((a, b));
            break;
        }
    }
    let (a, b) = chosen?;
    let (start, end) = if around {
        (a, b)
    } else if a + 1 < b {
        (a + 1, b - 1)
    } else {
        return None;
    };
    Some(Selection {
        anchor: Cursor {
            row,
            col: items[start].col,
        },
        end: Cursor {
            row,
            col: items[end].col,
        },
        linewise: false,
    })
}

fn pair_object(
    lines: &[Line],
    cursor: Cursor,
    (open, close): (char, char),
    around: bool,
    count: usize,
) -> Option<Selection> {
    let row = cursor.row.min(lines.len() - 1);
    let mut flat: Vec<(usize, usize, char)> = Vec::new();
    let mut cursor_pos = 0;
    let mut found_cursor = false;
    for (r, line) in lines.iter().enumerate() {
        for cell in cells(line, false) {
            if r == row && !found_cursor && cell.col >= cursor.col {
                cursor_pos = flat.len();
                found_cursor = true;
            }
            flat.push((r, cell.col, cell.ch));
        }
        if r == row && !found_cursor {
            cursor_pos = flat.len().saturating_sub(1);
            found_cursor = true;
        }
    }
    if flat.is_empty() {
        return None;
    }
    // Find enclosing [count] unmatched open backward from cursor (or next open on current line)
    let mut start = None;
    let mut depth = 0_usize;
    let mut needed = count;
    for i in (0..=cursor_pos).rev() {
        let ch = flat[i].2;
        if ch == close && i != cursor_pos {
            depth += 1;
        } else if ch == open {
            if depth == 0 {
                needed -= 1;
                if needed == 0 {
                    start = Some(i);
                    break;
                }
            } else {
                depth -= 1;
            }
        }
    }
    if start.is_none() {
        // Fallback: first open on the same line after cursor (Vim `ib` behavior)
        start = (cursor_pos..flat.len()).find(|&i| flat[i].0 == row && flat[i].2 == open);
    }
    let open_idx = start?;
    let mut depth = 0_usize;
    let mut close_idx = None;
    for (i, &(_, _, ch)) in flat.iter().enumerate().skip(open_idx) {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                close_idx = Some(i);
                break;
            }
        }
    }
    let close_idx = close_idx?;
    let (a, b) = if around {
        (open_idx, close_idx)
    } else if open_idx + 1 < close_idx {
        (open_idx + 1, close_idx - 1)
    } else {
        return None;
    };
    Some(Selection {
        anchor: Cursor {
            row: flat[a].0,
            col: flat[a].1,
        },
        end: Cursor {
            row: flat[b].0,
            col: flat[b].1,
        },
        linewise: false,
    })
}
