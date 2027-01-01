//! Presentation-independent hit geometry. Coordinates are terminal cells in
//! the returned rows, before the document adds a frame or horizontal pan.
use std::sync::Arc;

use crate::text::Span;

#[derive(Clone, Debug)]
pub struct Diagram {
    pub rows: Vec<Vec<Span>>,
    /// Only routed canvases have reliable hit targets. Outline, scoped text
    /// fallbacks and other Mermaid families retain their ordinary static rows.
    pub trace: Option<Arc<Trace>>,
}

impl Diagram {
    pub(super) fn plain(rows: Vec<Vec<Span>>) -> Self {
        Self { rows, trace: None }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Trace {
    pub nodes: Vec<TraceNode>,
    pub edges: Vec<TraceEdge>,
    /// First row of the static footer, including its leading separator row.
    pub legend: Option<usize>,
    pub symbols: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TraceNode {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub name: String,
    /// Expanded groups enclose other nodes; hit only the frame.
    pub group: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TraceEdge {
    /// Endpoints index the projected node array, including collapsed groups.
    pub from: usize,
    pub to: usize,
    /// Ordered orthogonal turning points, inclusive of both arrowheads.
    pub path: Vec<(usize, usize)>,
    /// Painted label or badge runs as (column, row, width).
    pub labels: Vec<(usize, usize, usize)>,
    pub number: Option<usize>,
    pub label: String,
}

impl Trace {
    pub(crate) fn payload_bytes(&self) -> usize {
        use std::mem::size_of_val;
        size_of_val(self)
            + size_of_val(self.nodes.as_slice())
            + size_of_val(self.edges.as_slice())
            + size_of_val(self.symbols.as_slice())
            + self.nodes.iter().map(|node| node.name.len()).sum::<usize>()
            + self.symbols.iter().map(String::len).sum::<usize>()
            + self
                .edges
                .iter()
                .map(|edge| {
                    edge.label.len()
                        + size_of_val(edge.path.as_slice())
                        + size_of_val(edge.labels.as_slice())
                })
                .sum::<usize>()
    }

    /// Canvas trims empty leading rows; YAML titles can add rows back.
    pub(super) fn shift_rows(&mut self, offset: isize) {
        if offset == 0 {
            return;
        }
        let shift = |y: &mut usize| *y = y.saturating_add_signed(offset);
        for node in &mut self.nodes {
            shift(&mut node.y);
        }
        for edge in &mut self.edges {
            for (_, y) in &mut edge.path {
                shift(y);
            }
            for (_, y, _) in &mut edge.labels {
                shift(y);
            }
        }
        if let Some(row) = &mut self.legend {
            shift(row);
        }
    }
}
