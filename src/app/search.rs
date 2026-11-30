use super::*;

use std::{borrow::Cow, ops::Range, sync::Arc};

use crate::{
    layout::{CopyLine, LargeHeading},
    navigation::Search,
    theme::{Role, Surface},
};

// Layout-wide logical IDs change when folds open. A block-local ordinal
// matches the same text in the full layout and the visible layout.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Unit {
    block: Option<usize>,
    logical: bool,
    ordinal: usize,
}

#[derive(Clone)]
pub(super) struct Match {
    pub(super) source: usize,
    unit: Option<Unit>,
    bytes: Range<usize>,
}

const MAX_SEARCH_HITS: usize = 50_000;

#[derive(Clone, Default)]
pub(super) struct Query {
    pub(super) input: String,
    pub(super) backward: bool,
    pub(super) index: Option<usize>,
    pub(super) hits: Arc<Vec<Match>>,
    pub(super) scrollbar_marks: Vec<bool>,
    truncated: bool,
    positions: Vec<Option<(Cursor, usize)>>,
    row_units: HashMap<usize, Unit>,
    unit_hits: HashMap<Unit, Vec<usize>>,
}

struct SearchRow<'a> {
    unit: Unit,
    line: &'a Line,
    text: Cow<'a, str>,
    // Table rows and captions construct their own search text. Prose already
    // stores its byte mapping on the line's glyphs.
    glyphs: Vec<(Range<usize>, Range<usize>, Option<usize>)>,
}

fn search_rows(lines: &[Line]) -> impl Iterator<Item = SearchRow<'_>> {
    let mut counts = HashMap::<_, usize>::new();
    let mut previous_logical = None;
    let mut previous_unit = None;
    lines.iter().map(move |line| {
        let logical = matches!(line.copy, CopyLine::Text { .. });
        let mut next_unit = || {
            let ordinal = counts.entry((line.block, logical)).or_default();
            let unit = Unit {
                block: line.block,
                logical,
                ordinal: *ordinal,
            };
            *ordinal += 1;
            unit
        };
        let unit = if let CopyLine::Text { logical, .. } = &line.copy {
            let unit = previous_logical
                .filter(|&(id, _)| id == *logical)
                .map_or_else(&mut next_unit, |(_, unit)| unit);
            previous_logical = Some((*logical, unit));
            unit
        } else if matches!(line.large, Some(LargeHeading::Second(_))) {
            previous_unit.unwrap_or_else(next_unit)
        } else {
            next_unit()
        };
        previous_unit = Some(unit);
        SearchRow::new(unit, line)
    })
}

impl<'a> SearchRow<'a> {
    fn new(unit: Unit, line: &'a Line) -> Self {
        let mut row = Self {
            unit,
            line,
            text: Cow::Borrowed(""),
            glyphs: Vec::new(),
        };
        if let CopyLine::Text { text, .. } = &line.copy {
            row.text = Cow::Borrowed(text);
        } else if !matches!(line.large, Some(LargeHeading::Second(_))) {
            let caption = matches!(line.copy, CopyLine::None)
                && matches!(
                    line.surface,
                    Some(Surface::CodeHeader | Surface::Header | Surface::Folded)
                );
            let mut gap = false;
            let mut col = 0;
            for glyph in &line.content {
                let columns = col..col + glyph.width();
                col = columns.end;
                if glyph.copy.is_none() && !(caption && glyph.style.role == Role::Link) {
                    gap = true;
                    continue;
                }
                let text = row.text.to_mut();
                if gap && !text.is_empty() {
                    text.push(' ');
                }
                gap = false;
                if caption && text.is_empty() && !glyph.text.chars().any(char::is_alphanumeric) {
                    continue;
                }
                let start = text.len();
                text.push_str(&glyph.text);
                row.glyphs
                    .push((start..text.len(), columns, glyph.spoiler()));
            }
        }
        row
    }

