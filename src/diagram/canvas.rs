use crate::{
    text::{self, Span},
    theme::Role,
};
use unicode_segmentation::UnicodeSegmentation;

pub(super) type Point = (usize, usize);

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum Stroke {
    #[default]
    Solid,
    Dashed,
    Thick,
    Invisible,
}

#[derive(Clone, Default)]
pub(super) struct Cell {
    pub(super) text: String,
    pub(super) role: Role,
    pub(super) edges: u8,
    pub(super) dashed_edges: u8,
    pub(super) thick_edges: u8,
    pub(super) continuation: bool,
}

pub(super) struct Canvas {
    cols: usize,
    rows: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    pub(super) fn new(cols: usize, rows: usize, limit: usize) -> Result<Self, String> {
        if cols > limit {
            return Err(format!("too wide: need {cols} cols, pane {limit}"));
        }
        let Some(len) = cols.checked_mul(rows) else {
            return Err("diagram too large".into());
        };
        if rows > 600 || len > 500_000 {
            return Err(format!("diagram too large ({cols}×{rows})"));
        }
        Ok(Self {
            cols,
            rows,
            cells: vec![Cell::default(); len],
        })
    }

    pub(super) fn cell(&mut self, (x, y): Point) -> Option<&mut Cell> {
        if x < self.cols && y < self.rows {
            self.cells.get_mut(y * self.cols + x)
        } else {
            None
        }
    }

    pub(super) fn label(&mut self, (mut x, y): Point, label: &str, role: Role) {
        let label = text::safe(label).replace(['\n', '\r'], " ");
        for grapheme in label.graphemes(true) {
            let width = text::grapheme_width(grapheme);
            if width == 0 || x + width > self.cols {
                continue;
            }
            if let Some(cell) = self.cell((x, y)) {
                cell.text = grapheme.into();
                cell.role = role;
                cell.continuation = false;
                for next in 1..width {
                    if let Some(cell) = self.cell((x + next, y)) {
                        cell.text.clear();
                        cell.continuation = true;
                    }
                }
            }
            x += width;
        }
    }

    pub(super) fn wire(&mut self, points: &[Point]) {
        self.wire_stroke(points, Stroke::Solid);
    }

    pub(super) fn wire_styled(&mut self, points: &[Point], dashed: bool) {
        self.wire_stroke(points, if dashed { Stroke::Dashed } else { Stroke::Solid });
    }

    pub(super) fn wire_stroke(&mut self, points: &[Point], stroke: Stroke) {
        if stroke == Stroke::Invisible {
            return;
        }
        let dashed = stroke == Stroke::Dashed;
        let thick = stroke == Stroke::Thick;
        for pair in points.windows(2) {
            let [mut start, end] = [pair[0], pair[1]];
            while start != end {
                let (next, from, to) = if start.0 < end.0 {
                    ((start.0 + 1, start.1), 2, 8)
                } else if start.0 > end.0 {
                    ((start.0 - 1, start.1), 8, 2)
                } else if start.1 < end.1 {
                    ((start.0, start.1 + 1), 4, 1)
                } else {
                    ((start.0, start.1 - 1), 1, 4)
                };
                if let Some(cell) = self.cell(start) {
                    cell.edges |= from;
                    if dashed {
                        cell.dashed_edges |= from;
                    }
                    if thick {
                        cell.thick_edges |= from;
                    }
                }
                if let Some(cell) = self.cell(next) {
                    cell.edges |= to;
                    if dashed {
                        cell.dashed_edges |= to;
                    }
                    if thick {
                        cell.thick_edges |= to;
                    }
                }
                start = next;
            }
        }
    }

    pub(super) fn frame_cell(&mut self, pt: Point, ch: &str, role: Role) {
        if let Some(cell) = self.cell(pt)
            && cell.edges == 0
            && cell.text.is_empty()
            && !cell.continuation
        {
            cell.text = ch.into();
            cell.role = role;
        }
    }

    pub(super) fn subgraph_frame(
        &mut self,
        left: usize,
        right: usize,
        top: usize,
        bot: usize,
        title: &str,
    ) {
        if right <= left + 2 || bot <= top + 1 {
            return;
        }
        self.frame_cell((left, top), "╭", Role::Guide);
        self.frame_cell((left + 1, top), "─", Role::Guide);
        let max_title = right.saturating_sub(left + 4);
        let title_str = if !title.is_empty() && max_title >= 3 {
            let clipped = if text::width(title) > max_title {
                format!("{}…", text::clip(title, max_title.saturating_sub(1)))
            } else {
                title.to_owned()
            };
            format!(" {clipped} ")
        } else {
            String::new()
        };
        let title_w = text::width(&title_str);
        if !title_str.is_empty() {
            self.label((left + 2, top), &title_str, Role::Node);
        }
        for x in (left + 2 + title_w)..right {
            self.frame_cell((x, top), "─", Role::Guide);
        }
        self.frame_cell((right, top), "╮", Role::Guide);
        for y in (top + 1)..bot {
            self.frame_cell((left, y), "│", Role::Guide);
            self.frame_cell((right, y), "│", Role::Guide);
        }
        self.frame_cell((left, bot), "╰", Role::Guide);
        for x in (left + 1)..right {
            self.frame_cell((x, bot), "─", Role::Guide);
        }
        self.frame_cell((right, bot), "╯", Role::Guide);
    }

