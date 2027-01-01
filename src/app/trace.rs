//! Cursor hit testing stays in diagram coordinates. The text renderer already
//! translates the prefix and horizontal pan, so only the trimmed grid origin
//! needs to be added to a content column.
use std::{ops::Range, sync::Arc};

use super::{App, Overlay, OverlayKind, ui};
use crate::{
    diagram::{Trace, TraceEdge, TraceNode},
    layout::{Cursor, DiagramRow, Line},
    terminal::Row,
    text::{self, Span, Style},
    theme::{Role, Surface},
};

/// Preserve a canvas cell across reflow without retaining an old graph in jump history.
#[derive(Clone)]
pub(super) struct CanvasAnchor {
    row: usize,
    x: usize,
    label: Option<(String, String, String, usize)>,
}

impl CanvasAnchor {
    pub fn capture(line: &Line, col: usize) -> Option<Self> {
        let grid = line.diagram.as_ref()?;
        let x = col + grid.trim;
        let label = grid.trace.edges.iter().find_map(|edge| {
            let run = labels(edge, grid.row).find(|r| r.contains(&x))?;
            Some((
                grid.trace.nodes.get(edge.from)?.name.clone(),
                grid.trace.nodes.get(edge.to)?.name.clone(),
                edge.label.clone(),
                x - run.start,
            ))
        });
        Some(Self {
            row: grid.row.min(grid.height.saturating_sub(1)),
            x,
            label,
        })
    }

    pub fn resolve(&self, lines: &[Line], source: usize) -> Option<Cursor> {
        let first = lines
            .iter()
            .position(|line| line.source == source && line.diagram.is_some())?;
        let grid = lines[first].diagram.as_ref()?;
        let (x, y) = self
            .label
            .as_ref()
            .and_then(|(from, to, label, offset)| {
                let edge = grid.trace.edges.iter().find(|edge| {
                    edge.label == *label
                        && grid
                            .trace
                            .nodes
                            .get(edge.from)
                            .is_some_and(|n| n.name == *from)
                        && grid.trace.nodes.get(edge.to).is_some_and(|n| n.name == *to)
                })?;
                let &(x, y, w) = edge
                    .labels
                    .iter()
                    .min_by_key(|(_, y, _)| y.abs_diff(self.row))?;
                Some((x + (*offset).min(w.saturating_sub(1)), y))
            })
            .unwrap_or((self.x, self.row));
        let row = first + y.min(grid.height.saturating_sub(1));
        let line = lines.get(row)?;
        let local = line.diagram.as_ref()?;
        if !Arc::ptr_eq(&local.trace, &grid.trace) {
            return None;
        }
        Some(Cursor {
            row,
            col: x
                .saturating_sub(local.trim)
                .min(line.content_width().saturating_sub(1)),
        })
    }
}

fn node_contains(node: &TraceNode, x: usize, y: usize) -> bool {
    let right = node.x + node.width;
    let bottom = node.y + node.height;
    (node.x..right).contains(&x)
        && (node.y..bottom).contains(&y)
        && (!node.group || x == node.x || y == node.y || x + 1 == right || y + 1 == bottom)
}

fn segments(edge: &TraceEdge, y: usize) -> impl Iterator<Item = Range<usize>> + '_ {
    edge.path.windows(2).filter_map(move |pair| {
        let ((a, b), (c, d)) = (pair[0], pair[1]);
        (b.min(d)..=b.max(d))
            .contains(&y)
            .then_some(a.min(c)..a.max(c) + 1)
    })
}

fn labels(edge: &TraceEdge, y: usize) -> impl Iterator<Item = Range<usize>> + '_ {
    edge.labels
        .iter()
        .filter_map(move |&(x, row, width)| (y == row).then_some(x..x + width))
}

/// Resolve once per terminal frame. Multiple wires can share the same cell.
#[derive(Default)]
pub(super) struct Focus<'a> {
    grid: Option<&'a DiagramRow>,
    node: Option<usize>,
    edges: Vec<usize>,
}

