use crate::{
    text::{self, Span},
    theme::Role,
};
use unicode_segmentation::UnicodeSegmentation;

use super::glyphs::DiagramGlyphs;

/// Internal box-compartment separator sentinels rendered via `DiagramBoxGlyphs`.
pub(super) const SEP_SOLID: &str = "\x1e";
pub(super) const SEP_DASHED: &str = "\x1f";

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
    pub(super) solid_edges: u8,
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
            return Err(format!("diagram too large ({cols}x{rows})"));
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

    pub(super) fn get(&self, (x, y): Point) -> Option<&Cell> {
        if x < self.cols && y < self.rows {
            self.cells.get(y * self.cols + x)
        } else {
            None
        }
    }

    pub(super) fn clear_rect(&mut self, (x, y): Point, width: usize, height: usize) {
        let x_end = (x + width).min(self.cols);
        let y_end = (y + height).min(self.rows);
        for yy in y..y_end {
            // Repair any wide grapheme straddling the left or right boundary of the cleared rect.
            if x > 0
                && self.cells[yy * self.cols + x].continuation
            {
                let lead = &mut self.cells[yy * self.cols + x - 1];
                lead.text.clear();
                lead.continuation = false;
            }
            if x_end < self.cols
                && self.cells[yy * self.cols + x_end].continuation
            {
                let cont = &mut self.cells[yy * self.cols + x_end];
                cont.text.clear();
                cont.continuation = false;
            }
            for xx in x..x_end {
                let cell = &mut self.cells[yy * self.cols + xx];
                cell.text.clear();
                cell.edges = 0;
                cell.solid_edges = 0;
                cell.dashed_edges = 0;
                cell.thick_edges = 0;
                cell.continuation = false;
            }
        }
    }

    pub(super) fn label(&mut self, (mut x, y): Point, label: &str, role: Role) {
        if y >= self.rows {
            return;
        }
        let label = text::safe(label).replace(['\n', '\r'], " ");
        for grapheme in label.graphemes(true) {
            let width = text::grapheme_width(grapheme);
            if width == 0 || x + width > self.cols {
                continue;
            }
            // Repair wide grapheme if we overwrite its trailing continuation cell.
            if x > 0 && self.cells[y * self.cols + x].continuation {
                let lead = &mut self.cells[y * self.cols + x - 1];
                lead.text = " ".into();
                lead.continuation = false;
            }
            // Repair wide grapheme if our write overwrites its lead cell leaving an orphan continuation.
            if x + width < self.cols && self.cells[y * self.cols + x + width].continuation {
                let cont = &mut self.cells[y * self.cols + x + width];
                cont.text = " ".into();
                cont.continuation = false;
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
        if stroke == Stroke::Invisible || self.cols == 0 || self.rows == 0 {
            return;
        }
        let dashed = stroke == Stroke::Dashed;
        let thick = stroke == Stroke::Thick;
        let solid = !dashed;
        let max_steps = self.cols.saturating_add(self.rows).saturating_mul(2);
        for pair in points.windows(2) {
            let [mut start, end] = [pair[0], pair[1]];
            if start.0 >= self.cols && end.0 >= self.cols {
                continue;
            }
            if start.1 >= self.rows && end.1 >= self.rows {
                continue;
            }
            let mut steps = 0_usize;
            while start != end && steps < max_steps {
                steps += 1;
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
                    if solid {
                        cell.solid_edges |= from;
                    }
                    if dashed {
                        cell.dashed_edges |= from;
                    }
                    if thick {
                        cell.thick_edges |= from;
                    }
                }
                if let Some(cell) = self.cell(next) {
                    cell.edges |= to;
                    if solid {
                        cell.solid_edges |= to;
                    }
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

    pub(super) fn subgraph_frame_styled(
        &mut self,
        left: usize,
        right: usize,
        top: usize,
        bot: usize,
        title: &str,
        dashed: bool,
        glyphs: &DiagramGlyphs,
    ) {
        if right <= left + 2 || bot <= top + 1 {
            return;
        }
        let bx = &glyphs.box_draw;
        let h_glyph: &str = if dashed { &bx.dash_h } else { &bx.h };
        let v_glyph: &str = if dashed { &bx.dash_v } else { &bx.v };
        self.frame_cell((left, top), &bx.round_tl, Role::Guide);
        self.frame_cell((left + 1, top), h_glyph, Role::Guide);

        let clean_title = title.replace('\n', " / ");
        let inner_start = left + 2;
        let inner_end = right;
        let has_vert_wire = |canvas: &Self, x: usize| -> bool {
            canvas
                .get((x, top))
                .is_some_and(|c| (c.edges & (1 | 4)) != 0 || !c.text.is_empty())
        };

        // Pick a wire-free span on the top border for the title so crossing vertical wires
        // are NEVER erased by title text or padding spaces. Prefer the left-most span (`left + 2`)
        // to match the canonical `╭─ Title ───╮` aesthetic whenever clear.
        let mut title_span: Option<(usize, String)> = None;
        if !clean_title.is_empty() && inner_end > inner_start + 2 {
            // Collect all maximal wire-free contiguous segments in [inner_start, inner_end).
            let mut segs: Vec<(usize, usize)> = Vec::new();
            let mut cur = inner_start;
            while cur < inner_end {
                while cur < inner_end && has_vert_wire(self, cur) {
                    cur += 1;
                }
                let s = cur;
                while cur < inner_end && !has_vert_wire(self, cur) {
                    cur += 1;
                }
                if cur > s {
                    segs.push((s, cur));
                }
            }
            let full_w = text::width(&clean_title) + 2;
            // Prefer the first segment that fits the full title; else pick the widest segment.
            let chosen = segs
                .iter()
                .copied()
                .find(|&(s, e)| e - s >= full_w)
                .or_else(|| segs.into_iter().max_by_key(|&(s, e)| e - s));
            if let Some((seg_s, seg_e)) = chosen
                && seg_e - seg_s >= 3
            {
                let max_title = (seg_e - seg_s).saturating_sub(2);
                let clipped = if text::width(&clean_title) > max_title {
                    format!(
                        "{}{}",
                        text::clip(&clean_title, max_title.saturating_sub(1)),
                        glyphs.punct.ellipsis
                    )
                } else {
                    clean_title
                };
                title_span = Some((seg_s, format!(" {clipped} ")));
            }
        }

        let (tx, tw) = if let Some((tx, ref tstr)) = title_span {
            let tw = text::width(tstr);
            self.label((tx, top), tstr, Role::Node);
            (tx, tw)
        } else {
            (inner_start, 0)
        };
        for x in inner_start..inner_end {
            if tw > 0 && x >= tx && x < tx + tw {
                continue;
            }
            self.frame_cell((x, top), h_glyph, Role::Guide);
        }
        self.frame_cell((right, top), &bx.round_tr, Role::Guide);
        for y in (top + 1)..bot {
            self.frame_cell((left, y), v_glyph, Role::Guide);
            self.frame_cell((right, y), v_glyph, Role::Guide);
        }
        self.frame_cell((left, bot), &bx.round_bl, Role::Guide);
        for x in (left + 1)..right {
            self.frame_cell((x, bot), h_glyph, Role::Guide);
        }
        self.frame_cell((right, bot), &bx.round_br, Role::Guide);
    }

    pub(super) fn rectangle(
        &mut self,
        (x, y): Point,
        width: usize,
        labels: &[String],
        shape: Shape,
        glyphs: &DiagramGlyphs,
    ) {
        if width < 2 {
            return;
        }
        self.clear_rect((x, y), width, labels.len() + 2);
        let bx = &glyphs.box_draw;
        let (tl, tr, bl, br, hch, vl, vr, sep_l, sep_r) = bx.shape_borders(shape);
        let bar = hch.repeat(width - 2);
        let dash_bar = bx.dash_h.repeat(width - 2);
        self.label((x, y), &format!("{tl}{bar}{tr}"), Role::Node);
        for (i, line) in labels.iter().enumerate() {
            let inner = y + i + 1;
            if line == SEP_SOLID {
                self.label((x, inner), &format!("{sep_l}{bar}{sep_r}"), Role::Node);
                continue;
            }
            if line == SEP_DASHED {
                self.label((x, inner), &format!("{sep_l}{dash_bar}{sep_r}"), Role::Guide);
                continue;
            }
            self.label((x, inner), vl, Role::Node);
            self.label(
                (
                    x + 1 + (width - 2).saturating_sub(text::width(line)) / 2,
                    inner,
                ),
                line,
                Role::Text,
            );
            self.label((x + width - 1, inner), vr, Role::Node);
        }
        self.label(
            (x, y + labels.len() + 1),
            &format!("{bl}{bar}{br}"),
            Role::Node,
        );
    }

    pub(super) fn finish(self, glyphs: &DiagramGlyphs) -> Vec<Vec<Span>> {
        self.finish_with_dash(glyphs, &glyphs.box_draw.dash_h)
    }

    pub(super) fn finish_with_dash(
        self,
        glyphs: &DiagramGlyphs,
        dashed_h: &str,
    ) -> Vec<Vec<Span>> {
        self.finish_with_offset(glyphs, dashed_h).0
    }

    pub(super) fn finish_with_offset(
        self,
        glyphs: &DiagramGlyphs,
        dashed_h: &str,
    ) -> (Vec<Vec<Span>>, usize) {
        let bx = &glyphs.box_draw;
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
                        let wire: &str = if cell.edges > 0 && cell.thick_edges == cell.edges {
                            bx.thick_wires[cell.edges as usize].as_ref()
                        } else if cell.edges > 0
                            && cell.dashed_edges == cell.edges
                            && cell.solid_edges == 0
                        {
                            match cell.edges {
                                1 | 4 | 5 => bx.dash_v.as_ref(),
                                2 | 8 | 10 => dashed_h,
                                e => bx.wires[e as usize].as_ref(),
                            }
                        } else {
                            bx.wires[cell.edges as usize].as_ref()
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
        let removed = rows.iter().take_while(|r| r.is_empty()).count();
        rows.drain(..removed);
        while rows.last().is_some_and(Vec::is_empty) {
            rows.pop();
        }
        (rows, removed)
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