    fn for_each_match<T>(
        &self,
        matches: &[T],
        bytes: impl Fn(&T) -> Range<usize>,
        revealed: &HashSet<usize>,
        mut visit: impl FnMut(usize, Range<usize>, bool),
    ) {
        let ends_before = |range: &Range<usize>, start| {
            range.end <= start && (!range.is_empty() || range.end < start)
        };
        let mut start = None;
        let mut intersect = |glyph: Range<usize>, col: Range<usize>, masked| {
            let start = start.get_or_insert_with(|| {
                matches.partition_point(|hit| ends_before(&bytes(hit), glyph.start))
            });
            while matches
                .get(*start)
                .is_some_and(|hit| ends_before(&bytes(hit), glyph.start))
            {
                *start += 1;
            }
            for (offset, _) in matches[*start..]
                .iter()
                .enumerate()
                .take_while(|(_, hit)| bytes(hit).start < glyph.end)
            {
                visit(*start + offset, col.clone(), masked);
            }
        };
        if let CopyLine::Text { bytes: row, .. } = &self.line.copy {
            if matches
                .first()
                .is_none_or(|first| bytes(first).start >= row.end)
                || matches
                    .last()
                    .is_some_and(|last| ends_before(&bytes(last), row.start))
            {
                return;
            }
            let mut col = 0;
            for glyph in &self.line.content {
                let columns = col..col + glyph.width();
                col = columns.end;
                if let Some(copy) = glyph.copy_range() {
                    intersect(
                        copy,
                        columns,
                        glyph.spoiler().is_some_and(|id| !revealed.contains(&id)),
                    );
                }
            }
        } else {
            for (copy, columns, spoiler) in &self.glyphs {
                intersect(
                    copy.clone(),
                    columns.clone(),
                    spoiler.is_some_and(|id| !revealed.contains(&id)),
                );
            }
        }
    }
}

impl App {
    pub(super) fn refresh_search(&mut self) {
        self.query.index = None;
        self.query.hits = Arc::default();
        self.query.positions.clear();
        self.query.truncated = false;
        self.query.row_units.clear();
        self.query.unit_hits.clear();
        self.query.scrollbar_marks.clear();

        let raw = self.query.input.starts_with("raw:");
        let pattern = match Search::new(
            self.query
                .input
                .strip_prefix("raw:")
                .unwrap_or(&self.query.input),
        ) {
            Ok(Some(pattern)) => pattern,
            Ok(None) => return,
            Err(error) => {
                self.status = error
                    .to_string()
                    .lines()
                    .last()
                    .unwrap_or("Invalid regex")
                    .into();
                return;
            }
        };
        let isolated = matches!(self.view, View::Zoom(_) | View::Raw(_) | View::Footnote);
        let full = (!raw
            && !matches!(self.view, View::Zoom(_) | View::Raw(_))
            && self
                .doc
                .folds
                .iter()
                .enumerate()
                .any(|(id, _)| self.fold_closed(id)))
        .then(|| self.build_lines(true));
        let lines = full.as_deref().unwrap_or(&self.lines);
        let mut rows = search_rows(lines).peekable();
        let mut hits = Vec::new();
        let limit = MAX_SEARCH_HITS + 1;
        if raw {
            let visible: HashSet<_> = self.lines.iter().map(|line| line.source).collect();
            let raw_units: HashMap<_, _> = rows
                .by_ref()
                .filter_map(|row| {
                    let source = row.line.source;
                    let actual = self
                        .doc
                        .source_range(source, source)
                        .trim_end_matches(['\n', '\r']);
                    (row.text == actual).then_some((source, row.unit))
                })
                .collect();
            for (index, text) in self.doc.source.lines().enumerate() {
                let source = index + 1;
                if isolated && !visible.contains(&source) {
                    continue;
                }
                pattern.with_ranges(text, |ranges| {
                    hits.extend(ranges.take(limit - hits.len()).map(|bytes| Match {
                        source,
                        unit: raw_units.get(&source).copied(),
                        bytes,
                    }));
                });
                if hits.len() == limit {
                    break;
                }
            }
        } else {
            let mut group = Vec::new();
            let mut batch = Vec::new();
            let mut matches = Vec::new();
            while let Some(first) = rows.next() {
                let unit = first.unit;
                while let Some(row) = rows.next_if(|row| row.unit == unit) {
                    group.push(row);
                }
                pattern.with_ranges(&first.text, |ranges| {
                    while hits.len() < limit {
                        batch.extend(ranges.take((limit - hits.len()).min(512)));
                        if batch.is_empty() {
                            break;
                        }
                        matches.resize(batch.len(), (None, false));
                        for row in std::iter::once(&first).chain(&group) {
                            row.for_each_match(
                                &batch,
                                |range| range.clone(),
                                &self.revealed_spoilers,
                                |index, _, hidden| {
                                    let (source, masked) = &mut matches[index];
                                    source.get_or_insert(row.line.source);
                                    *masked |= hidden;
                                },
                            );
                        }
                        hits.extend(batch.drain(..).zip(matches.drain(..)).filter_map(
                            |(bytes, (source, masked))| {
                                Some(Match {
                                    source: source.filter(|_| !masked)?,
                                    unit: Some(unit),
                                    bytes,
                                })
                            },
                        ));
                    }
                });
                group.clear();
                if hits.len() == limit {
                    break;
                }
            }
        }
        drop(rows);
        self.query.truncated = hits.len() == limit;
        hits.truncate(MAX_SEARCH_HITS);
        self.query.hits = Arc::new(hits);
        self.update_search_scrollbar();
        self.index_visual_search();
    }