impl<'a> Focus<'a> {
    pub(super) fn new(app: &'a App) -> Self {
        let Some(grid) = app.trace_row() else {
            return Self::default();
        };
        let x = app.cursor.col + grid.trim;
        let y = grid.row;
        let graph = &grid.trace;
        let mut edges: Vec<_> = graph
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| labels(e, y).any(|span| span.contains(&x)))
            .map(|(i, _)| i)
            .collect();
        let mut node = None;
        if edges.is_empty() {
            node = graph
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| node_contains(n, x, y))
                .min_by_key(|(_, n)| n.width * n.height)
                .map(|(i, _)| i);
            for (i, edge) in graph.edges.iter().enumerate() {
                let hit = match node {
                    Some(id) => edge.from == id || edge.to == id,
                    None => segments(edge, y).any(|span| span.contains(&x)),
                };
                if hit {
                    edges.push(i);
                }
            }
        }
        Self {
            grid: Some(grid),
            node,
            edges,
        }
    }

    pub(super) fn highlights(&self, line: &Line) -> Option<Highlights> {
        let grid = line.diagram.as_deref()?;
        if self.edges.is_empty()
            || grid.row >= grid.height
            || !Arc::ptr_eq(&self.grid?.trace, &grid.trace)
        {
            return None;
        }
        let mut cells = Vec::new();
        let y = grid.row;
        for &i in &self.edges {
            let edge = &grid.trace.edges[i];
            cells.extend(segments(edge, y));
            cells.extend(labels(edge, y));
            for id in [edge.from, edge.to] {
                let Some(n) = grid.trace.nodes.get(id) else {
                    continue;
                };
                if n.width == 0 || !(n.y..n.y + n.height).contains(&y) {
                    continue;
                }
                if n.group && y > n.y && y + 1 < n.y + n.height {
                    cells.push(n.x..n.x + 1);
                    cells.push(n.x + n.width - 1..n.x + n.width);
                } else {
                    cells.push(n.x..n.x + n.width);
                }
            }
        }
        Some(Highlights {
            cells,
            trim: grid.trim,
        })
    }

    fn entries(&self, app: &App, bottom: usize) -> Vec<(usize, bool)> {
        let Some(grid) = self.grid else {
            return Vec::new();
        };
        let mut entries = self
            .edges
            .iter()
            .copied()
            .map(|i| (i, true))
            .collect::<Vec<_>>();
        if self.node.is_some() {
            return entries;
        }
        let origin = app.cursor.row.saturating_sub(grid.row);
        let line = app.active_line();
        let pan = line
            .block
            .and_then(|id| app.viewport_state.pan.get(&id))
            .copied()
            .unwrap_or(0);
        let left = grid.trim + pan;
        let right = left + app.visible_content_width(line);
        for (i, edge) in grid.trace.edges.iter().enumerate() {
            if edge.number.is_some()
                && !self.edges.contains(&i)
                && edge.labels.iter().any(|&(x, y, width)| {
                    (app.top..bottom).contains(&(origin + y)) && x < right && x + width > left
                })
            {
                entries.push((i, false));
            }
        }
        entries
    }
}

pub(super) struct Highlights {
    cells: Vec<Range<usize>>,
    trim: usize,
}

impl Highlights {
    pub(super) fn style(&self, col: usize, mut style: Style) -> Style {
        if self.cells.iter().any(|s| s.contains(&(self.trim + col))) {
            style.role = Role::Link;
            style.bold = true;
        } else if style.role == Role::Edge {
            style.role = Role::Muted;
        }
        style
    }
}

enum Panel {
    Rail {
        x: usize,
        width: usize,
    },
    Dock {
        x: usize,
        width: usize,
        height: usize,
    },
}

impl App {
    fn trace_row(&self) -> Option<&DiagramRow> {
        let grid = self.lines.get(self.cursor.row)?.diagram.as_deref()?;
        (self.viewport_state.trace_enabled && grid.row < grid.height).then_some(grid)
    }

    // Called while computing the viewport, including during a rebuild. Never
    // recurse into body_height, max_top or viewport from here.
    fn trace_panel(&self) -> Option<Panel> {
        let grid = self.trace_row()?;
        if matches!(
            self.overlay,
            Some(Overlay::Comment(_) | Overlay::Reviews(_))
        ) || self.height < 9
            || self.width < 24
            || (grid.trace.symbols.is_empty()
                && grid.trace.edges.iter().all(|e| e.label.is_empty()))
        {
            return None;
        }
        let line = self.active_line();
        let side = self.sidebar_width();
        let right = self
            .review_rail_rect()
            .map_or(self.width - 2, |(x, _)| x.saturating_sub(2));
        let x = side + line.x + line.width + 2;
        let space = right.saturating_sub(x);
        let inline =
            self.review_rail_width() == 0 && self.reviews_expanded && self.has_active_reviews();
        if space >= 26 && grid.height >= 4 && !inline {
            Some(Panel::Rail {
                x,
                width: space.min(46),
            })
        } else {
            Some(Panel::Dock {
                x: side + 2,
                width: self.width.saturating_sub(side + 4),
                height: if self.height >= 14 { 5 } else { 4 },
            })
        }
    }

