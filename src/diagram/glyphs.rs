use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::{config::Icons, icons::apply_single_cell_slot};

use super::canvas::Shape;

/// Input-parsing character sets for Mermaid `treeView-beta` diagrams that paste Unicode `tree` output.
pub(super) const TREE_INPUT_STRIP_LEADING: [char; 3] = [' ', '\t', '│'];
pub(super) const TREE_INPUT_BRANCH_CHARS: [char; 3] = ['├', '└', '┌'];
pub(super) const TREE_INPUT_TRIM_BRANCH: [char; 3] = ['─', ' ', '\t'];

/// Cardinal direction for direction-aware diagram arrowheads and UML hollow triangles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArrowDir {
    Up,
    Right,
    Down,
    Left,
}

/// Pluggable provider for Mermaid diagram glyph presets.
pub trait DiagramPack {
    fn build_diagram(&self) -> DiagramGlyphs;
}

impl DiagramPack for Icons {
    fn build_diagram(&self) -> DiagramGlyphs {
        DiagramGlyphs::builtin(*self)
    }
}

/// Resolved box-drawing, corner, wire, and diagonal glyphs for Mermaid diagrams.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramBoxGlyphs {
    pub tl: Cow<'static, str>,
    pub tr: Cow<'static, str>,
    pub bl: Cow<'static, str>,
    pub br: Cow<'static, str>,
    pub h: Cow<'static, str>,
    pub v: Cow<'static, str>,
    pub tee_left: Cow<'static, str>,
    pub tee_right: Cow<'static, str>,
    pub tee_top: Cow<'static, str>,
    pub tee_bottom: Cow<'static, str>,
    pub cross: Cow<'static, str>,
    pub round_tl: Cow<'static, str>,
    pub round_tr: Cow<'static, str>,
    pub round_bl: Cow<'static, str>,
    pub round_br: Cow<'static, str>,
    pub dbl_tl: Cow<'static, str>,
    pub dbl_tr: Cow<'static, str>,
    pub dbl_bl: Cow<'static, str>,
    pub dbl_br: Cow<'static, str>,
    pub dbl_h: Cow<'static, str>,
    pub dbl_v: Cow<'static, str>,
    pub dbl_tee_left: Cow<'static, str>,
    pub dbl_tee_right: Cow<'static, str>,
    pub diam_tl: Cow<'static, str>,
    pub diam_tr: Cow<'static, str>,
    pub diam_bl: Cow<'static, str>,
    pub diam_br: Cow<'static, str>,
    pub hex_tl: Cow<'static, str>,
    pub hex_tr: Cow<'static, str>,
    pub hex_bl: Cow<'static, str>,
    pub hex_br: Cow<'static, str>,
    pub hex_tee_left: Cow<'static, str>,
    pub hex_tee_right: Cow<'static, str>,
    pub thick_h: Cow<'static, str>,
    pub thick_v: Cow<'static, str>,
    pub thick_v_end: Cow<'static, str>,
    pub dash_h: Cow<'static, str>,
    pub dash_v: Cow<'static, str>,
    pub msg_dash_h: Cow<'static, str>,
    pub cap_left: Cow<'static, str>,
    pub cap_right: Cow<'static, str>,
    pub diag_up: Cow<'static, str>,
    pub diag_down: Cow<'static, str>,
    pub wires: [Cow<'static, str>; 16],
    pub thick_wires: [Cow<'static, str>; 16],
}

impl DiagramBoxGlyphs {
    pub fn unicode() -> Self {
        Self {
            tl: Cow::Borrowed("┌"),
            tr: Cow::Borrowed("┐"),
            bl: Cow::Borrowed("└"),
            br: Cow::Borrowed("┘"),
            h: Cow::Borrowed("─"),
            v: Cow::Borrowed("│"),
            tee_left: Cow::Borrowed("├"),
            tee_right: Cow::Borrowed("┤"),
            tee_top: Cow::Borrowed("┬"),
            tee_bottom: Cow::Borrowed("┴"),
            cross: Cow::Borrowed("┼"),
            round_tl: Cow::Borrowed("╭"),
            round_tr: Cow::Borrowed("╮"),
            round_bl: Cow::Borrowed("╰"),
            round_br: Cow::Borrowed("╯"),
            dbl_tl: Cow::Borrowed("╔"),
            dbl_tr: Cow::Borrowed("╗"),
            dbl_bl: Cow::Borrowed("╚"),
            dbl_br: Cow::Borrowed("╝"),
            dbl_h: Cow::Borrowed("═"),
            dbl_v: Cow::Borrowed("║"),
            dbl_tee_left: Cow::Borrowed("╠"),
            dbl_tee_right: Cow::Borrowed("╣"),
            diam_tl: Cow::Borrowed("╒"),
            diam_tr: Cow::Borrowed("╕"),
            diam_bl: Cow::Borrowed("╘"),
            diam_br: Cow::Borrowed("╛"),
            hex_tl: Cow::Borrowed("╓"),
            hex_tr: Cow::Borrowed("╖"),
            hex_bl: Cow::Borrowed("╙"),
            hex_br: Cow::Borrowed("╜"),
            hex_tee_left: Cow::Borrowed("╟"),
            hex_tee_right: Cow::Borrowed("╢"),
            thick_h: Cow::Borrowed("━"),
            thick_v: Cow::Borrowed("┃"),
            thick_v_end: Cow::Borrowed("╿"),
            dash_h: Cow::Borrowed("┄"),
            dash_v: Cow::Borrowed("┆"),
            msg_dash_h: Cow::Borrowed("╌"),
            cap_left: Cow::Borrowed("╶"),
            cap_right: Cow::Borrowed("╴"),
            diag_up: Cow::Borrowed("╱"),
            diag_down: Cow::Borrowed("╲"),
            wires: [
                Cow::Borrowed(" "),
                Cow::Borrowed("│"),
                Cow::Borrowed("─"),
                Cow::Borrowed("└"),
                Cow::Borrowed("│"),
                Cow::Borrowed("│"),
                Cow::Borrowed("┌"),
                Cow::Borrowed("├"),
                Cow::Borrowed("─"),
                Cow::Borrowed("┘"),
                Cow::Borrowed("─"),
                Cow::Borrowed("┴"),
                Cow::Borrowed("┐"),
                Cow::Borrowed("┤"),
                Cow::Borrowed("┬"),
                Cow::Borrowed("┼"),
            ],
            thick_wires: [
                Cow::Borrowed(" "),
                Cow::Borrowed("┃"),
                Cow::Borrowed("━"),
                Cow::Borrowed("┗"),
                Cow::Borrowed("┃"),
                Cow::Borrowed("┃"),
                Cow::Borrowed("┏"),
                Cow::Borrowed("┣"),
                Cow::Borrowed("━"),
                Cow::Borrowed("┛"),
                Cow::Borrowed("━"),
                Cow::Borrowed("┻"),
                Cow::Borrowed("┓"),
                Cow::Borrowed("┫"),
                Cow::Borrowed("┳"),
                Cow::Borrowed("╋"),
            ],
        }
    }

    pub fn ascii() -> Self {
        Self {
            tl: Cow::Borrowed("+"),
            tr: Cow::Borrowed("+"),
            bl: Cow::Borrowed("+"),
            br: Cow::Borrowed("+"),
            h: Cow::Borrowed("-"),
            v: Cow::Borrowed("|"),
            tee_left: Cow::Borrowed("+"),
            tee_right: Cow::Borrowed("+"),
            tee_top: Cow::Borrowed("+"),
            tee_bottom: Cow::Borrowed("+"),
            cross: Cow::Borrowed("+"),
            round_tl: Cow::Borrowed("+"),
            round_tr: Cow::Borrowed("+"),
            round_bl: Cow::Borrowed("+"),
            round_br: Cow::Borrowed("+"),
            dbl_tl: Cow::Borrowed("+"),
            dbl_tr: Cow::Borrowed("+"),
            dbl_bl: Cow::Borrowed("+"),
            dbl_br: Cow::Borrowed("+"),
            dbl_h: Cow::Borrowed("="),
            dbl_v: Cow::Borrowed("|"),
            dbl_tee_left: Cow::Borrowed("+"),
            dbl_tee_right: Cow::Borrowed("+"),
            diam_tl: Cow::Borrowed("/"),
            diam_tr: Cow::Borrowed("\\"),
            diam_bl: Cow::Borrowed("\\"),
            diam_br: Cow::Borrowed("/"),
            hex_tl: Cow::Borrowed("+"),
            hex_tr: Cow::Borrowed("+"),
            hex_bl: Cow::Borrowed("+"),
            hex_br: Cow::Borrowed("+"),
            hex_tee_left: Cow::Borrowed("+"),
            hex_tee_right: Cow::Borrowed("+"),
            thick_h: Cow::Borrowed("="),
            thick_v: Cow::Borrowed("|"),
            thick_v_end: Cow::Borrowed("|"),
            dash_h: Cow::Borrowed("."),
            dash_v: Cow::Borrowed(":"),
            msg_dash_h: Cow::Borrowed("."),
            cap_left: Cow::Borrowed("-"),
            cap_right: Cow::Borrowed("-"),
            diag_up: Cow::Borrowed("/"),
            diag_down: Cow::Borrowed("\\"),
            wires: [
                Cow::Borrowed(" "),
                Cow::Borrowed("|"),
                Cow::Borrowed("-"),
                Cow::Borrowed("+"),
                Cow::Borrowed("|"),
                Cow::Borrowed("|"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("-"),
                Cow::Borrowed("+"),
                Cow::Borrowed("-"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
            ],
            thick_wires: [
                Cow::Borrowed(" "),
                Cow::Borrowed("|"),
                Cow::Borrowed("="),
                Cow::Borrowed("+"),
                Cow::Borrowed("|"),
                Cow::Borrowed("|"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("="),
                Cow::Borrowed("+"),
                Cow::Borrowed("="),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
                Cow::Borrowed("+"),
            ],
        }
    }

    /// Resolve border glyphs `(tl, tr, bl, br, h, v_left, v_right, sep_left, sep_right)` for a node shape.
    pub(super) fn shape_borders(
        &self,
        shape: Shape,
    ) -> (&str, &str, &str, &str, &str, &str, &str, &str, &str) {
        match shape {
            Shape::Round => (
                &self.round_tl,
                &self.round_tr,
                &self.round_bl,
                &self.round_br,
                &self.h,
                &self.v,
                &self.v,
                &self.tee_left,
                &self.tee_right,
            ),
            Shape::Stadium => (
                &self.round_tl,
                &self.round_tr,
                &self.round_bl,
                &self.round_br,
                &self.h,
                "(",
                ")",
                &self.tee_left,
                &self.tee_right,
            ),
            Shape::Diamond => (
                &self.diam_tl,
                &self.diam_tr,
                &self.diam_bl,
                &self.diam_br,
                &self.h,
                &self.v,
                &self.v,
                &self.tee_left,
                &self.tee_right,
            ),
            Shape::Square => (
                &self.tl,
                &self.tr,
                &self.bl,
                &self.br,
                &self.h,
                &self.v,
                &self.v,
                &self.tee_left,
                &self.tee_right,
            ),
            Shape::DoubleSquare => (
                &self.dbl_tl,
                &self.dbl_tr,
                &self.dbl_bl,
                &self.dbl_br,
                &self.dbl_h,
                &self.dbl_v,
                &self.dbl_v,
                &self.dbl_tee_left,
                &self.dbl_tee_right,
            ),
            Shape::Cylinder => (
                &self.round_tl,
                &self.round_tr,
                &self.round_bl,
                &self.round_br,
                &self.dbl_h,
                &self.v,
                &self.v,
                &self.tee_left,
                &self.tee_right,
            ),
            Shape::Hexagon => (
                &self.hex_tl,
                &self.hex_tr,
                &self.hex_bl,
                &self.hex_br,
                &self.h,
                &self.dbl_v,
                &self.dbl_v,
                &self.hex_tee_left,
                &self.hex_tee_right,
            ),
            Shape::Asymmetric => (
                &self.tl,
                &self.round_tr,
                &self.bl,
                &self.round_br,
                &self.h,
                &self.v,
                &self.v,
                &self.tee_left,
                &self.tee_right,
            ),
            Shape::Note => (
                &self.tl,
                &self.tr,
                &self.bl,
                &self.br,
                &self.dash_h,
                &self.dash_v,
                &self.dash_v,
                &self.tee_left,
                &self.tee_right,
            ),
        }
    }
}

/// Directional arrowheads, bidirectional/double arrows, wrapped child, and sequence tips.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramArrowGlyphs {
    pub up: Cow<'static, str>,
    pub right: Cow<'static, str>,
    pub down: Cow<'static, str>,
    pub left: Cow<'static, str>,
    pub thin_up: Cow<'static, str>,
    pub thin_right: Cow<'static, str>,
    pub thin_down: Cow<'static, str>,
    pub thin_left: Cow<'static, str>,
    pub bi_lr: Cow<'static, str>,
    pub bi_ud: Cow<'static, str>,
    pub double_left: Cow<'static, str>,
    pub double_right: Cow<'static, str>,
    pub sub_right: Cow<'static, str>,
    pub half_upper_right: Cow<'static, str>,
    pub half_upper_left: Cow<'static, str>,
    pub half_lower_right: Cow<'static, str>,
    pub half_lower_left: Cow<'static, str>,
    pub stick_down: Cow<'static, str>,
    pub stick_up: Cow<'static, str>,
    pub open_right: Cow<'static, str>,
    pub open_left: Cow<'static, str>,
    pub seq_create: Cow<'static, str>,
    pub seq_destroy: Cow<'static, str>,
    pub seq_central: Cow<'static, str>,
}

impl DiagramArrowGlyphs {
    pub fn head(&self, dir: ArrowDir) -> &str {
        match dir {
            ArrowDir::Up => &self.up,
            ArrowDir::Right => &self.right,
            ArrowDir::Down => &self.down,
            ArrowDir::Left => &self.left,
        }
    }

    pub fn nerd() -> Self {
        Self {
            up: Cow::Borrowed("▲"),
            right: Cow::Borrowed("►"),
            down: Cow::Borrowed("▼"),
            left: Cow::Borrowed("◄"),
            thin_up: Cow::Borrowed("↑"),
            thin_right: Cow::Borrowed("→"),
            thin_down: Cow::Borrowed("↓"),
            thin_left: Cow::Borrowed("←"),
            bi_lr: Cow::Borrowed("󰹳"),        // U+F0E73 md-arrow_left_right
            bi_ud: Cow::Borrowed("󰹹"),        // U+F0E79 md-arrow_up_down
            double_left: Cow::Borrowed("󰄽"),  // U+F013D md-chevron_double_left
            double_right: Cow::Borrowed("󰄾"), // U+F013E md-chevron_double_right
            sub_right: Cow::Borrowed("󰘍"),    // U+F060D md-subdirectory_arrow_right
            half_upper_right: Cow::Borrowed(""), // U+E0BA ple-lower_right_triangle
            half_upper_left: Cow::Borrowed(""),  // U+E0B8 ple-lower_left_triangle
            half_lower_right: Cow::Borrowed(""), // U+E0BE ple-upper_right_triangle
            half_lower_left: Cow::Borrowed(""),  // U+E0BC ple-upper_left_triangle
            stick_down: Cow::Borrowed("╲"),
            stick_up: Cow::Borrowed("╱"),
            open_right: Cow::Borrowed("›"),
            open_left: Cow::Borrowed("‹"),
            seq_create: Cow::Borrowed("󰐙"), // U+F0419 md-plus_circle_outline
            seq_destroy: Cow::Borrowed("×"),
            seq_central: Cow::Borrowed("○"),
        }
    }

    pub fn unicode() -> Self {
        Self {
            up: Cow::Borrowed("▲"),
            right: Cow::Borrowed("►"),
            down: Cow::Borrowed("▼"),
            left: Cow::Borrowed("◄"),
            thin_up: Cow::Borrowed("↑"),
            thin_right: Cow::Borrowed("→"),
            thin_down: Cow::Borrowed("↓"),
            thin_left: Cow::Borrowed("←"),
            bi_lr: Cow::Borrowed("←→"),
            bi_ud: Cow::Borrowed("↑↓"),
            double_left: Cow::Borrowed("«"),
            double_right: Cow::Borrowed("»"),
            sub_right: Cow::Borrowed("└>"),
            half_upper_right: Cow::Borrowed("╲"),
            half_upper_left: Cow::Borrowed("╱"),
            half_lower_right: Cow::Borrowed("╱"),
            half_lower_left: Cow::Borrowed("╲"),
            stick_down: Cow::Borrowed("╲"),
            stick_up: Cow::Borrowed("╱"),
            open_right: Cow::Borrowed("›"),
            open_left: Cow::Borrowed("‹"),
            seq_create: Cow::Borrowed("+"),
            seq_destroy: Cow::Borrowed("×"),
            seq_central: Cow::Borrowed("○"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            up: Cow::Borrowed("^"),
            right: Cow::Borrowed(">"),
            down: Cow::Borrowed("v"),
            left: Cow::Borrowed("<"),
            thin_up: Cow::Borrowed("^"),
            thin_right: Cow::Borrowed("->"),
            thin_down: Cow::Borrowed("v"),
            thin_left: Cow::Borrowed("<-"),
            bi_lr: Cow::Borrowed("<->"),
            bi_ud: Cow::Borrowed("^v"),
            double_left: Cow::Borrowed("<="),
            double_right: Cow::Borrowed("=>"),
            sub_right: Cow::Borrowed("|->"),
            half_upper_right: Cow::Borrowed("\\"),
            half_upper_left: Cow::Borrowed("/"),
            half_lower_right: Cow::Borrowed("/"),
            half_lower_left: Cow::Borrowed("\\"),
            stick_down: Cow::Borrowed("\\"),
            stick_up: Cow::Borrowed("/"),
            open_right: Cow::Borrowed(">"),
            open_left: Cow::Borrowed("<"),
            seq_create: Cow::Borrowed("+"),
            seq_destroy: Cow::Borrowed("x"),
            seq_central: Cow::Borrowed("o"),
        }
    }
}

/// UML class-diagram endpoints and ER crow's-foot cardinality glyphs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramUmlGlyphs {
    pub hollow_up: Cow<'static, str>,
    pub hollow_right: Cow<'static, str>,
    pub hollow_down: Cow<'static, str>,
    pub hollow_left: Cow<'static, str>,
    pub filled_diamond: Cow<'static, str>,
    pub open_diamond: Cow<'static, str>,
    pub lollipop: Cow<'static, str>,
    pub cross: Cow<'static, str>,
    pub er_crow_left: Cow<'static, str>,
    pub er_crow_right: Cow<'static, str>,
    pub er_zero: Cow<'static, str>,
    pub er_one: Cow<'static, str>,
    pub er_double_one: Cow<'static, str>,
}

impl DiagramUmlGlyphs {
    pub fn hollow(&self, dir: ArrowDir) -> &str {
        match dir {
            ArrowDir::Up => &self.hollow_up,
            ArrowDir::Right => &self.hollow_right,
            ArrowDir::Down => &self.hollow_down,
            ArrowDir::Left => &self.hollow_left,
        }
    }

    pub fn nerd() -> Self {
        Self {
            hollow_up: Cow::Borrowed("󰚷"),      // U+F06B7 md-menu_up_outline
            hollow_right: Cow::Borrowed("󰨃"),   // U+F0A03 md-menu_right_outline
            hollow_down: Cow::Borrowed("󰚶"),    // U+F06B6 md-menu_down_outline
            hollow_left: Cow::Borrowed("󰨂"),    // U+F0A02 md-menu_left_outline
            filled_diamond: Cow::Borrowed("󰨐"), // U+F0A10 md-rhombus_medium
            open_diamond: Cow::Borrowed("󱓜"),   // U+F14DC md-rhombus_medium_outline
            lollipop: Cow::Borrowed("○"),
            cross: Cow::Borrowed("×"),
            er_crow_left: Cow::Borrowed("}"),
            er_crow_right: Cow::Borrowed("{"),
            er_zero: Cow::Borrowed("○"),
            er_one: Cow::Borrowed("│"),
            er_double_one: Cow::Borrowed("║"),
        }
    }

    pub fn unicode() -> Self {
        Self {
            hollow_up: Cow::Borrowed("^"),
            hollow_right: Cow::Borrowed(">"),
            hollow_down: Cow::Borrowed("v"),
            hollow_left: Cow::Borrowed("<"),
            filled_diamond: Cow::Borrowed("◆"),
            open_diamond: Cow::Borrowed("◊"),
            lollipop: Cow::Borrowed("○"),
            cross: Cow::Borrowed("×"),
            er_crow_left: Cow::Borrowed("}"),
            er_crow_right: Cow::Borrowed("{"),
            er_zero: Cow::Borrowed("○"),
            er_one: Cow::Borrowed("│"),
            er_double_one: Cow::Borrowed("║"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            hollow_up: Cow::Borrowed("^"),
            hollow_right: Cow::Borrowed(">"),
            hollow_down: Cow::Borrowed("v"),
            hollow_left: Cow::Borrowed("<"),
            filled_diamond: Cow::Borrowed("*"),
            open_diamond: Cow::Borrowed("o"),
            lollipop: Cow::Borrowed("o"),
            cross: Cow::Borrowed("x"),
            er_crow_left: Cow::Borrowed("}"),
            er_crow_right: Cow::Borrowed("{"),
            er_zero: Cow::Borrowed("o"),
            er_one: Cow::Borrowed("|"),
            er_double_one: Cow::Borrowed("||"),
        }
    }
}

/// Semantic outline badges for architecture, file-tree, mindmap, and flowchart shapes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramBadgeGlyphs {
    pub cloud: Cow<'static, str>,
    pub database: Cow<'static, str>,
    pub disk: Cow<'static, str>,
    pub internet: Cow<'static, str>,
    pub server: Cow<'static, str>,
    pub folder: Cow<'static, str>,
    pub file: Cow<'static, str>,
    pub hexagon: Cow<'static, str>,
    pub note: Cow<'static, str>,
    pub hourglass: Cow<'static, str>,
    pub bolt: Cow<'static, str>,
    pub junction: Cow<'static, str>,
    pub double_square: Cow<'static, str>,
    pub subproc: Cow<'static, str>,
}

impl DiagramBadgeGlyphs {
    pub fn nerd() -> Self {
        Self {
            cloud: Cow::Borrowed(""),         // U+EBAA cod-cloud
            database: Cow::Borrowed("󱘲"),      // U+F1632 md-database_outline
            disk: Cow::Borrowed("󰋊"),          // U+F02CA md-harddisk
            internet: Cow::Borrowed("󰖟"),      // U+F059F md-web
            server: Cow::Borrowed("󰒋"),        // U+F048B md-server
            folder: Cow::Borrowed("󰉖"),        // U+F0256 md-folder_outline
            file: Cow::Borrowed("󰈤"),          // U+F0224 md-file_outline
            hexagon: Cow::Borrowed("󰋙"),       // U+F02D9 md-hexagon_outline
            note: Cow::Borrowed("󰲶"),          // U+F0CB6 md-pencil_outline
            hourglass: Cow::Borrowed("󰔟"),     // U+F051F md-timer_sand
            bolt: Cow::Borrowed("󱐋"),          // U+F140B md-lightning_bolt
            junction: Cow::Borrowed("●"),      // U+25CF
            double_square: Cow::Borrowed("󰡖"), // U+F0856 md-checkbox_intermediate
            subproc: Cow::Borrowed("󰡖"),       // U+F0856 md-checkbox_intermediate
        }
    }

    pub fn unicode() -> Self {
        Self {
            cloud: Cow::Borrowed("~"),
            database: Cow::Borrowed("≡"),
            disk: Cow::Borrowed("◉"),
            internet: Cow::Borrowed("○"),
            server: Cow::Borrowed("■"),
            folder: Cow::Borrowed("■"),
            file: Cow::Borrowed("▪"),
            hexagon: Cow::Borrowed("◊"),
            note: Cow::Borrowed("▪"),
            hourglass: Cow::Borrowed("[wait]"),
            bolt: Cow::Borrowed("[bolt]"),
            junction: Cow::Borrowed("●"),
            double_square: Cow::Borrowed("■"),
            subproc: Cow::Borrowed("■"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            cloud: Cow::Borrowed("[Cloud]"),
            database: Cow::Borrowed("[DB]"),
            disk: Cow::Borrowed("[Disk]"),
            internet: Cow::Borrowed("[Net]"),
            server: Cow::Borrowed("[Srv]"),
            folder: Cow::Borrowed("[Dir]"),
            file: Cow::Borrowed("[File]"),
            hexagon: Cow::Borrowed("<>"),
            note: Cow::Borrowed("[N]"),
            hourglass: Cow::Borrowed("[wait]"),
            bolt: Cow::Borrowed("[bolt]"),
            junction: Cow::Borrowed("*"),
            double_square: Cow::Borrowed("[Sub]"),
            subproc: Cow::Borrowed("[Sub]"),
        }
    }
}

/// Semantic node, commit, task, scatter, and grammar markers across diagram families.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramMarkerGlyphs {
    pub state_start: Cow<'static, str>,
    pub state_end: Cow<'static, str>,
    pub cross_circle: Cow<'static, str>,
    pub git_normal: Cow<'static, str>,
    pub git_merge: Cow<'static, str>,
    pub git_cherry_pick: Cow<'static, str>,
    pub git_reverse: Cow<'static, str>,
    pub git_highlight: Cow<'static, str>,
    pub gantt_done: Cow<'static, str>,
    pub gantt_active: Cow<'static, str>,
    pub gantt_crit: Cow<'static, str>,
    pub gantt_milestone: Cow<'static, str>,
    pub gantt_vert: Cow<'static, str>,
    pub xy_series: [Cow<'static, str>; 9],
    pub xy_collision: Cow<'static, str>,
    pub mindmap_root: Cow<'static, str>,
    pub mindmap_bang: Cow<'static, str>,
    pub mindmap_circle: Cow<'static, str>,
    pub mindmap_square: Cow<'static, str>,
    pub mindmap_cloud: Cow<'static, str>,
    pub mindmap_hex: Cow<'static, str>,
    pub quadrant_circled: Option<[Cow<'static, str>; 10]>,
    pub quadrant_fallback: Cow<'static, str>,
    pub quadrant_collision: Cow<'static, str>,
    pub score_filled: Cow<'static, str>,
    pub score_empty: Cow<'static, str>,
    pub anchor: Cow<'static, str>,
    pub treemap_sum: Cow<'static, str>,
    pub venn_intersect: Cow<'static, str>,
    pub railroad_open: Cow<'static, str>,
    pub railroad_close: Cow<'static, str>,
    pub outline_square: Cow<'static, str>,
    pub outline_stadium: Cow<'static, str>,
}

impl DiagramMarkerGlyphs {
    /// Resolve single-cell scatter marker for quadrant point `index` (0-based).
    ///
    /// Nerd mode (Q1a) yields 1..=10 circled digits + `A..=Z` (36 distinct single-cell marks);
    /// Unicode and Ascii yield `1..=9`, `A..=Z`, `a..=z` (61 distinct single-cell marks).
    pub fn quadrant_point(&self, index: usize) -> Option<Cow<'_, str>> {
        if let Some(circled) = &self.quadrant_circled {
            if let Some(glyph) = circled.get(index) {
                return Some(Cow::Borrowed(glyph.as_ref()));
            }
            let alpha = index - circled.len();
            if alpha < 26 {
                return Some(Cow::Owned(char::from(b'A' + alpha as u8).to_string()));
            }
            return None;
        }
        if index < 9 {
            Some(Cow::Owned(char::from(b'1' + index as u8).to_string()))
        } else if index < 35 {
            Some(Cow::Owned(char::from(b'A' + (index - 9) as u8).to_string()))
        } else if index < 61 {
            Some(Cow::Owned(
                char::from(b'a' + (index - 35) as u8).to_string(),
            ))
        } else {
            None
        }
    }

    pub fn nerd() -> Self {
        Self {
            state_start: Cow::Borrowed("●"),
            state_end: Cow::Borrowed(""),       // U+EBFA cod-record_small
            cross_circle: Cow::Borrowed("󰅚"),    // U+F015A md-close_circle_outline
            git_normal: Cow::Borrowed("●"),      // U+25CF
            git_merge: Cow::Borrowed("󰨑"),       // U+F0A11 md-rhombus_split
            git_cherry_pick: Cow::Borrowed("󰨐"), // U+F0A10 md-rhombus_medium
            git_reverse: Cow::Borrowed("󰅚"),     // U+F015A md-close_circle_outline
            git_highlight: Cow::Borrowed(""),   // U+EBFA cod-record_small
            gantt_done: Cow::Borrowed("󰄬"),      // U+F012C md-check
            gantt_active: Cow::Borrowed("󰐊"),    // U+F040A md-play
            gantt_crit: Cow::Borrowed("!"),
            gantt_milestone: Cow::Borrowed("󰨐"), // U+F0A10 md-rhombus_medium
            gantt_vert: Cow::Borrowed("┆"),
            xy_series: [
                Cow::Borrowed("●"),
                Cow::Borrowed("󰨐"), // U+F0A10
                Cow::Borrowed("▲"),
                Cow::Borrowed("󱓜"), // U+F14DC
                Cow::Borrowed("○"),
                Cow::Borrowed("󰚷"), // U+F06B7
                Cow::Borrowed("■"),
                Cow::Borrowed("□"),
                Cow::Borrowed("󰨑"), // U+F0A11
            ],
            xy_collision: Cow::Borrowed("󰫢"), // U+F0AE2 md-star_four_points
            mindmap_root: Cow::Borrowed(""), // U+EBFA cod-record_small
            mindmap_bang: Cow::Borrowed("󰫢"), // U+F0AE2 md-star_four_points
            mindmap_circle: Cow::Borrowed("○"),
            mindmap_square: Cow::Borrowed("□"),
            mindmap_cloud: Cow::Borrowed(""), // U+EBAA cod-cloud
            mindmap_hex: Cow::Borrowed("󰋙"),   // U+F02D9 md-hexagon_outline
            quadrant_circled: Some([
                Cow::Borrowed("󰲡"), // U+F0CA1 md-numeric_1_circle_outline
                Cow::Borrowed("󰲣"), // U+F0CA3 md-numeric_2_circle_outline
                Cow::Borrowed("󰲥"), // U+F0CA5 md-numeric_3_circle_outline
                Cow::Borrowed("󰲧"), // U+F0CA7 md-numeric_4_circle_outline
                Cow::Borrowed("󰲩"), // U+F0CA9 md-numeric_5_circle_outline
                Cow::Borrowed("󰲫"), // U+F0CAB md-numeric_6_circle_outline
                Cow::Borrowed("󰲭"), // U+F0CAD md-numeric_7_circle_outline
                Cow::Borrowed("󰲯"), // U+F0CAF md-numeric_8_circle_outline
                Cow::Borrowed("󰲱"), // U+F0CB1 md-numeric_9_circle_outline
                Cow::Borrowed("󰿭"), // U+F0FED md-numeric_10_circle_outline
            ]),
            quadrant_fallback: Cow::Borrowed("󰨐"), // U+F0A10 md-rhombus_medium
            quadrant_collision: Cow::Borrowed(""), // U+EBFA cod-record_small
            score_filled: Cow::Borrowed("●"),
            score_empty: Cow::Borrowed("○"),
            anchor: Cow::Borrowed("󰨐"),         // U+F0A10 md-rhombus_medium
            treemap_sum: Cow::Borrowed("󰒠"),    // U+F04A0 md-sigma
            venn_intersect: Cow::Borrowed("󰝹"), // U+F0779 md-set_center
            railroad_open: Cow::Borrowed("❬"),  // U+276C
            railroad_close: Cow::Borrowed("❭"), // U+276D
            outline_square: Cow::Borrowed("▪"),
            outline_stadium: Cow::Borrowed("○"),
        }
    }

    pub fn unicode() -> Self {
        Self {
            state_start: Cow::Borrowed("●"),
            state_end: Cow::Borrowed("◉"),
            cross_circle: Cow::Borrowed("×"),
            git_normal: Cow::Borrowed("●"),
            git_merge: Cow::Borrowed("◊"),
            git_cherry_pick: Cow::Borrowed("◆"),
            git_reverse: Cow::Borrowed("×"),
            git_highlight: Cow::Borrowed("◉"),
            gantt_done: Cow::Borrowed("✓"),
            gantt_active: Cow::Borrowed("►"),
            gantt_crit: Cow::Borrowed("!"),
            gantt_milestone: Cow::Borrowed("◆"),
            gantt_vert: Cow::Borrowed("┆"),
            xy_series: [
                Cow::Borrowed("●"),
                Cow::Borrowed("◆"),
                Cow::Borrowed("▲"),
                Cow::Borrowed("◊"),
                Cow::Borrowed("○"),
                Cow::Borrowed("^"),
                Cow::Borrowed("■"),
                Cow::Borrowed("□"),
                Cow::Borrowed("+"),
            ],
            xy_collision: Cow::Borrowed("*"),
            mindmap_root: Cow::Borrowed("◉"),
            mindmap_bang: Cow::Borrowed("*"),
            mindmap_circle: Cow::Borrowed("○"),
            mindmap_square: Cow::Borrowed("□"),
            mindmap_cloud: Cow::Borrowed("~"),
            mindmap_hex: Cow::Borrowed("◊"),
            quadrant_circled: None,
            quadrant_fallback: Cow::Borrowed("◆"),
            quadrant_collision: Cow::Borrowed("*"),
            score_filled: Cow::Borrowed("●"),
            score_empty: Cow::Borrowed("○"),
            anchor: Cow::Borrowed("◆"),
            treemap_sum: Cow::Borrowed("Σ"),
            venn_intersect: Cow::Borrowed("∩"),
            railroad_open: Cow::Borrowed("‹"),
            railroad_close: Cow::Borrowed("›"),
            outline_square: Cow::Borrowed("▪"),
            outline_stadium: Cow::Borrowed("○"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            state_start: Cow::Borrowed("*"),
            state_end: Cow::Borrowed("@"),
            cross_circle: Cow::Borrowed("x"),
            git_normal: Cow::Borrowed("o"),
            git_merge: Cow::Borrowed("M"),
            git_cherry_pick: Cow::Borrowed("*"),
            git_reverse: Cow::Borrowed("x"),
            git_highlight: Cow::Borrowed("@"),
            gantt_done: Cow::Borrowed("v"),
            gantt_active: Cow::Borrowed(">"),
            gantt_crit: Cow::Borrowed("!"),
            gantt_milestone: Cow::Borrowed("*"),
            gantt_vert: Cow::Borrowed(":"),
            xy_series: [
                Cow::Borrowed("o"),
                Cow::Borrowed("x"),
                Cow::Borrowed("^"),
                Cow::Borrowed("v"),
                Cow::Borrowed("+"),
                Cow::Borrowed("@"),
                Cow::Borrowed("D"),
                Cow::Borrowed("S"),
                Cow::Borrowed("M"),
            ],
            xy_collision: Cow::Borrowed("*"),
            mindmap_root: Cow::Borrowed("@"),
            mindmap_bang: Cow::Borrowed("*"),
            mindmap_circle: Cow::Borrowed("o"),
            mindmap_square: Cow::Borrowed("[]"),
            mindmap_cloud: Cow::Borrowed("[Cloud]"),
            mindmap_hex: Cow::Borrowed("<>"),
            quadrant_circled: None,
            quadrant_fallback: Cow::Borrowed("*"),
            quadrant_collision: Cow::Borrowed("*"),
            score_filled: Cow::Borrowed("*"),
            score_empty: Cow::Borrowed("o"),
            anchor: Cow::Borrowed("*"),
            treemap_sum: Cow::Borrowed("Sum"),
            venn_intersect: Cow::Borrowed("&"),
            railroad_open: Cow::Borrowed("<"),
            railroad_close: Cow::Borrowed(">"),
            outline_square: Cow::Borrowed("."),
            outline_stadium: Cow::Borrowed("o"),
        }
    }
}

/// Bar-fill, fractional block, shading, and Gantt progress-bar glyphs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramChartGlyphs {
    pub block_full: Cow<'static, str>,
    pub block_bar: [Cow<'static, str>; 8],
    pub track_shade: Cow<'static, str>,
    pub track_dot: Cow<'static, str>,
    pub xy_neg_tick: Cow<'static, str>,
    pub xy_pos_tick: Cow<'static, str>,
    pub bar_fills: [Cow<'static, str>; 9],
    pub gantt_bar_crit: Cow<'static, str>,
    pub gantt_bar_done: Cow<'static, str>,
    pub gantt_bar_active: Cow<'static, str>,
    pub gantt_bar_normal: Cow<'static, str>,
}

impl DiagramChartGlyphs {
    pub fn unicode() -> Self {
        Self {
            block_full: Cow::Borrowed("█"),
            block_bar: [
                Cow::Borrowed(" "),
                Cow::Borrowed("▏"),
                Cow::Borrowed("▎"),
                Cow::Borrowed("▍"),
                Cow::Borrowed("▌"),
                Cow::Borrowed("▋"),
                Cow::Borrowed("▊"),
                Cow::Borrowed("▉"),
            ],
            track_shade: Cow::Borrowed("░"),
            track_dot: Cow::Borrowed("·"),
            xy_neg_tick: Cow::Borrowed("▏"),
            xy_pos_tick: Cow::Borrowed("▌"),
            bar_fills: [
                Cow::Borrowed("█"),
                Cow::Borrowed("▓"),
                Cow::Borrowed("▒"),
                Cow::Borrowed("▇"),
                Cow::Borrowed("▆"),
                Cow::Borrowed("▅"),
                Cow::Borrowed("▃"),
                Cow::Borrowed("▂"),
                Cow::Borrowed("▁"),
            ],
            gantt_bar_crit: Cow::Borrowed("╋"),
            gantt_bar_done: Cow::Borrowed("▓"),
            gantt_bar_active: Cow::Borrowed("█"),
            gantt_bar_normal: Cow::Borrowed("━"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            block_full: Cow::Borrowed("#"),
            block_bar: [
                Cow::Borrowed(" "),
                Cow::Borrowed("."),
                Cow::Borrowed("."),
                Cow::Borrowed(":"),
                Cow::Borrowed(":"),
                Cow::Borrowed("="),
                Cow::Borrowed("="),
                Cow::Borrowed("#"),
            ],
            track_shade: Cow::Borrowed("."),
            track_dot: Cow::Borrowed("."),
            xy_neg_tick: Cow::Borrowed("<"),
            xy_pos_tick: Cow::Borrowed(">"),
            bar_fills: [
                Cow::Borrowed("#"),
                Cow::Borrowed("="),
                Cow::Borrowed(":"),
                Cow::Borrowed("|"),
                Cow::Borrowed("%"),
                Cow::Borrowed("$"),
                Cow::Borrowed("&"),
                Cow::Borrowed("~"),
                Cow::Borrowed(";"),
            ],
            gantt_bar_crit: Cow::Borrowed("!"),
            gantt_bar_done: Cow::Borrowed("="),
            gantt_bar_active: Cow::Borrowed("#"),
            gantt_bar_normal: Cow::Borrowed("-"),
        }
    }
}

/// Typographic punctuation, math operators, delimiters, and fallback glyphs for diagrams.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramPunctGlyphs {
    pub mid_dot: Cow<'static, str>,
    pub bullet: Cow<'static, str>,
    pub ellipsis: Cow<'static, str>,
    pub times: Cow<'static, str>,
    pub em_dash: Cow<'static, str>,
    pub en_dash: Cow<'static, str>,
    pub minus: Cow<'static, str>,
    pub guillemet_open: Cow<'static, str>,
    pub guillemet_close: Cow<'static, str>,
    pub quote_open: Cow<'static, str>,
    pub quote_close: Cow<'static, str>,
    pub chevron_open: Cow<'static, str>,
    pub chevron_close: Cow<'static, str>,
    pub fallback_char: Cow<'static, str>,
}

impl DiagramPunctGlyphs {
    pub fn unicode() -> Self {
        Self {
            mid_dot: Cow::Borrowed("·"),
            bullet: Cow::Borrowed("•"),
            ellipsis: Cow::Borrowed("…"),
            times: Cow::Borrowed("×"),
            em_dash: Cow::Borrowed("—"),
            en_dash: Cow::Borrowed("–"),
            minus: Cow::Borrowed("−"),
            guillemet_open: Cow::Borrowed("«"),
            guillemet_close: Cow::Borrowed("»"),
            quote_open: Cow::Borrowed("“"),
            quote_close: Cow::Borrowed("”"),
            chevron_open: Cow::Borrowed("‹"),
            chevron_close: Cow::Borrowed("›"),
            fallback_char: Cow::Borrowed("\u{fffd}"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            mid_dot: Cow::Borrowed("."),
            bullet: Cow::Borrowed("*"),
            ellipsis: Cow::Borrowed("~"),
            times: Cow::Borrowed("x"),
            em_dash: Cow::Borrowed("--"),
            en_dash: Cow::Borrowed("-"),
            minus: Cow::Borrowed("-"),
            guillemet_open: Cow::Borrowed("<<"),
            guillemet_close: Cow::Borrowed(">>"),
            quote_open: Cow::Borrowed("\""),
            quote_close: Cow::Borrowed("\""),
            chevron_open: Cow::Borrowed("<"),
            chevron_close: Cow::Borrowed(">"),
            fallback_char: Cow::Borrowed("?"),
        }
    }
}

/// Partial override overlay for Mermaid diagram glyph slots (single-cell sanitized).
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct DiagramOverrides {
    pub arrow_up: Option<String>,
    pub arrow_right: Option<String>,
    pub arrow_down: Option<String>,
    pub arrow_left: Option<String>,
    pub hollow_up: Option<String>,
    pub hollow_right: Option<String>,
    pub hollow_down: Option<String>,
    pub hollow_left: Option<String>,
    pub filled_diamond: Option<String>,
    pub open_diamond: Option<String>,
    pub er_crow_left: Option<String>,
    pub er_crow_right: Option<String>,
    pub er_zero: Option<String>,
    pub badge_cloud: Option<String>,
    pub badge_database: Option<String>,
    pub badge_disk: Option<String>,
    pub badge_internet: Option<String>,
    pub badge_server: Option<String>,
    pub badge_folder: Option<String>,
    pub badge_file: Option<String>,
    pub badge_hexagon: Option<String>,
    pub badge_note: Option<String>,
    pub badge_hourglass: Option<String>,
    pub badge_bolt: Option<String>,
    pub state_start: Option<String>,
    pub state_end: Option<String>,
    pub git_normal: Option<String>,
    pub git_merge: Option<String>,
    pub git_cherry_pick: Option<String>,
    pub git_reverse: Option<String>,
    pub git_highlight: Option<String>,
    pub gantt_done: Option<String>,
    pub gantt_active: Option<String>,
    pub gantt_milestone: Option<String>,
    pub xy_collision: Option<String>,
    pub quadrant_collision: Option<String>,
    pub treemap_sum: Option<String>,
    pub venn_intersect: Option<String>,
    pub railroad_open: Option<String>,
    pub railroad_close: Option<String>,
}

/// Complete resolved glyph table consumed across `src/diagram/*`.
///
/// Built-in presets (`Nerd`, `Unicode`, `Ascii`) borrow static strings with zero heap allocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagramGlyphs {
    pub style: Icons,
    pub box_draw: DiagramBoxGlyphs,
    pub arrows: DiagramArrowGlyphs,
    pub uml: DiagramUmlGlyphs,
    pub badges: DiagramBadgeGlyphs,
    pub markers: DiagramMarkerGlyphs,
    pub charts: DiagramChartGlyphs,
    pub punct: DiagramPunctGlyphs,
}

impl Default for DiagramGlyphs {
    fn default() -> Self {
        Self::builtin(Icons::default())
    }
}

impl DiagramGlyphs {
    pub fn from_pack<P: DiagramPack + ?Sized>(pack: &P) -> Self {
        pack.build_diagram()
    }

    pub fn builtin(style: Icons) -> Self {
        match style {
            Icons::Nerd => Self::nerd(),
            Icons::Unicode => Self::unicode(),
            Icons::Ascii => Self::ascii(),
        }
    }

    /// Curated Nerd Font diagram preset (A1 + S1 + E1 + I1 + M1 + Q1a).
    pub fn nerd() -> Self {
        Self {
            style: Icons::Nerd,
            box_draw: DiagramBoxGlyphs::unicode(),
            arrows: DiagramArrowGlyphs::nerd(),
            uml: DiagramUmlGlyphs::nerd(),
            badges: DiagramBadgeGlyphs::nerd(),
            markers: DiagramMarkerGlyphs::nerd(),
            charts: DiagramChartGlyphs::unicode(),
            punct: DiagramPunctGlyphs::unicode(),
        }
    }

    /// Standard Unicode fallback preset (zero Nerd Font PUA codepoints).
    pub fn unicode() -> Self {
        Self {
            style: Icons::Unicode,
            box_draw: DiagramBoxGlyphs::unicode(),
            arrows: DiagramArrowGlyphs::unicode(),
            uml: DiagramUmlGlyphs::unicode(),
            badges: DiagramBadgeGlyphs::unicode(),
            markers: DiagramMarkerGlyphs::unicode(),
            charts: DiagramChartGlyphs::unicode(),
            punct: DiagramPunctGlyphs::unicode(),
        }
    }

    /// Strict 7-bit ASCII fallback preset.
    pub fn ascii() -> Self {
        Self {
            style: Icons::Ascii,
            box_draw: DiagramBoxGlyphs::ascii(),
            arrows: DiagramArrowGlyphs::ascii(),
            uml: DiagramUmlGlyphs::ascii(),
            badges: DiagramBadgeGlyphs::ascii(),
            markers: DiagramMarkerGlyphs::ascii(),
            charts: DiagramChartGlyphs::ascii(),
            punct: DiagramPunctGlyphs::ascii(),
        }
    }

    /// Apply single-cell sanitized overrides on top of any preset.
    pub fn apply_overrides(&mut self, overrides: &DiagramOverrides) {
        apply_single_cell_slot(&mut self.arrows.up, overrides.arrow_up.as_deref());
        apply_single_cell_slot(&mut self.arrows.right, overrides.arrow_right.as_deref());
        apply_single_cell_slot(&mut self.arrows.down, overrides.arrow_down.as_deref());
        apply_single_cell_slot(&mut self.arrows.left, overrides.arrow_left.as_deref());
        apply_single_cell_slot(&mut self.uml.hollow_up, overrides.hollow_up.as_deref());
        apply_single_cell_slot(
            &mut self.uml.hollow_right,
            overrides.hollow_right.as_deref(),
        );
        apply_single_cell_slot(&mut self.uml.hollow_down, overrides.hollow_down.as_deref());
        apply_single_cell_slot(&mut self.uml.hollow_left, overrides.hollow_left.as_deref());
        apply_single_cell_slot(
            &mut self.uml.filled_diamond,
            overrides.filled_diamond.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.uml.open_diamond,
            overrides.open_diamond.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.uml.er_crow_left,
            overrides.er_crow_left.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.uml.er_crow_right,
            overrides.er_crow_right.as_deref(),
        );
        apply_single_cell_slot(&mut self.uml.er_zero, overrides.er_zero.as_deref());
        apply_single_cell_slot(&mut self.badges.cloud, overrides.badge_cloud.as_deref());
        apply_single_cell_slot(
            &mut self.badges.database,
            overrides.badge_database.as_deref(),
        );
        apply_single_cell_slot(&mut self.badges.disk, overrides.badge_disk.as_deref());
        apply_single_cell_slot(
            &mut self.badges.internet,
            overrides.badge_internet.as_deref(),
        );
        apply_single_cell_slot(&mut self.badges.server, overrides.badge_server.as_deref());
        apply_single_cell_slot(&mut self.badges.folder, overrides.badge_folder.as_deref());
        apply_single_cell_slot(&mut self.badges.file, overrides.badge_file.as_deref());
        apply_single_cell_slot(&mut self.badges.hexagon, overrides.badge_hexagon.as_deref());
        apply_single_cell_slot(&mut self.badges.note, overrides.badge_note.as_deref());
        apply_single_cell_slot(
            &mut self.badges.hourglass,
            overrides.badge_hourglass.as_deref(),
        );
        apply_single_cell_slot(&mut self.badges.bolt, overrides.badge_bolt.as_deref());
        apply_single_cell_slot(
            &mut self.markers.state_start,
            overrides.state_start.as_deref(),
        );
        apply_single_cell_slot(&mut self.markers.state_end, overrides.state_end.as_deref());
        apply_single_cell_slot(
            &mut self.markers.git_normal,
            overrides.git_normal.as_deref(),
        );
        apply_single_cell_slot(&mut self.markers.git_merge, overrides.git_merge.as_deref());
        apply_single_cell_slot(
            &mut self.markers.git_cherry_pick,
            overrides.git_cherry_pick.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.git_reverse,
            overrides.git_reverse.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.git_highlight,
            overrides.git_highlight.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.gantt_done,
            overrides.gantt_done.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.gantt_active,
            overrides.gantt_active.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.gantt_milestone,
            overrides.gantt_milestone.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.xy_collision,
            overrides.xy_collision.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.quadrant_collision,
            overrides.quadrant_collision.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.treemap_sum,
            overrides.treemap_sum.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.venn_intersect,
            overrides.venn_intersect.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.railroad_open,
            overrides.railroad_open.as_deref(),
        );
        apply_single_cell_slot(
            &mut self.markers.railroad_close,
            overrides.railroad_close.as_deref(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text;

    fn is_pua(ch: char) -> bool {
        matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
    }

    fn all_slots(g: &DiagramGlyphs) -> Vec<(&'static str, &str)> {
        let mut out: Vec<(&'static str, &str)> = vec![
            ("box_draw.tl", &g.box_draw.tl),
            ("box_draw.tr", &g.box_draw.tr),
            ("box_draw.bl", &g.box_draw.bl),
            ("box_draw.br", &g.box_draw.br),
            ("box_draw.h", &g.box_draw.h),
            ("box_draw.v", &g.box_draw.v),
            ("box_draw.tee_left", &g.box_draw.tee_left),
            ("box_draw.tee_right", &g.box_draw.tee_right),
            ("box_draw.tee_top", &g.box_draw.tee_top),
            ("box_draw.tee_bottom", &g.box_draw.tee_bottom),
            ("box_draw.cross", &g.box_draw.cross),
            ("box_draw.round_tl", &g.box_draw.round_tl),
            ("box_draw.round_tr", &g.box_draw.round_tr),
            ("box_draw.round_bl", &g.box_draw.round_bl),
            ("box_draw.round_br", &g.box_draw.round_br),
            ("box_draw.dbl_tl", &g.box_draw.dbl_tl),
            ("box_draw.dbl_tr", &g.box_draw.dbl_tr),
            ("box_draw.dbl_bl", &g.box_draw.dbl_bl),
            ("box_draw.dbl_br", &g.box_draw.dbl_br),
            ("box_draw.dbl_h", &g.box_draw.dbl_h),
            ("box_draw.dbl_v", &g.box_draw.dbl_v),
            ("box_draw.dbl_tee_left", &g.box_draw.dbl_tee_left),
            ("box_draw.dbl_tee_right", &g.box_draw.dbl_tee_right),
            ("box_draw.diam_tl", &g.box_draw.diam_tl),
            ("box_draw.diam_tr", &g.box_draw.diam_tr),
            ("box_draw.diam_bl", &g.box_draw.diam_bl),
            ("box_draw.diam_br", &g.box_draw.diam_br),
            ("box_draw.hex_tl", &g.box_draw.hex_tl),
            ("box_draw.hex_tr", &g.box_draw.hex_tr),
            ("box_draw.hex_bl", &g.box_draw.hex_bl),
            ("box_draw.hex_br", &g.box_draw.hex_br),
            ("box_draw.hex_tee_left", &g.box_draw.hex_tee_left),
            ("box_draw.hex_tee_right", &g.box_draw.hex_tee_right),
            ("box_draw.thick_h", &g.box_draw.thick_h),
            ("box_draw.thick_v", &g.box_draw.thick_v),
            ("box_draw.thick_v_end", &g.box_draw.thick_v_end),
            ("box_draw.dash_h", &g.box_draw.dash_h),
            ("box_draw.dash_v", &g.box_draw.dash_v),
            ("box_draw.msg_dash_h", &g.box_draw.msg_dash_h),
            ("box_draw.cap_left", &g.box_draw.cap_left),
            ("box_draw.cap_right", &g.box_draw.cap_right),
            ("box_draw.diag_up", &g.box_draw.diag_up),
            ("box_draw.diag_down", &g.box_draw.diag_down),
            ("arrows.up", &g.arrows.up),
            ("arrows.right", &g.arrows.right),
            ("arrows.down", &g.arrows.down),
            ("arrows.left", &g.arrows.left),
            ("arrows.thin_up", &g.arrows.thin_up),
            ("arrows.thin_right", &g.arrows.thin_right),
            ("arrows.thin_down", &g.arrows.thin_down),
            ("arrows.thin_left", &g.arrows.thin_left),
            ("arrows.bi_lr", &g.arrows.bi_lr),
            ("arrows.bi_ud", &g.arrows.bi_ud),
            ("arrows.double_left", &g.arrows.double_left),
            ("arrows.double_right", &g.arrows.double_right),
            ("arrows.sub_right", &g.arrows.sub_right),
            ("arrows.half_upper_right", &g.arrows.half_upper_right),
            ("arrows.half_upper_left", &g.arrows.half_upper_left),
            ("arrows.half_lower_right", &g.arrows.half_lower_right),
            ("arrows.half_lower_left", &g.arrows.half_lower_left),
            ("arrows.stick_down", &g.arrows.stick_down),
            ("arrows.stick_up", &g.arrows.stick_up),
            ("arrows.open_right", &g.arrows.open_right),
            ("arrows.open_left", &g.arrows.open_left),
            ("arrows.seq_create", &g.arrows.seq_create),
            ("arrows.seq_destroy", &g.arrows.seq_destroy),
            ("arrows.seq_central", &g.arrows.seq_central),
            ("uml.hollow_up", &g.uml.hollow_up),
            ("uml.hollow_right", &g.uml.hollow_right),
            ("uml.hollow_down", &g.uml.hollow_down),
            ("uml.hollow_left", &g.uml.hollow_left),
            ("uml.filled_diamond", &g.uml.filled_diamond),
            ("uml.open_diamond", &g.uml.open_diamond),
            ("uml.lollipop", &g.uml.lollipop),
            ("uml.cross", &g.uml.cross),
            ("uml.er_crow_left", &g.uml.er_crow_left),
            ("uml.er_crow_right", &g.uml.er_crow_right),
            ("uml.er_zero", &g.uml.er_zero),
            ("uml.er_one", &g.uml.er_one),
            ("uml.er_double_one", &g.uml.er_double_one),
            ("badges.cloud", &g.badges.cloud),
            ("badges.database", &g.badges.database),
            ("badges.disk", &g.badges.disk),
            ("badges.internet", &g.badges.internet),
            ("badges.server", &g.badges.server),
            ("badges.folder", &g.badges.folder),
            ("badges.file", &g.badges.file),
            ("badges.hexagon", &g.badges.hexagon),
            ("badges.note", &g.badges.note),
            ("badges.hourglass", &g.badges.hourglass),
            ("badges.bolt", &g.badges.bolt),
            ("badges.junction", &g.badges.junction),
            ("badges.double_square", &g.badges.double_square),
            ("badges.subproc", &g.badges.subproc),
            ("markers.state_start", &g.markers.state_start),
            ("markers.state_end", &g.markers.state_end),
            ("markers.cross_circle", &g.markers.cross_circle),
            ("markers.git_normal", &g.markers.git_normal),
            ("markers.git_merge", &g.markers.git_merge),
            ("markers.git_cherry_pick", &g.markers.git_cherry_pick),
            ("markers.git_reverse", &g.markers.git_reverse),
            ("markers.git_highlight", &g.markers.git_highlight),
            ("markers.gantt_done", &g.markers.gantt_done),
            ("markers.gantt_active", &g.markers.gantt_active),
            ("markers.gantt_crit", &g.markers.gantt_crit),
            ("markers.gantt_milestone", &g.markers.gantt_milestone),
            ("markers.gantt_vert", &g.markers.gantt_vert),
            ("markers.xy_collision", &g.markers.xy_collision),
            ("markers.mindmap_root", &g.markers.mindmap_root),
            ("markers.mindmap_bang", &g.markers.mindmap_bang),
            ("markers.mindmap_circle", &g.markers.mindmap_circle),
            ("markers.mindmap_square", &g.markers.mindmap_square),
            ("markers.mindmap_cloud", &g.markers.mindmap_cloud),
            ("markers.mindmap_hex", &g.markers.mindmap_hex),
            ("markers.quadrant_fallback", &g.markers.quadrant_fallback),
            ("markers.quadrant_collision", &g.markers.quadrant_collision),
            ("markers.score_filled", &g.markers.score_filled),
            ("markers.score_empty", &g.markers.score_empty),
            ("markers.anchor", &g.markers.anchor),
            ("markers.treemap_sum", &g.markers.treemap_sum),
            ("markers.venn_intersect", &g.markers.venn_intersect),
            ("markers.railroad_open", &g.markers.railroad_open),
            ("markers.railroad_close", &g.markers.railroad_close),
            ("markers.outline_square", &g.markers.outline_square),
            ("markers.outline_stadium", &g.markers.outline_stadium),
            ("charts.block_full", &g.charts.block_full),
            ("charts.track_shade", &g.charts.track_shade),
            ("charts.track_dot", &g.charts.track_dot),
            ("charts.xy_neg_tick", &g.charts.xy_neg_tick),
            ("charts.xy_pos_tick", &g.charts.xy_pos_tick),
            ("charts.gantt_bar_crit", &g.charts.gantt_bar_crit),
            ("charts.gantt_bar_done", &g.charts.gantt_bar_done),
            ("charts.gantt_bar_active", &g.charts.gantt_bar_active),
            ("charts.gantt_bar_normal", &g.charts.gantt_bar_normal),
            ("punct.mid_dot", &g.punct.mid_dot),
            ("punct.bullet", &g.punct.bullet),
            ("punct.ellipsis", &g.punct.ellipsis),
            ("punct.times", &g.punct.times),
            ("punct.em_dash", &g.punct.em_dash),
            ("punct.en_dash", &g.punct.en_dash),
            ("punct.minus", &g.punct.minus),
            ("punct.guillemet_open", &g.punct.guillemet_open),
            ("punct.guillemet_close", &g.punct.guillemet_close),
            ("punct.quote_open", &g.punct.quote_open),
            ("punct.quote_close", &g.punct.quote_close),
            ("punct.chevron_open", &g.punct.chevron_open),
            ("punct.chevron_close", &g.punct.chevron_close),
            ("punct.fallback_char", &g.punct.fallback_char),
        ];
        for wire in &g.box_draw.wires {
            out.push(("box_draw.wires[]", wire));
        }
        for wire in &g.box_draw.thick_wires {
            out.push(("box_draw.thick_wires[]", wire));
        }
        for s in &g.markers.xy_series {
            out.push(("markers.xy_series[]", s));
        }
        if let Some(circled) = &g.markers.quadrant_circled {
            for s in circled {
                out.push(("markers.quadrant_circled[]", s));
            }
        }
        for s in &g.charts.block_bar {
            out.push(("charts.block_bar[]", s));
        }
        for s in &g.charts.bar_fills {
            out.push(("charts.bar_fills[]", s));
        }
        out
    }

    #[test]
    fn diagram_nerd_single_cell_slots_are_strictly_width_one() {
        let g = DiagramGlyphs::nerd();
        for (name, glyph) in all_slots(&g) {
            assert_eq!(
                text::width(glyph),
                1,
                "Nerd diagram slot {name} ({glyph:?}) must be strictly 1 cell wide"
            );
        }
        for i in 0..36 {
            let mark = g.markers.quadrant_point(i).expect("0..36 defined in Nerd");
            assert_eq!(
                text::width(&mark),
                1,
                "Nerd quadrant_point({i}) ({mark:?}) must be 1 cell wide"
            );
        }
        assert!(g.markers.quadrant_point(36).is_none());
    }

    #[test]
    fn diagram_unicode_preset_has_zero_pua() {
        let g = DiagramGlyphs::unicode();
        for (name, glyph) in all_slots(&g) {
            assert!(
                !glyph.chars().any(is_pua),
                "Unicode diagram slot {name} ({glyph:?}) must not contain PUA codepoints"
            );
        }
        assert!(g.markers.quadrant_circled.is_none());
        for i in 0..61 {
            let mark = g
                .markers
                .quadrant_point(i)
                .expect("0..61 defined in Unicode");
            assert_eq!(text::width(&mark), 1);
            assert!(!mark.chars().any(is_pua));
        }
        assert!(g.markers.quadrant_point(61).is_none());
    }

    #[test]
    fn diagram_ascii_preset_is_strictly_7bit_ascii() {
        let g = DiagramGlyphs::ascii();
        for (name, glyph) in all_slots(&g) {
            assert!(
                glyph.is_ascii(),
                "Ascii diagram slot {name} ({glyph:?}) must be strictly 7-bit ASCII"
            );
            assert!(
                !glyph.is_empty(),
                "Ascii diagram slot {name} must not be empty"
            );
        }
        for i in 0..61 {
            let mark = g.markers.quadrant_point(i).expect("0..61 defined in Ascii");
            assert!(mark.is_ascii());
            assert_eq!(text::width(&mark), 1);
        }
    }

    #[test]
    fn diagram_overrides_sanitize_and_apply() {
        let mut g = DiagramGlyphs::nerd();
        g.apply_overrides(&DiagramOverrides {
            arrow_up: Some("󰍠\n".into()),
            arrow_right: Some("󰍟".into()),
            // Multi-cell and double-wide CJK overrides must be rejected.
            arrow_down: Some("vv".into()),
            arrow_left: Some("中".into()),
            badge_cloud: Some("󰅟".into()),
            badge_server: Some("".into()),
            git_merge: Some("󰘭".into()),
            railroad_open: Some("<".into()),
            railroad_close: Some(">".into()),
            ..DiagramOverrides::default()
        });
        assert_eq!(g.arrows.up, "󰍠");
        assert_eq!(g.arrows.right, "󰍟");
        assert_eq!(g.arrows.down, "▼");
        assert_eq!(g.arrows.left, "◄");
        assert_eq!(g.badges.cloud, "󰅟");
        assert_eq!(g.badges.server, "󰒋");
        assert_eq!(g.markers.git_merge, "󰘭");
        assert_eq!(g.markers.railroad_open, "<");
        assert_eq!(g.markers.railroad_close, ">");
    }
}
