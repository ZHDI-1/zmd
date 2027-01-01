//! All horizontal coordinates here are relative to the document pane.
//! The pane may extend behind a review rail. Prose keeps its normal origin,
//! while blocks that break out of the measure must stop before the rail.
use crate::{
    config::{Alignment, Config},
    document::{Block, Document, Kind},
};

pub fn document_margins(width: usize) -> usize {
    usize::from(width >= 12) + usize::from(width >= 40)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PageGeometry {
    pub width: usize,
    pub margins: usize,
    pub body: usize,
    pub x: usize,
    /// Exclusive bound for full-width blocks, including unwrapped code.
    pub right: usize,
}

impl PageGeometry {
    pub fn new(config: &Config, width: usize, breakout_right: Option<usize>) -> Self {
        let width = width.max(1);
        let margins = document_margins(width);
        let inner = width.saturating_sub(margins * 2);
        let body = match config.alignment {
            Alignment::Full => inner,
            _ => config.measure.min(inner),
        }
        .max(1);
        let x = match config.alignment {
            Alignment::Center => (width - body) / 2,
            _ => margins,
        };
        let right = breakout_right.unwrap_or(width).clamp(x + body, width);
        Self {
            width,
            margins,
            body,
            x,
            right,
        }
    }

    pub fn prose_right(self) -> usize {
        self.x + self.body
    }

    pub fn inner_right(self) -> usize {
        self.right.min(self.width.saturating_sub(self.margins))
    }

    pub fn inner_width(self) -> usize {
        self.inner_right().saturating_sub(self.margins)
    }

    /// Preserve the original center for small figures. Shift only the part
    /// that would cross the rail, keeping the full body width unchanged.
    pub fn centered_x(self, width: usize) -> usize {
        (self.width.saturating_sub(width) / 2).min(self.right.saturating_sub(width))
    }
}

pub fn document_x(config: &Config, width: usize, isolated: bool) -> usize {
    if isolated {
        0
    } else {
        PageGeometry::new(config, width, None).x
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockFrame {
    pub x: usize,
    pub width: usize,
    pub space_above: usize,
    pub space_below: usize,
}

fn section_indent_for_level(level: u8, is_heading: bool, config: &Config, budget: usize) -> usize {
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

pub(super) fn section_indent_width(
    doc: &Document,
    block: &Block,
    config: &Config,
    budget: usize,
) -> usize {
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
    let page = PageGeometry::new(config, pane_width, None);
    let body = page.body;
    let sec_pad = section.map_or(0, |sec| {
        section_indent_for_level(doc.sections[sec].level, false, config, body)
    });
    let x = page.x + sec_pad;
    let avail = page.right.saturating_sub(x);
    let block_w = body.saturating_sub(sec_pad).min(avail).max(16.min(avail));
    BlockFrame {
        x,
        width: block_w,
        space_above: 1,
        space_below: usize::from(!next_is_blank),
    }
}