    pub(super) fn update_search_scrollbar(&mut self) {
        let visible = self.body_height();
        self.query.scrollbar_marks.clear();
        if self.query.hits.is_empty() {
            return;
        }
        self.query.scrollbar_marks.resize(visible, false);
        let total = self.doc.line_count().max(1);
        for hit in &*self.query.hits {
            let bucket = hit.source.saturating_sub(1) * visible / total;
            self.query.scrollbar_marks[bucket.min(visible - 1)] = true;
        }
    }

    pub(super) fn index_visual_search(&mut self) {
        self.query.row_units.clear();
        self.query.unit_hits.clear();
        self.query.positions = vec![None; self.query.hits.len()];
        for (index, hit) in self.query.hits.iter().enumerate() {
            if let Some(unit) = hit.unit {
                self.query.unit_hits.entry(unit).or_default().push(index);
            }
        }
        if self.query.unit_hits.is_empty() {
            return;
        }
        for (row, search) in search_rows(&self.lines).enumerate() {
            let Some(hits) = self.query.unit_hits.get(&search.unit) else {
                continue;
            };
            search.for_each_match(
                hits,
                |&index| self.query.hits[index].bytes.clone(),
                &self.revealed_spoilers,
                |offset, col, _| {
                    self.query.row_units.insert(row, search.unit);
                    let (cursor, end) = self.query.positions[hits[offset]].get_or_insert((
                        Cursor {
                            row,
                            col: col.start,
                        },
                        col.end,
                    ));
                    if cursor.row == row {
                        *end = (*end).max(col.end);
                    }
                },
            );
        }
    }

    pub(super) fn restore_search_folds(&mut self, prompt: &mut Prompt) {
        if prompt.temp_unfolded.is_empty() {
            return;
        }
        for (key, closed) in prompt.temp_unfolded.drain(..) {
            if let Some(closed) = closed {
                self.folds.0.insert(key, closed);
            } else {
                self.folds.0.remove(&key);
            }
        }
        self.rebuild();
    }

    pub(super) fn update_search(&mut self, prompt: &mut Prompt, backward: bool) {
        self.restore_search_folds(prompt);
        self.restore_place(&prompt.origin);
        self.query.input.clone_from(&prompt.input);
        self.query.backward = backward;
        self.status.clear();
        self.refresh_search();
        if self.query.hits.is_empty() {
            return;
        }
        let source = self.source_line();
        let target = if backward {
            self.query
                .hits
                .iter()
                .rposition(|hit| hit.source < source)
                .unwrap_or(self.query.hits.len() - 1)
        } else {
            self.query
                .hits
                .iter()
                .position(|hit| hit.source >= source)
                .unwrap_or(0)
        };
        self.go_match(target, Some(&mut prompt.temp_unfolded));
    }