    pub(super) fn rectangle(
        &mut self,
        (x, y): Point,
        width: usize,
        labels: &[String],
        shape: Shape,
    ) {
        if width < 2 {
            return;
        }
        let (tl, tr, bl, br, hch, vch_l, vch_r, sep_l, sep_r) = match shape {
            Shape::Round => ('╭', '╮', '╰', '╯', '─', '│', '│', '├', '┤'),
            Shape::Stadium => ('╭', '╮', '╰', '╯', '─', '(', ')', '├', '┤'),
            Shape::Diamond => ('╒', '╕', '╘', '╛', '─', '│', '│', '├', '┤'),
            Shape::Square => ('┌', '┐', '└', '┘', '─', '│', '│', '├', '┤'),
            Shape::DoubleSquare => ('╔', '╗', '╚', '╝', '═', '║', '║', '╠', '╣'),
            Shape::Cylinder => ('╭', '╮', '╰', '╯', '═', '│', '│', '├', '┤'),
            Shape::Hexagon => ('╓', '╖', '╙', '╜', '─', '║', '║', '╟', '╢'),
            Shape::Asymmetric => ('┌', '╮', '└', '╯', '─', '│', '│', '├', '┤'),
            Shape::Note => ('┌', '┐', '└', '┘', '┄', '┆', '┆', '├', '┤'),
        };
        let bar: String = std::iter::repeat_n(hch, width - 2).collect();
        let dash_bar: String = std::iter::repeat_n('┄', width - 2).collect();
        let vl = vch_l.to_string();
        let vr = vch_r.to_string();
        self.label((x, y), &format!("{tl}{bar}{tr}"), Role::Node);
        for (i, line) in labels.iter().enumerate() {
            let inner = y + i + 1;
            if line == "──" {
                self.label((x, inner), &format!("{sep_l}{bar}{sep_r}"), Role::Node);
                continue;
            }
            if line == "┄┄" {
                self.label((x, inner), &format!("{sep_l}{dash_bar}{sep_r}"), Role::Guide);
                continue;
            }
            self.label((x, inner), &vl, Role::Node);
            self.label(
                (
                    x + 1 + (width - 2).saturating_sub(text::width(line)) / 2,
                    inner,
                ),
                line,
                Role::Text,
            );
            self.label((x + width - 1, inner), &vr, Role::Node);
        }
        self.label(
            (x, y + labels.len() + 1),
            &format!("{bl}{bar}{br}"),
            Role::Node,
        );
    }

    pub(super) fn finish(self) -> Vec<Vec<Span>> {
        let wires = [
            " ", "│", "─", "└", "│", "│", "┌", "├", "─", "┘", "─", "┴", "┐", "┤", "┬", "┼",
        ];
        let thick_wires = [
            " ", "┃", "━", "┗", "┃", "┃", "┏", "┣", "━", "┛", "━", "┻", "┓", "┫", "┳", "╋",
        ];
        let mut rows: Vec<Vec<Span>> = self
            .cells
            .chunks(self.cols)
            .map(|row| {
                let mut spans: Vec<Span> = Vec::new();
                let end = row.iter().rposition(|cell| {
                    (!cell.text.trim().is_empty() || cell.edges > 0) && !cell.continuation
                });
                for cell in row.iter().take(end.map_or(0, |end| end + 1)) {
                    if cell.continuation {
                        continue;
                    }
                    let (text, role) = if cell.text.is_empty() {
                        let wire = if cell.edges > 0 && cell.thick_edges == cell.edges {
                            thick_wires[cell.edges as usize]
                        } else if cell.edges > 0 && cell.dashed_edges == cell.edges {
                            match cell.edges {
                                1 | 4 | 5 => "┆",
                                2 | 8 | 10 => "┄",
                                e => wires[e as usize],
                            }
                        } else {
                            wires[cell.edges as usize]
                        };
                        (wire, Role::Edge)
                    } else {
                        (&*cell.text, cell.role)
                    };
                    if let Some(last) = spans.last_mut().filter(|span| span.style.role == role) {
                        last.text.push_str(text);
                    } else {
                        spans.push(Span::styled(text, role));
                    }
                }
                spans
            })
            .collect();
        while rows.first().is_some_and(Vec::is_empty) {
            rows.remove(0);
        }
        while rows.last().is_some_and(Vec::is_empty) {
            rows.pop();
        }
        rows
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum Shape {
    #[default]
    Square,
    Round,
    Stadium,
    Diamond,
    DoubleSquare,
    Cylinder,
    Hexagon,
    Asymmetric,
    Note,
}