    pub(super) fn trace_dock_height(&self) -> usize {
        match self.trace_panel() {
            Some(Panel::Dock { height, .. }) => height,
            _ => 0,
        }
    }

    pub(super) fn toggle_trace(&mut self) {
        self.viewport_state.trace_enabled = !self.viewport_state.trace_enabled;
        self.relayout();
        self.status = if self.viewport_state.trace_enabled {
            "Diagram edges on"
        } else {
            "Diagram edges off"
        }
        .into();
    }

    pub(super) fn preview_edges(&mut self) -> bool {
        let focus = Focus::new(self);
        let Some(grid) = focus.grid else { return false };
        let mut details = Vec::new();
        for i in focus
            .entries(self, self.viewport().project(self.top).bottom())
            .into_iter()
            .map(|(i, _)| i)
        {
            let edge = &grid.trace.edges[i];
            details.push(format!(
                "{}\n{}",
                edge_title(self, &grid.trace, edge),
                edge.label
            ));
        }
        details.extend(grid.trace.symbols.iter().cloned());
        if details.is_empty() {
            return false;
        }
        if self.can_open_overlay(OverlayKind::Preview) {
            self.overlay = Some(Overlay::Preview {
                title: "Diagram edges".into(),
                body: text::safe(&details.join("\n\n")),
                offset: 0,
            });
        }
        true
    }
}

fn edge_title(app: &App, graph: &Trace, e: &TraceEdge) -> String {
    let id = e.number.map_or_else(String::new, |n| format!("[{n}] "));
    let name = |i: usize| graph.nodes.get(i).map_or("?", |n| n.name.as_str());
    format!(
        "{id}{} {} {}",
        name(e.from),
        app.icons.diagram.arrows.thin_right,
        name(e.to)
    )
}