    fn go_match(&mut self, index: usize, temporary: Option<&mut Vec<(HeadingKey, Option<bool>)>>) {
        let source = self.query.hits[index].source;
        if !matches!(self.view, View::Raw(_) | View::Zoom(_)) {
            if let Some(temporary) = temporary {
                temporary.extend(
                    self.doc
                        .folds
                        .iter()
                        .enumerate()
                        .filter(|(id, fold)| {
                            *fold.lines.start() < source
                                && fold.lines.contains(&source)
                                && self.fold_closed(*id)
                        })
                        .map(|(_, fold)| (fold.key.clone(), self.folds.0.get(&fold.key).copied())),
                );
            }
            self.unfold_to(source);
        }
        if let Some((cursor, end)) = self.query.positions[index] {
            self.cursor = cursor;
            self.curswant = Some(cursor.col);
            self.follow();
            self.reveal_columns(end);
        } else {
            self.move_to(layout::closest(&self.lines, source));
            self.curswant = Some(self.cursor.col);
        }
        self.query.index = Some(index);
        let suffix = if self.query.truncated { "+" } else { "" };
        self.status = format!("Match {} / {}{suffix}", index + 1, self.query.hits.len());
    }

    pub(super) fn reveal_column(&mut self) {
        let mut end = 0;
        for glyph in &self.active_line().content {
            end += glyph.width();
            if end > self.cursor.col {
                break;
            }
        }
        self.reveal_columns(end);
    }

    fn reveal_columns(&mut self, end: usize) {
        let line = self.active_line();
        let Some(block) = line.block else {
            return;
        };
        let prefix: usize = line.prefix.iter().map(|glyph| glyph.width()).sum();
        let width = if matches!(self.view, View::Raw(_)) {
            self.width
        } else {
            self.width_for_document()
        };
        let available = width.saturating_sub(line.x);
        let capacity = available.min(line.width).saturating_sub(prefix).max(1);
        let pan = self.pan.entry(block).or_default();
        if self.cursor.col < *pan {
            *pan = self.cursor.col;
        } else if end > *pan + capacity {
            *pan = end.saturating_sub(capacity).min(self.cursor.col);
        }
    }

    pub(super) fn search_next(&mut self, reverse: bool) {
        let count = self.query.hits.len();
        if count == 0 {
            self.status = "No search matches".into();
            return;
        }
        let backward = self.query.backward ^ reverse;
        let index = if let Some(index) = self.query.index {
            if backward {
                (index + count - 1) % count
            } else {
                (index + 1) % count
            }
        } else {
            let source = self.source_line();
            let candidate = |(i, hit): (usize, &Match)| {
                if let Some((cursor, _)) = self.query.positions[i] {
                    if backward {
                        cursor < self.cursor
                    } else {
                        cursor > self.cursor
                    }
                } else if backward {
                    hit.source < source
                } else {
                    hit.source > source
                }
            };
            let mut hits = self.query.hits.iter().enumerate();
            if backward {
                hits.rfind(|&hit| candidate(hit))
                    .map_or(count - 1, |(i, _)| i)
            } else {
                hits.find(|&hit| candidate(hit)).map_or(0, |(i, _)| i)
            }
        };
        self.go_match(index, None);
    }

    pub(super) fn word_search(&mut self, backward: bool) {
        let word = layout::word_at(self.active_line(), self.cursor.col);
        if !word.is_empty() {
            self.query.input = word;
            self.query.backward = backward;
            self.refresh_search();
            self.search_next(false);
        }
    }

    pub fn start_search(&mut self, pattern: &str) {
        self.query.input = format!("re:{pattern}");
        self.query.backward = false;
        self.refresh_search();
        if !self.query.hits.is_empty() {
            self.go_match(0, None);
        } else if self.status.is_empty() {
            self.status = "No search matches".into();
        }
    }

    pub(super) fn match_columns(&self, row: usize) -> Vec<Range<usize>> {
        let Some(&unit) = self.query.row_units.get(&row) else {
            return Vec::new();
        };
        let search = SearchRow::new(unit, &self.lines[row]);
        let mut columns: Vec<Range<usize>> = Vec::new();
        search.for_each_match(
            &self.query.unit_hits[&unit],
            |&index| self.query.hits[index].bytes.clone(),
            &self.revealed_spoilers,
            |_, col, _| {
                if let Some(last) = columns.last_mut().filter(|last| last.end >= col.start) {
                    last.end = last.end.max(col.end);
                } else {
                    columns.push(col);
                }
            },
        );
        columns
    }
}