pub(super) fn paint(
    app: &App,
    rows: &mut [Row],
    bottom: usize,
    cursor_y: usize,
    focus: &Focus<'_>,
) {
    let Some(grid) = focus.grid else { return };
    let Some(panel) = app.trace_panel() else {
        return;
    };
    if app.overlay.is_some() || !(app.top..bottom).contains(&app.cursor.row) {
        return;
    }
    let (x, width, first, end) = match panel {
        Panel::Rail { x, width } => {
            // Confine the rail to the diagram, never the prose above/below it.
            let first = cursor_y.saturating_sub(grid.row).max(1);
            let end = (cursor_y + grid.height - grid.row).min(app.height - 1);
            (x, width, first, end)
        }
        Panel::Dock { x, width, height } => (x, width, app.height - 1 - height, app.height - 1),
    };
    let capacity = end.saturating_sub(first);
    if capacity == 0 || width < 8 {
        return;
    }
    let entries = focus.entries(app, bottom);
    let graph = &grid.trace;
    let dot = &app.icons.typo.mid_dot;
    let mut lines = vec![(format!("Edges  {dot}  K expand  {dot}  gD"), Role::Muted)];
    let symbols = (!graph.symbols.is_empty() && capacity > 2)
        .then(|| graph.symbols.join(&format!(" {dot} ")));
    let limit = capacity - usize::from(symbols.is_some());
    for (i, active) in entries {
        if lines.len() >= limit {
            break;
        }
        let edge = &graph.edges[i];
        let role = if active { Role::Link } else { Role::Text };
        lines.push((edge_title(app, graph, edge), role));
        let label = edge.label.split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty() {
            continue;
        }
        let glyphs = text::glyphs(&[Span::new(&label)], false);
        for part in text::wrap(&glyphs, width - 2) {
            if lines.len() >= limit {
                break;
            }
            let raw: String = glyphs[part].iter().map(|g| g.text.as_str()).collect();
            lines.push((
                format!("  {raw}"),
                if active { Role::Text } else { Role::Muted },
            ));
        }
    }
    if let Some(symbols) = symbols {
        lines.push((symbols, Role::Muted));
    }
    if lines.len() == 1 {
        return;
    }
    let y = match panel {
        Panel::Rail { .. } => cursor_y.saturating_sub(1).clamp(first, end - lines.len()),
        Panel::Dock { .. } => first,
    };
    for (offset, (text, role)) in lines.iter().enumerate() {
        ui::label(
            &mut rows[y + offset].base,
            app,
            (x, y + offset),
            width,
            text,
            *role,
            Some(Surface::Chrome),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, navigation::Positions, terminal::Capabilities};

    const SOURCE: &str = include_str!("../../tests/fixtures/edge-trace.md");

    fn reader(width: usize) -> App {
        App::new(
            SOURCE.into(),
            None,
            None,
            Config::default(),
            Capabilities::default(),
            (width, 24),
            Positions::new(None),
        )
    }

    fn at(app: &mut App, x: usize, y: usize) {
        app.cursor.row = app
            .lines
            .iter()
            .position(|line| line.diagram.as_ref().is_some_and(|grid| grid.row == y))
            .unwrap();
        app.cursor.col = x - app.active_line().diagram.as_ref().unwrap().trim;
        app.ensure_visible();
    }

    fn grid(app: &App) -> Arc<Trace> {
        app.lines
            .iter()
            .find_map(|line| line.diagram.as_ref().map(|d| d.trace.clone()))
            .unwrap()
    }

    #[test]
    fn badge_hover_rail_dock_preview_and_static_fallback() {
        for width in [44, 144] {
            let mut app = reader(width);
            let graph = grid(&app);
            let edge = graph.edges.iter().find(|e| e.number == Some(1)).unwrap();
            let (x, y, _) = edge.labels[0];
            at(&mut app, x + 1, y);
            let saved = app.cursor;
            let (rows, (_, cursor_y)) = ui::frame(&app);
            assert!(rows.iter().any(|r| r.base.contains("K expand")));
            assert!(rows.iter().any(|r| r.base.contains("retry")));
            assert_eq!(app.trace_dock_height(), if width == 44 { 5 } else { 0 });
            assert!(cursor_y < app.height - 1 - app.trace_dock_height());
            assert!(!app.lines.iter().any(|l| l.plain(0, 200).contains("retry")));
            app.key("K");
            assert!(
                matches!(&app.overlay, Some(Overlay::Preview { body, .. }) if body.contains(&edge.label))
            );
            app.key("Esc");
            for enabled in [false, true] {
                app.key("g");
                app.key("D");
                assert_eq!(app.viewport_state.trace_enabled, enabled);
                assert_eq!(app.cursor, saved);
                assert_eq!(
                    app.lines.iter().any(|l| l.plain(0, 200).contains("retry")),
                    !enabled
                );
            }
        }
        let plain = super::super::headless(SOURCE.into(), 144, &Config::default());
        assert!(plain.contains("Edges") && plain.contains("transient failure"));
        assert!(!plain.contains('\x1b'));
    }

    #[test]
    fn resize_keeps_hovered_label_between_rail_and_dock() {
        let mut app = reader(144);
        let graph = grid(&app);
        let edge = graph.edges.iter().find(|e| e.number == Some(1)).unwrap();
        let (x, y, _) = edge.labels[0];
        at(&mut app, x + 1, y);
        for width in [44, 144] {
            app.resize(width, 24);
            let focus = Focus::new(&app);
            assert!(
                focus
                    .edges
                    .iter()
                    .any(|&i| focus.grid.unwrap().trace.edges[i].label == edge.label)
            );
        }
    }

    #[test]
    fn wire_and_node_hit_testing_respects_viewport_and_group_interiors() {
        let mut app = reader(144);
        let graph = grid(&app);
        let i = graph
            .edges
            .iter()
            .position(|e| e.number == Some(1))
            .unwrap();
        let edge = &graph.edges[i];
        let (x, y) = edge.path[1];
        at(&mut app, x, y);
        let focus = Focus::new(&app);
        assert!(focus.edges.contains(&i));
        for &endpoint in &[edge.from, edge.to] {
            let node = &graph.nodes[endpoint];
            let row = app
                .lines
                .iter()
                .find(|l| l.diagram.as_ref().is_some_and(|d| d.row == node.y))
                .unwrap();
            let ink = focus.highlights(row).unwrap();
            assert!(ink.style(node.x - ink.trim, Style::default()).bold);
        }
        let node = &graph.nodes[edge.from];
        at(&mut app, node.x + 1, node.y + 1);
        let focus = Focus::new(&app);
        assert_eq!(focus.node, Some(edge.from));
        assert_eq!(focus.edges.len(), 2);
        assert!(
            focus
                .entries(&app, app.lines.len())
                .iter()
                .all(|(_, selected)| *selected)
        );

        let frame = TraceNode {
            width: 6,
            height: 6,
            group: true,
            ..Default::default()
        };
        assert!(!node_contains(&frame, 2, 2));
        assert!(node_contains(&frame, 5, 3));
        let grid = app.trace_row().unwrap();
        let top = app.cursor.row - grid.row;
        let blank = Focus {
            grid: Some(grid),
            ..Default::default()
        };
        assert!(blank.entries(&app, top + edge.labels[0].1).is_empty());
        assert_eq!(
            blank.entries(&app, top + edge.labels[0].1 + 1),
            vec![(i, false)]
        );
    }
}
