use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::{
    config::{Config, HeadingMarkers, Icons, RuleStyle},
    text,
    theme::Role,
};

pub use crate::diagram::glyphs::{DiagramGlyphs, DiagramOverrides, DiagramPack};

/// Semantic task-list checkbox states decoupled from glyph presentation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskState {
    Todo,
    Done,
    Cancelled,
    InProgress,
    Question,
    Important,
    Deferred,
    Custom(char),
}

impl TaskState {
    pub fn from_marker(marker: Option<char>) -> Self {
        match marker {
            None => Self::Todo,
            Some('x' | 'X') => Self::Done,
            Some('-') => Self::Cancelled,
            Some('/') => Self::InProgress,
            Some('?') => Self::Question,
            Some('!') => Self::Important,
            Some('>') => Self::Deferred,
            Some(other) => Self::Custom(other),
        }
    }

    pub fn role(self) -> Role {
        match self {
            Self::Todo | Self::Cancelled | Self::Custom(_) => Role::Muted,
            Self::Done => Role::Callout(2),
            Self::InProgress | Self::Question => Role::Callout(4),
            Self::Important => Role::Callout(0),
            Self::Deferred => Role::Link,
        }
    }
}

/// Semantic callout icon families (27 callout names map onto these 15 slots).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CalloutKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
    Abstract,
    Info,
    Todo,
    Success,
    Question,
    Failure,
    Danger,
    Bug,
    Example,
    Quote,
}

/// Semantic link destination kinds for hover summaries and link pickers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkKind {
    External,
    Source,
    Document,
    Anchor,
    Footnote,
    Other,
}

/// Semantic block header kinds (code, diff, diagrams, math, frontmatter).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderKind {
    Code,
    Diff,
    Latex,
    Mermaid,
    Frontmatter,
}

/// Semantic UI chrome & popup title icon slots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChromeKind {
    Outline,
    Files,
    Links,
    Backlinks,
    Search,
    Help,
    Footnote,
    Spoiler,
    Disambiguate,
    Review,
    CommentEdit,
    Update,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoldIcons {
    pub collapsed: Cow<'static, str>,
    pub expanded: Cow<'static, str>,
    pub sidebar_folded: Cow<'static, str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskIcons {
    pub todo: Cow<'static, str>,
    pub done: Cow<'static, str>,
    pub cancelled: Cow<'static, str>,
    pub in_progress: Cow<'static, str>,
    pub question: Cow<'static, str>,
    pub important: Cow<'static, str>,
    pub deferred: Cow<'static, str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaIcons {
    pub image: Cow<'static, str>,
    pub embed: Cow<'static, str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkIcons {
    pub external: Cow<'static, str>,
    pub source: Cow<'static, str>,
    pub document: Cow<'static, str>,
    pub anchor: Cow<'static, str>,
    pub fallback: Cow<'static, str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HeaderIcons {
    pub code: Cow<'static, str>,
    pub diff: Cow<'static, str>,
    pub latex: Cow<'static, str>,
    pub mermaid: Cow<'static, str>,
    pub frontmatter: Cow<'static, str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChromeIcons {
    pub outline: Cow<'static, str>,
    pub files: Cow<'static, str>,
    pub links: Cow<'static, str>,
    pub backlinks: Cow<'static, str>,
    pub search: Cow<'static, str>,
    pub help: Cow<'static, str>,
    pub footnote: Cow<'static, str>,
    pub spoiler: Cow<'static, str>,
    pub disambiguate: Cow<'static, str>,
    pub review: Cow<'static, str>,
    pub comment_edit: Cow<'static, str>,
    pub update: Cow<'static, str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CalloutIcons {
    pub note: Cow<'static, str>,
    pub tip: Cow<'static, str>,
    pub important: Cow<'static, str>,
    pub warning: Cow<'static, str>,
    pub caution: Cow<'static, str>,
    pub abstract_: Cow<'static, str>,
    pub info: Cow<'static, str>,
    pub todo: Cow<'static, str>,
    pub success: Cow<'static, str>,
    pub question: Cow<'static, str>,
    pub failure: Cow<'static, str>,
    pub danger: Cow<'static, str>,
    pub bug: Cow<'static, str>,
    pub example: Cow<'static, str>,
    pub quote: Cow<'static, str>,
}

/// Structural box-drawing glyphs for tables, cards, rules, sidebars, and popups.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoxGlyphs {
    pub top_left: Cow<'static, str>,
    pub top_right: Cow<'static, str>,
    pub bottom_left: Cow<'static, str>,
    pub bottom_right: Cow<'static, str>,
    pub horizontal: Cow<'static, str>,
    pub heavy_horizontal: Cow<'static, str>,
    pub dashed_horizontal: Cow<'static, str>,
    pub dotted_horizontal: Cow<'static, str>,
    pub vertical: Cow<'static, str>,
    pub tee_left: Cow<'static, str>,
    pub tee_right: Cow<'static, str>,
    pub tee_top: Cow<'static, str>,
    pub tee_bottom: Cow<'static, str>,
    pub cross: Cow<'static, str>,
}

impl BoxGlyphs {
    pub fn unicode() -> Self {
        Self {
            top_left: Cow::Borrowed("╭"),
            top_right: Cow::Borrowed("╮"),
            bottom_left: Cow::Borrowed("╰"),
            bottom_right: Cow::Borrowed("╯"),
            horizontal: Cow::Borrowed("─"),
            heavy_horizontal: Cow::Borrowed("━"),
            dashed_horizontal: Cow::Borrowed("╌"),
            dotted_horizontal: Cow::Borrowed("┄"),
            vertical: Cow::Borrowed("│"),
            tee_left: Cow::Borrowed("├"),
            tee_right: Cow::Borrowed("┤"),
            tee_top: Cow::Borrowed("┬"),
            tee_bottom: Cow::Borrowed("┴"),
            cross: Cow::Borrowed("┼"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            top_left: Cow::Borrowed("+"),
            top_right: Cow::Borrowed("+"),
            bottom_left: Cow::Borrowed("+"),
            bottom_right: Cow::Borrowed("+"),
            horizontal: Cow::Borrowed("-"),
            heavy_horizontal: Cow::Borrowed("="),
            dashed_horizontal: Cow::Borrowed("-"),
            dotted_horizontal: Cow::Borrowed("-"),
            vertical: Cow::Borrowed("|"),
            tee_left: Cow::Borrowed("+"),
            tee_right: Cow::Borrowed("+"),
            tee_top: Cow::Borrowed("+"),
            tee_bottom: Cow::Borrowed("+"),
            cross: Cow::Borrowed("+"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewIcons {
    pub comment: Cow<'static, str>,
    pub edit: Cow<'static, str>,
    pub outdated: Cow<'static, str>,
    pub resolved: Cow<'static, str>,
}

impl ReviewIcons {
    pub fn nerd() -> Self {
        Self {
            comment: Cow::Borrowed("󰆉"),
            edit: Cow::Borrowed("󱋄"),
            outdated: Cow::Borrowed("󰅾"),
            resolved: Cow::Borrowed("󰆀"),
        }
    }

    pub fn unicode() -> Self {
        Self {
            comment: Cow::Borrowed("◈"),
            edit: Cow::Borrowed("◈"),
            outdated: Cow::Borrowed("~"),
            resolved: Cow::Borrowed("✓"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            comment: Cow::Borrowed("*"),
            edit: Cow::Borrowed(">"),
            outdated: Cow::Borrowed("~"),
            resolved: Cow::Borrowed("v"),
        }
    }
}

/// Partial override overlay for review icons (`IconSet::review`).
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ReviewIconOverrides {
    pub comment: Option<String>,
    pub edit: Option<String>,
    pub outdated: Option<String>,
    pub resolved: Option<String>,
}

/// Vertical rails, hairlines, and shading glyphs for quotes, callouts, chrome, and spoilers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RailGlyphs {
    pub quote: Cow<'static, str>,
    pub callout: Cow<'static, str>,
    pub frontmatter: Cow<'static, str>,
    pub clean_cursor: Cow<'static, str>,
    pub scrollbar_track: Cow<'static, str>,
    pub h2_hairline: Cow<'static, str>,
    pub spoiler_shade: Cow<'static, str>,
    pub review: Cow<'static, str>,
    pub review_edit: Cow<'static, str>,
}

impl RailGlyphs {
    pub fn unicode() -> Self {
        Self {
            quote: Cow::Borrowed("▎"),
            callout: Cow::Borrowed("┃"),
            frontmatter: Cow::Borrowed("│"),
            clean_cursor: Cow::Borrowed("▏"),
            scrollbar_track: Cow::Borrowed("▏"),
            h2_hairline: Cow::Borrowed("▔"),
            spoiler_shade: Cow::Borrowed("░"),
            review: Cow::Borrowed("▎"),
            review_edit: Cow::Borrowed("┃"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            quote: Cow::Borrowed("|"),
            callout: Cow::Borrowed("|"),
            frontmatter: Cow::Borrowed("|"),
            clean_cursor: Cow::Borrowed("|"),
            scrollbar_track: Cow::Borrowed("|"),
            h2_hairline: Cow::Borrowed("-"),
            spoiler_shade: Cow::Borrowed("#"),
            review: Cow::Borrowed("|"),
            review_edit: Cow::Borrowed("|"),
        }
    }
}

/// Typographic separators, punctuation, arrows, and fallback markers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypoGlyphs {
    pub mid_dot: Cow<'static, str>,
    pub fold_dots: Cow<'static, str>,
    pub ellipsis: Cow<'static, str>,
    pub breadcrumb_sep: Cow<'static, str>,
    pub quote_inline: Cow<'static, str>,
    pub em_dash: Cow<'static, str>,
    pub en_dash: Cow<'static, str>,
    pub arrow_up: Cow<'static, str>,
    pub arrow_down: Cow<'static, str>,
    pub footnote_fallback: Cow<'static, str>,
}

impl TypoGlyphs {
    pub fn unicode() -> Self {
        Self {
            mid_dot: Cow::Borrowed("·"),
            fold_dots: Cow::Borrowed("···"),
            ellipsis: Cow::Borrowed("…"),
            breadcrumb_sep: Cow::Borrowed("›"),
            quote_inline: Cow::Borrowed("›"),
            em_dash: Cow::Borrowed("—"),
            en_dash: Cow::Borrowed("–"),
            arrow_up: Cow::Borrowed("↑"),
            arrow_down: Cow::Borrowed("↓"),
            footnote_fallback: Cow::Borrowed("¹"),
        }
    }

    pub fn ascii() -> Self {
        Self {
            mid_dot: Cow::Borrowed("."),
            fold_dots: Cow::Borrowed("..."),
            ellipsis: Cow::Borrowed("~"),
            breadcrumb_sep: Cow::Borrowed(">"),
            quote_inline: Cow::Borrowed(">"),
            em_dash: Cow::Borrowed("-"),
            en_dash: Cow::Borrowed("-"),
            arrow_up: Cow::Borrowed("^"),
            arrow_down: Cow::Borrowed("v"),
            footnote_fallback: Cow::Borrowed("1"),
        }
    }
}

/// Partial override overlay for box-drawing glyphs (`IconSet::box_chars`).
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct BoxGlyphOverrides {
    pub top_left: Option<String>,
    pub top_right: Option<String>,
    pub bottom_left: Option<String>,
    pub bottom_right: Option<String>,
    pub horizontal: Option<String>,
    pub heavy_horizontal: Option<String>,
    pub dashed_horizontal: Option<String>,
    pub dotted_horizontal: Option<String>,
    pub vertical: Option<String>,
    pub tee_left: Option<String>,
    pub tee_right: Option<String>,
    pub tee_top: Option<String>,
    pub tee_bottom: Option<String>,
    pub cross: Option<String>,
}

/// Partial override overlay for rail, hairline, and shading glyphs (`IconSet::rails`).
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct RailGlyphOverrides {
    pub quote: Option<String>,
    pub callout: Option<String>,
    pub frontmatter: Option<String>,
    pub clean_cursor: Option<String>,
    pub scrollbar_track: Option<String>,
    pub h2_hairline: Option<String>,
    pub spoiler_shade: Option<String>,
    pub review: Option<String>,
    pub review_edit: Option<String>,
}

/// Partial override overlay for typographic separators, arrows, and fallbacks (`IconSet::typo`).
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct TypoGlyphOverrides {
    pub mid_dot: Option<String>,
    pub fold_dots: Option<String>,
    pub ellipsis: Option<String>,
    pub breadcrumb_sep: Option<String>,
    pub quote_inline: Option<String>,
    pub em_dash: Option<String>,
    pub en_dash: Option<String>,
    pub arrow_up: Option<String>,
    pub arrow_down: Option<String>,
    pub footnote_fallback: Option<String>,
}

/// Pluggable provider interface for built-in and future custom icon packs.
pub trait IconPack {
    fn build(&self, headings: HeadingMarkers) -> IconSet;
}

impl IconPack for Icons {
    fn build(&self, headings: HeadingMarkers) -> IconSet {
        IconSet::builtin(*self, headings)
    }
}

/// Partial override overlay for future user-defined / custom icon packs.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct IconOverrides {
    pub fold_collapsed: Option<String>,
    pub fold_expanded: Option<String>,
    pub sidebar_folded: Option<String>,
    pub selected_rail: Option<String>,
    pub headings: Option<[String; 6]>,
    pub bullets: Option<[String; 4]>,
    pub table_card: Option<String>,
    pub media_image: Option<String>,
    pub media_embed: Option<String>,
    pub code_wrap: Option<String>,
    pub code_overflow: Option<String>,
    pub rule_diamond: Option<String>,
    pub rule_dot: Option<String>,
    pub scrollbar_hit: Option<String>,
    pub box_chars: Option<BoxGlyphOverrides>,
    pub rails: Option<RailGlyphOverrides>,
    pub typo: Option<TypoGlyphOverrides>,
    pub review: Option<ReviewIconOverrides>,
    pub diagram: Option<DiagramOverrides>,
}

/// Resolved icon set consumed uniformly across document, layout, and TUI chrome.
///
/// Built-in presets (`Nerd`, `Unicode`, `Ascii`) borrow static strings with zero heap
/// allocations, while custom packs or partial overlays can populate `Cow::Owned` slots
/// without modifying any downstream callsite.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IconSet {
    pub style: Icons,
    pub fold: FoldIcons,
    pub selected_rail: Cow<'static, str>,
    pub headings: [Cow<'static, str>; 6],
    pub bullets: [Cow<'static, str>; 4],
    pub tasks: TaskIcons,
    pub table_card: Cow<'static, str>,
    pub media: MediaIcons,
    pub links: LinkIcons,
    pub headers: HeaderIcons,
    pub chrome: ChromeIcons,
    pub code_wrap: Cow<'static, str>,
    pub code_overflow: Cow<'static, str>,
    pub rule_diamond: Cow<'static, str>,
    pub rule_dot: Cow<'static, str>,
    pub scrollbar_hit: Cow<'static, str>,
    pub callouts: CalloutIcons,
    pub box_chars: BoxGlyphs,
    pub rails: RailGlyphs,
    pub typo: TypoGlyphs,
    pub review: ReviewIcons,
    pub diagram: DiagramGlyphs,
}

impl Default for IconSet {
    fn default() -> Self {
        Self::builtin(Icons::default(), HeadingMarkers::default())
    }
}

impl IconSet {
    pub fn from_config(config: &Config) -> Self {
        config.icons.build(config.heading_markers)
    }

    pub fn from_pack<P: IconPack + ?Sized>(pack: &P, headings: HeadingMarkers) -> Self {
        pack.build(headings)
    }

    pub fn builtin(style: Icons, headings: HeadingMarkers) -> Self {
        let mut set = match style {
            Icons::Nerd => Self::nerd(),
            Icons::Unicode => Self::unicode(),
            Icons::Ascii => Self::ascii(),
        };
        set.headings = heading_preset(headings, style);
        set
    }

    /// Curated Mono Nerd Font preset (1-cell glyphs verified against JetBrainsMono NF Mono + Symbols NF Mono).
    pub fn nerd() -> Self {
        Self {
            style: Icons::Nerd,
            fold: FoldIcons {
                collapsed: Cow::Borrowed("󰅂"),
                expanded: Cow::Borrowed("󰅀"),
                sidebar_folded: Cow::Borrowed("󰅂"),
            },
            selected_rail: Cow::Borrowed("▎"),
            headings: heading_preset(HeadingMarkers::default(), Icons::Nerd),
            bullets: [
                Cow::Borrowed(""),
                Cow::Borrowed(""),
                Cow::Borrowed("󰨐"),
                Cow::Borrowed("󱓜"),
            ],
            tasks: TaskIcons {
                todo: Cow::Borrowed("󰄱"),
                done: Cow::Borrowed("󰱒"),
                cancelled: Cow::Borrowed("󰅘"),
                in_progress: Cow::Borrowed("󰪡"),
                question: Cow::Borrowed("󰘥"),
                important: Cow::Borrowed("󰓎"),
                deferred: Cow::Borrowed(""),
            },
            table_card: Cow::Borrowed("󰓫"),
            media: MediaIcons {
                image: Cow::Borrowed("󰋩"),
                embed: Cow::Borrowed("󰈙"),
            },
            links: LinkIcons {
                external: Cow::Borrowed("󰏌"),
                source: Cow::Borrowed("󱀫"),
                document: Cow::Borrowed("󰈙"),
                anchor: Cow::Borrowed("󰌹"),
                fallback: Cow::Borrowed("→"),
            },
            headers: HeaderIcons {
                code: Cow::Borrowed("󰅴"),
                diff: Cow::Borrowed(""),
                latex: Cow::Borrowed("󰒠"),
                mermaid: Cow::Borrowed("󰒪"),
                frontmatter: Cow::Borrowed("󰅩"),
            },
            chrome: ChromeIcons {
                outline: Cow::Borrowed("󰠶"),
                files: Cow::Borrowed("󰈔"),
                links: Cow::Borrowed("󰌹"),
                backlinks: Cow::Borrowed("󰌹"),
                search: Cow::Borrowed("󰍉"),
                help: Cow::Borrowed(""),
                footnote: Cow::Borrowed("󰃀"),
                spoiler: Cow::Borrowed("󰛑"),
                disambiguate: Cow::Borrowed("󰌹"),
                review: Cow::Borrowed("󰆉"),
                comment_edit: Cow::Borrowed("󱋄"),
                update: Cow::Borrowed("󰚰"),
            },
            code_wrap: Cow::Borrowed("󰘍"),
            code_overflow: Cow::Borrowed("›"),
            rule_diamond: Cow::Borrowed("󰜌"),
            rule_dot: Cow::Borrowed("·"),
            scrollbar_hit: Cow::Borrowed("▪"),
            callouts: CalloutIcons {
                note: Cow::Borrowed("󰎚"),
                tip: Cow::Borrowed("󰌶"),
                important: Cow::Borrowed("󰓎"),
                warning: Cow::Borrowed("󰀪"),
                caution: Cow::Borrowed("󰳦"),
                abstract_: Cow::Borrowed("󰨸"),
                info: Cow::Borrowed("󰋽"),
                todo: Cow::Borrowed("󰄱"),
                success: Cow::Borrowed("󰄬"),
                question: Cow::Borrowed("󰘥"),
                failure: Cow::Borrowed("󰅖"),
                danger: Cow::Borrowed("󱐋"),
                bug: Cow::Borrowed("󰃤"),
                example: Cow::Borrowed("󰉹"),
                quote: Cow::Borrowed("󱆨"),
            },
            box_chars: BoxGlyphs::unicode(),
            rails: RailGlyphs::unicode(),
            typo: TypoGlyphs::unicode(),
            review: ReviewIcons::nerd(),
            diagram: DiagramGlyphs::nerd(),
        }
    }

    /// Standard Unicode fallback preset (zero Nerd Font PUA codepoints).
    pub fn unicode() -> Self {
        Self {
            style: Icons::Unicode,
            fold: FoldIcons {
                collapsed: Cow::Borrowed("▸"),
                expanded: Cow::Borrowed("▾"),
                sidebar_folded: Cow::Borrowed("▸"),
            },
            selected_rail: Cow::Borrowed("▎"),
            headings: heading_preset(HeadingMarkers::default(), Icons::Unicode),
            bullets: [
                Cow::Borrowed("●"),
                Cow::Borrowed("○"),
                Cow::Borrowed("◆"),
                Cow::Borrowed("◇"),
            ],
            tasks: TaskIcons {
                todo: Cow::Borrowed("☐"),
                done: Cow::Borrowed("☑"),
                cancelled: Cow::Borrowed("⊟"),
                in_progress: Cow::Borrowed("◒"),
                question: Cow::Borrowed("⍰"),
                important: Cow::Borrowed("◈"),
                deferred: Cow::Borrowed("▸"),
            },
            table_card: Cow::Borrowed("▤"),
            media: MediaIcons {
                image: Cow::Borrowed("[IMG]"),
                embed: Cow::Borrowed("[EMBED]"),
            },
            links: LinkIcons {
                external: Cow::Borrowed("→"),
                source: Cow::Borrowed("→"),
                document: Cow::Borrowed("→"),
                anchor: Cow::Borrowed("→"),
                fallback: Cow::Borrowed("→"),
            },
            headers: HeaderIcons {
                code: Cow::Borrowed(""),
                diff: Cow::Borrowed(""),
                latex: Cow::Borrowed(""),
                mermaid: Cow::Borrowed(""),
                frontmatter: Cow::Borrowed(""),
            },
            chrome: ChromeIcons {
                outline: Cow::Borrowed("≡"),
                files: Cow::Borrowed("→"),
                links: Cow::Borrowed("↗"),
                backlinks: Cow::Borrowed("↩"),
                search: Cow::Borrowed("/"),
                help: Cow::Borrowed("?"),
                footnote: Cow::Borrowed("§"),
                spoiler: Cow::Borrowed("…"),
                disambiguate: Cow::Borrowed("↔"),
                review: Cow::Borrowed("◈"),
                comment_edit: Cow::Borrowed("◈"),
                update: Cow::Borrowed("↑"),
            },
            code_wrap: Cow::Borrowed("↪"),
            code_overflow: Cow::Borrowed("›"),
            rule_diamond: Cow::Borrowed("◇"),
            rule_dot: Cow::Borrowed("·"),
            scrollbar_hit: Cow::Borrowed("▪"),
            callouts: CalloutIcons {
                note: Cow::Borrowed("▪"),
                tip: Cow::Borrowed("★"),
                important: Cow::Borrowed("◆"),
                warning: Cow::Borrowed("▲"),
                caution: Cow::Borrowed("!"),
                abstract_: Cow::Borrowed("≡"),
                info: Cow::Borrowed("●"),
                todo: Cow::Borrowed("☐"),
                success: Cow::Borrowed("✓"),
                question: Cow::Borrowed("?"),
                failure: Cow::Borrowed("×"),
                danger: Cow::Borrowed("!"),
                bug: Cow::Borrowed("◆"),
                example: Cow::Borrowed("◇"),
                quote: Cow::Borrowed("»"),
            },
            box_chars: BoxGlyphs::unicode(),
            rails: RailGlyphs::unicode(),
            typo: TypoGlyphs::unicode(),
            review: ReviewIcons::unicode(),
            diagram: DiagramGlyphs::unicode(),
        }
    }

    /// Strict 7-bit ASCII fallback preset.
    pub fn ascii() -> Self {
        Self {
            style: Icons::Ascii,
            fold: FoldIcons {
                collapsed: Cow::Borrowed(">"),
                expanded: Cow::Borrowed("v"),
                sidebar_folded: Cow::Borrowed(">"),
            },
            selected_rail: Cow::Borrowed("|"),
            headings: heading_preset(HeadingMarkers::default(), Icons::Ascii),
            bullets: [
                Cow::Borrowed("-"),
                Cow::Borrowed("*"),
                Cow::Borrowed("+"),
                Cow::Borrowed("."),
            ],
            tasks: TaskIcons {
                todo: Cow::Borrowed("[ ]"),
                done: Cow::Borrowed("[x]"),
                cancelled: Cow::Borrowed("[-]"),
                in_progress: Cow::Borrowed("[/]"),
                question: Cow::Borrowed("[?]"),
                important: Cow::Borrowed("[!]"),
                deferred: Cow::Borrowed("[>]"),
            },
            table_card: Cow::Borrowed("#"),
            media: MediaIcons {
                image: Cow::Borrowed("[IMG]"),
                embed: Cow::Borrowed("[EMBED]"),
            },
            links: LinkIcons {
                external: Cow::Borrowed("->"),
                source: Cow::Borrowed("->"),
                document: Cow::Borrowed("->"),
                anchor: Cow::Borrowed("->"),
                fallback: Cow::Borrowed("->"),
            },
            headers: HeaderIcons {
                code: Cow::Borrowed(""),
                diff: Cow::Borrowed(""),
                latex: Cow::Borrowed(""),
                mermaid: Cow::Borrowed(""),
                frontmatter: Cow::Borrowed(""),
            },
            chrome: ChromeIcons {
                outline: Cow::Borrowed(""),
                files: Cow::Borrowed(""),
                links: Cow::Borrowed(""),
                backlinks: Cow::Borrowed(""),
                search: Cow::Borrowed(""),
                help: Cow::Borrowed(""),
                footnote: Cow::Borrowed(""),
                spoiler: Cow::Borrowed(""),
                disambiguate: Cow::Borrowed(""),
                review: Cow::Borrowed("*"),
                comment_edit: Cow::Borrowed(">"),
                update: Cow::Borrowed("*"),
            },
            code_wrap: Cow::Borrowed(">"),
            code_overflow: Cow::Borrowed(">"),
            rule_diamond: Cow::Borrowed("*"),
            rule_dot: Cow::Borrowed("."),
            scrollbar_hit: Cow::Borrowed("*"),
            callouts: CalloutIcons {
                note: Cow::Borrowed("i"),
                tip: Cow::Borrowed("+"),
                important: Cow::Borrowed("!"),
                warning: Cow::Borrowed("!"),
                caution: Cow::Borrowed("!"),
                abstract_: Cow::Borrowed("="),
                info: Cow::Borrowed("i"),
                todo: Cow::Borrowed("-"),
                success: Cow::Borrowed("+"),
                question: Cow::Borrowed("?"),
                failure: Cow::Borrowed("x"),
                danger: Cow::Borrowed("!"),
                bug: Cow::Borrowed("!"),
                example: Cow::Borrowed("*"),
                quote: Cow::Borrowed(">"),
            },
            box_chars: BoxGlyphs::ascii(),
            rails: RailGlyphs::ascii(),
            typo: TypoGlyphs::ascii(),
            review: ReviewIcons::ascii(),
            diagram: DiagramGlyphs::ascii(),
        }
    }

    /// Apply sanitized overrides on top of any preset (foundation for future custom icon sets).
    pub fn apply_overrides(&mut self, overrides: &IconOverrides) {
        apply_slot(&mut self.fold.collapsed, overrides.fold_collapsed.as_deref());
        apply_slot(&mut self.fold.expanded, overrides.fold_expanded.as_deref());
        apply_slot(
            &mut self.fold.sidebar_folded,
            overrides.sidebar_folded.as_deref(),
        );
        apply_single_cell_slot(&mut self.selected_rail, overrides.selected_rail.as_deref());
        if let Some(headings) = &overrides.headings {
            for (slot, custom) in self.headings.iter_mut().zip(headings) {
                apply_slot(slot, Some(custom.as_str()));
            }
        }
        if let Some(bullets) = &overrides.bullets {
            for (slot, custom) in self.bullets.iter_mut().zip(bullets) {
                apply_slot(slot, Some(custom.as_str()));
            }
        }
        apply_slot(&mut self.table_card, overrides.table_card.as_deref());
        apply_slot(&mut self.media.image, overrides.media_image.as_deref());
        apply_slot(&mut self.media.embed, overrides.media_embed.as_deref());
        apply_slot(&mut self.code_wrap, overrides.code_wrap.as_deref());
        apply_single_cell_slot(&mut self.code_overflow, overrides.code_overflow.as_deref());
        apply_slot(&mut self.rule_diamond, overrides.rule_diamond.as_deref());
        apply_slot(&mut self.rule_dot, overrides.rule_dot.as_deref());
        apply_single_cell_slot(&mut self.scrollbar_hit, overrides.scrollbar_hit.as_deref());
        if let Some(bx) = &overrides.box_chars {
            apply_single_cell_slot(&mut self.box_chars.top_left, bx.top_left.as_deref());
            apply_single_cell_slot(&mut self.box_chars.top_right, bx.top_right.as_deref());
            apply_single_cell_slot(&mut self.box_chars.bottom_left, bx.bottom_left.as_deref());
            apply_single_cell_slot(&mut self.box_chars.bottom_right, bx.bottom_right.as_deref());
            apply_single_cell_slot(&mut self.box_chars.horizontal, bx.horizontal.as_deref());
            apply_single_cell_slot(
                &mut self.box_chars.heavy_horizontal,
                bx.heavy_horizontal.as_deref(),
            );
            apply_single_cell_slot(
                &mut self.box_chars.dashed_horizontal,
                bx.dashed_horizontal.as_deref(),
            );
            apply_single_cell_slot(
                &mut self.box_chars.dotted_horizontal,
                bx.dotted_horizontal.as_deref(),
            );
            apply_single_cell_slot(&mut self.box_chars.vertical, bx.vertical.as_deref());
            apply_single_cell_slot(&mut self.box_chars.tee_left, bx.tee_left.as_deref());
            apply_single_cell_slot(&mut self.box_chars.tee_right, bx.tee_right.as_deref());
            apply_single_cell_slot(&mut self.box_chars.tee_top, bx.tee_top.as_deref());
            apply_single_cell_slot(&mut self.box_chars.tee_bottom, bx.tee_bottom.as_deref());
            apply_single_cell_slot(&mut self.box_chars.cross, bx.cross.as_deref());
        }
        if let Some(rails) = &overrides.rails {
            apply_single_cell_slot(&mut self.rails.quote, rails.quote.as_deref());
            apply_single_cell_slot(&mut self.rails.callout, rails.callout.as_deref());
            apply_single_cell_slot(&mut self.rails.frontmatter, rails.frontmatter.as_deref());
            apply_single_cell_slot(&mut self.rails.clean_cursor, rails.clean_cursor.as_deref());
            apply_single_cell_slot(
                &mut self.rails.scrollbar_track,
                rails.scrollbar_track.as_deref(),
            );
            apply_single_cell_slot(&mut self.rails.h2_hairline, rails.h2_hairline.as_deref());
            apply_single_cell_slot(
                &mut self.rails.spoiler_shade,
                rails.spoiler_shade.as_deref(),
            );
            apply_single_cell_slot(&mut self.rails.review, rails.review.as_deref());
            apply_single_cell_slot(&mut self.rails.review_edit, rails.review_edit.as_deref());
        }
        if let Some(review) = &overrides.review {
            apply_single_cell_slot(&mut self.review.comment, review.comment.as_deref());
            apply_single_cell_slot(&mut self.review.edit, review.edit.as_deref());
            apply_single_cell_slot(&mut self.review.outdated, review.outdated.as_deref());
            apply_single_cell_slot(&mut self.review.resolved, review.resolved.as_deref());
        }
        if let Some(typo) = &overrides.typo {
            apply_single_cell_slot(&mut self.typo.mid_dot, typo.mid_dot.as_deref());
            apply_slot(&mut self.typo.fold_dots, typo.fold_dots.as_deref());
            apply_single_cell_slot(&mut self.typo.ellipsis, typo.ellipsis.as_deref());
            apply_single_cell_slot(
                &mut self.typo.breadcrumb_sep,
                typo.breadcrumb_sep.as_deref(),
            );
            apply_single_cell_slot(&mut self.typo.quote_inline, typo.quote_inline.as_deref());
            apply_single_cell_slot(&mut self.typo.em_dash, typo.em_dash.as_deref());
            apply_single_cell_slot(&mut self.typo.en_dash, typo.en_dash.as_deref());
            apply_single_cell_slot(&mut self.typo.arrow_up, typo.arrow_up.as_deref());
            apply_single_cell_slot(&mut self.typo.arrow_down, typo.arrow_down.as_deref());
            apply_single_cell_slot(
                &mut self.typo.footnote_fallback,
                typo.footnote_fallback.as_deref(),
            );
        }
        if let Some(diagram) = &overrides.diagram {
            self.diagram.apply_overrides(diagram);
        }
    }

    pub fn heading(&self, level: u8) -> &str {
        self.headings[usize::from(level.saturating_sub(1)).min(5)].as_ref()
    }

    pub fn bullet(&self, depth: usize) -> &str {
        self.bullets[depth % 4].as_ref()
    }

    /// Rendered unordered bullet prefix including trailing space.
    pub fn bullet_prefix(&self, depth: usize) -> String {
        format!("{} ", self.bullet(depth))
    }

    /// Visual cell width of a blanked continuation line under a bullet item.
    pub fn bullet_indent_width(&self, depth: usize) -> usize {
        text::width(self.bullet(depth)) + 1
    }

    pub fn rule_ornament(&self, style: RuleStyle) -> String {
        let mark = match style {
            RuleStyle::Diamond => self.rule_diamond.as_ref(),
            RuleStyle::Dot | RuleStyle::Tapered => self.rule_dot.as_ref(),
        };
        format!("  {mark}  ")
    }

    /// Fold pill separator (e.g. `"  ···  "` or `"  ...  "`).
    pub fn fold_separator(&self) -> String {
        format!("  {}  ", self.typo.fold_dots)
    }

    /// Render a preset-aware footnote mark (Unicode superscript in Nerd/Unicode,
    /// strictly 7-bit ASCII bracketed mark `[1]` in Ascii mode).
    pub fn footnote_mark(&self, label: &str) -> String {
        if self.style == Icons::Ascii {
            let clean: String = label.chars().filter(|c| c.is_ascii()).collect();
            if clean.is_empty() {
                format!("[{}]", self.typo.footnote_fallback)
            } else {
                format!("[{clean}]")
            }
        } else {
            text::superscript(label)
                .unwrap_or_else(|| self.typo.footnote_fallback.as_ref().to_owned())
        }
    }

    /// Format a semantic image or embed placeholder using the active icon set.
    pub fn format_media(&self, media: &text::MediaKind) -> String {
        match media {
            text::MediaKind::Image { alt, url } => text::safe(&format!(
                "{} {} {} {url}",
                self.media.image,
                if alt.is_empty() { "Image" } else { alt },
                self.typo.em_dash,
            )),
            text::MediaKind::EmbedImage { label } => {
                text::safe(&format!("{} {label}", self.media.image))
            }
            text::MediaKind::EmbedDoc { label } => {
                text::safe(&format!("{} {label}", self.media.embed))
            }
        }
    }

    pub fn task(&self, state: TaskState) -> Cow<'_, str> {
        match state {
            TaskState::Todo => Cow::Borrowed(self.tasks.todo.as_ref()),
            TaskState::Done => Cow::Borrowed(self.tasks.done.as_ref()),
            TaskState::Cancelled => Cow::Borrowed(self.tasks.cancelled.as_ref()),
            TaskState::InProgress => Cow::Borrowed(self.tasks.in_progress.as_ref()),
            TaskState::Question => Cow::Borrowed(self.tasks.question.as_ref()),
            TaskState::Important => Cow::Borrowed(self.tasks.important.as_ref()),
            TaskState::Deferred => Cow::Borrowed(self.tasks.deferred.as_ref()),
            TaskState::Custom(ch) => Cow::Owned(format!("[{ch}]")),
        }
    }

    /// Rendered task prefix including trailing space (e.g. `"󰄱 "` or `"[ ] "`).
    pub fn task_prefix(&self, state: TaskState) -> String {
        format!("{} ", self.task(state))
    }

    /// Visual cell width of a blanked continuation line under a task item.
    pub fn task_indent_width(&self, state: TaskState) -> usize {
        text::width(&self.task(state)) + 1
    }

    pub fn callout(&self, kind: CalloutKind) -> &str {
        match kind {
            CalloutKind::Note => self.callouts.note.as_ref(),
            CalloutKind::Tip => self.callouts.tip.as_ref(),
            CalloutKind::Important => self.callouts.important.as_ref(),
            CalloutKind::Warning => self.callouts.warning.as_ref(),
            CalloutKind::Caution => self.callouts.caution.as_ref(),
            CalloutKind::Abstract => self.callouts.abstract_.as_ref(),
            CalloutKind::Info => self.callouts.info.as_ref(),
            CalloutKind::Todo => self.callouts.todo.as_ref(),
            CalloutKind::Success => self.callouts.success.as_ref(),
            CalloutKind::Question => self.callouts.question.as_ref(),
            CalloutKind::Failure => self.callouts.failure.as_ref(),
            CalloutKind::Danger => self.callouts.danger.as_ref(),
            CalloutKind::Bug => self.callouts.bug.as_ref(),
            CalloutKind::Example => self.callouts.example.as_ref(),
            CalloutKind::Quote => self.callouts.quote.as_ref(),
        }
    }

    pub fn link(&self, kind: LinkKind) -> &str {
        match kind {
            LinkKind::External => self.links.external.as_ref(),
            LinkKind::Source => self.links.source.as_ref(),
            LinkKind::Document => self.links.document.as_ref(),
            LinkKind::Anchor => self.links.anchor.as_ref(),
            LinkKind::Footnote => {
                if self.chrome.footnote.is_empty() {
                    self.links.fallback.as_ref()
                } else {
                    self.chrome.footnote.as_ref()
                }
            }
            LinkKind::Other => self.links.fallback.as_ref(),
        }
    }

    /// True when link kinds carry distinct semantic icons (rather than a uniform arrow).
    pub fn has_typed_links(&self) -> bool {
        self.links.external != self.links.fallback
            || self.links.source != self.links.fallback
            || self.links.anchor != self.links.fallback
    }

    pub fn header(&self, kind: HeaderKind) -> &str {
        match kind {
            HeaderKind::Code => self.headers.code.as_ref(),
            HeaderKind::Diff => self.headers.diff.as_ref(),
            HeaderKind::Latex => self.headers.latex.as_ref(),
            HeaderKind::Mermaid => self.headers.mermaid.as_ref(),
            HeaderKind::Frontmatter => self.headers.frontmatter.as_ref(),
        }
    }

    pub fn format_header(&self, kind: HeaderKind, label: &str) -> String {
        let icon = self.header(kind);
        if icon.is_empty() {
            label.to_owned()
        } else {
            format!("{icon} {label}")
        }
    }

    pub fn chrome(&self, kind: ChromeKind) -> &str {
        match kind {
            ChromeKind::Outline => self.chrome.outline.as_ref(),
            ChromeKind::Files => self.chrome.files.as_ref(),
            ChromeKind::Links => self.chrome.links.as_ref(),
            ChromeKind::Backlinks => self.chrome.backlinks.as_ref(),
            ChromeKind::Search => self.chrome.search.as_ref(),
            ChromeKind::Help => self.chrome.help.as_ref(),
            ChromeKind::Footnote => self.chrome.footnote.as_ref(),
            ChromeKind::Spoiler => self.chrome.spoiler.as_ref(),
            ChromeKind::Disambiguate => self.chrome.disambiguate.as_ref(),
            ChromeKind::Review => self.chrome.review.as_ref(),
            ChromeKind::CommentEdit => self.chrome.comment_edit.as_ref(),
            ChromeKind::Update => self.chrome.update.as_ref(),
        }
    }

    pub fn format_title(&self, kind: ChromeKind, title: &str) -> String {
        let icon = self.chrome(kind);
        if icon.is_empty() {
            title.to_owned()
        } else {
            format!("{icon} {title}")
        }
    }
}

fn heading_preset(preset: HeadingMarkers, style: Icons) -> [Cow<'static, str>; 6] {
    if style == Icons::Ascii {
        return [
            Cow::Borrowed("#"),
            Cow::Borrowed("="),
            Cow::Borrowed("*"),
            Cow::Borrowed("-"),
            Cow::Borrowed("."),
            Cow::Borrowed("."),
        ];
    }
    let (h3, h4) = match (preset, style) {
        (HeadingMarkers::Square, _) => ("■", "□"),
        (HeadingMarkers::Rounded, Icons::Nerd) => ("󱓻", "󱓼"),
        (HeadingMarkers::Rounded, _) => ("■", "□"),
        (HeadingMarkers::Diamond, Icons::Nerd) => ("󰜋", "󰜌"),
        (HeadingMarkers::Diamond, _) => ("◆", "◇"),
        (HeadingMarkers::Circle, _) => ("●", "○"),
    };
    [
        Cow::Borrowed("▌"),
        Cow::Borrowed("▎"),
        Cow::Borrowed(h3),
        Cow::Borrowed(h4),
        Cow::Borrowed("▪"),
        Cow::Borrowed("▫"),
    ]
}

fn apply_slot(target: &mut Cow<'static, str>, value: Option<&str>) {
    let Some(raw) = value else {
        return;
    };
    let clean = text::safe(raw).replace(['\n', '\r', '\t'], "");
    if !clean.is_empty() {
        *target = Cow::Owned(clean);
    }
}

pub(crate) fn apply_single_cell_slot(target: &mut Cow<'static, str>, value: Option<&str>) {
    let Some(raw) = value else {
        return;
    };
    let clean = text::safe(raw).replace(['\n', '\r', '\t'], "");
    if text::width(&clean) == 1 {
        *target = Cow::Owned(clean);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nerd_single_cell_icons_are_strictly_width_one() {
        for preset in [
            HeadingMarkers::Square,
            HeadingMarkers::Rounded,
            HeadingMarkers::Diamond,
            HeadingMarkers::Circle,
        ] {
            let icons = IconSet::builtin(Icons::Nerd, preset);
            let slots: Vec<(&str, &str)> = vec![
                ("fold.collapsed", &icons.fold.collapsed),
                ("fold.expanded", &icons.fold.expanded),
                ("fold.sidebar_folded", &icons.fold.sidebar_folded),
                ("selected_rail", &icons.selected_rail),
                ("heading.1", &icons.headings[0]),
                ("heading.2", &icons.headings[1]),
                ("heading.3", &icons.headings[2]),
                ("heading.4", &icons.headings[3]),
                ("heading.5", &icons.headings[4]),
                ("heading.6", &icons.headings[5]),
                ("bullet.0", &icons.bullets[0]),
                ("bullet.1", &icons.bullets[1]),
                ("bullet.2", &icons.bullets[2]),
                ("bullet.3", &icons.bullets[3]),
                ("task.todo", &icons.tasks.todo),
                ("task.done", &icons.tasks.done),
                ("task.cancelled", &icons.tasks.cancelled),
                ("task.in_progress", &icons.tasks.in_progress),
                ("task.question", &icons.tasks.question),
                ("task.important", &icons.tasks.important),
                ("task.deferred", &icons.tasks.deferred),
                ("table_card", &icons.table_card),
                ("media.image", &icons.media.image),
                ("media.embed", &icons.media.embed),
                ("link.external", &icons.links.external),
                ("link.source", &icons.links.source),
                ("link.document", &icons.links.document),
                ("link.anchor", &icons.links.anchor),
                ("link.fallback", &icons.links.fallback),
                ("header.code", &icons.headers.code),
                ("header.diff", &icons.headers.diff),
                ("header.latex", &icons.headers.latex),
                ("header.mermaid", &icons.headers.mermaid),
                ("header.frontmatter", &icons.headers.frontmatter),
                ("chrome.outline", &icons.chrome.outline),
                ("chrome.files", &icons.chrome.files),
                ("chrome.links", &icons.chrome.links),
                ("chrome.backlinks", &icons.chrome.backlinks),
                ("chrome.search", &icons.chrome.search),
                ("chrome.help", &icons.chrome.help),
                ("chrome.footnote", &icons.chrome.footnote),
                ("chrome.spoiler", &icons.chrome.spoiler),
                ("chrome.disambiguate", &icons.chrome.disambiguate),
                ("chrome.review", &icons.chrome.review),
                ("chrome.comment_edit", &icons.chrome.comment_edit),
                ("chrome.update", &icons.chrome.update),
                ("review.comment", &icons.review.comment),
                ("review.edit", &icons.review.edit),
                ("review.outdated", &icons.review.outdated),
                ("review.resolved", &icons.review.resolved),
                ("rails.review", &icons.rails.review),
                ("rails.review_edit", &icons.rails.review_edit),
                ("code_wrap", &icons.code_wrap),
                ("rule_diamond", &icons.rule_diamond),
                ("rule_dot", &icons.rule_dot),
                ("scrollbar_hit", &icons.scrollbar_hit),
                ("callout.note", &icons.callouts.note),
                ("callout.tip", &icons.callouts.tip),
                ("callout.important", &icons.callouts.important),
                ("callout.warning", &icons.callouts.warning),
                ("callout.caution", &icons.callouts.caution),
                ("callout.abstract", &icons.callouts.abstract_),
                ("callout.info", &icons.callouts.info),
                ("callout.todo", &icons.callouts.todo),
                ("callout.success", &icons.callouts.success),
                ("callout.question", &icons.callouts.question),
                ("callout.failure", &icons.callouts.failure),
                ("callout.danger", &icons.callouts.danger),
                ("callout.bug", &icons.callouts.bug),
                ("callout.example", &icons.callouts.example),
                ("callout.quote", &icons.callouts.quote),
            ];
            for (name, glyph) in slots {
                assert_eq!(
                    text::width(glyph),
                    1,
                    "preset {preset:?} icon {name} ({glyph:?}) must be 1 cell wide"
                );
            }
        }
    }

    #[test]
    fn custom_pack_and_overrides_are_pluggable() {
        struct CustomPack;
        impl IconPack for CustomPack {
            fn build(&self, headings: HeadingMarkers) -> IconSet {
                let mut set = IconSet::builtin(Icons::Nerd, headings);
                set.apply_overrides(&IconOverrides {
                    fold_collapsed: Some("󰍟\n".into()),
                    fold_expanded: Some("󰍝".into()),
                    selected_rail: Some("┃".into()),
                    ..IconOverrides::default()
                });
                set
            }
        }
        let custom = IconSet::from_pack(&CustomPack, HeadingMarkers::Diamond);
        assert_eq!(custom.fold.collapsed, "󰍟");
        assert_eq!(custom.fold.expanded, "󰍝");
        assert_eq!(custom.selected_rail, "┃");
        assert_eq!(custom.heading(3), "󰜋");
        assert_eq!(custom.heading(4), "󰜌");
        assert_eq!(custom.bullets, ["", "", "󰨐", "󱓜"]);
        assert_eq!(custom.code_wrap, "󰘍");
    }

    #[test]
    fn deep_headings_and_unicode_chrome_are_distinct_single_cells() {
        for style in [Icons::Nerd, Icons::Unicode] {
            for preset in [HeadingMarkers::Square, HeadingMarkers::Rounded, HeadingMarkers::Diamond, HeadingMarkers::Circle] {
                let icons = IconSet::builtin(style, preset);
                assert_eq!(icons.headings[4], "▪");
                assert_eq!(icons.headings[5], "▫");
            }
        }
        let mut icons = IconSet::unicode();
        for kind in [ChromeKind::Outline, ChromeKind::Files, ChromeKind::Links,
            ChromeKind::Backlinks, ChromeKind::Search, ChromeKind::Help,
            ChromeKind::Footnote, ChromeKind::Spoiler, ChromeKind::Disambiguate,
            ChromeKind::Update] {
            assert_eq!(text::width(icons.chrome(kind)), 1);
        }
        icons.apply_overrides(&IconOverrides {
            code_overflow: Some("界".into()),
            ..IconOverrides::default()
        });
        assert_eq!(icons.code_overflow, "›");
    }

    #[test]
    fn structural_single_cell_slots_are_strictly_width_one_across_all_presets() {
        for style in [Icons::Nerd, Icons::Unicode, Icons::Ascii] {
            let icons = IconSet::builtin(style, HeadingMarkers::default());
            let slots: [(&str, &str); 31] = [
                ("code_overflow", &icons.code_overflow),
                ("box_chars.top_left", &icons.box_chars.top_left),
                ("box_chars.top_right", &icons.box_chars.top_right),
                ("box_chars.bottom_left", &icons.box_chars.bottom_left),
                ("box_chars.bottom_right", &icons.box_chars.bottom_right),
                ("box_chars.horizontal", &icons.box_chars.horizontal),
                (
                    "box_chars.heavy_horizontal",
                    &icons.box_chars.heavy_horizontal,
                ),
                (
                    "box_chars.dashed_horizontal",
                    &icons.box_chars.dashed_horizontal,
                ),
                (
                    "box_chars.dotted_horizontal",
                    &icons.box_chars.dotted_horizontal,
                ),
                ("box_chars.vertical", &icons.box_chars.vertical),
                ("box_chars.tee_left", &icons.box_chars.tee_left),
                ("box_chars.tee_right", &icons.box_chars.tee_right),
                ("box_chars.tee_top", &icons.box_chars.tee_top),
                ("box_chars.tee_bottom", &icons.box_chars.tee_bottom),
                ("box_chars.cross", &icons.box_chars.cross),
                ("rails.quote", &icons.rails.quote),
                ("rails.callout", &icons.rails.callout),
                ("rails.frontmatter", &icons.rails.frontmatter),
                ("rails.clean_cursor", &icons.rails.clean_cursor),
                ("rails.scrollbar_track", &icons.rails.scrollbar_track),
                ("rails.h2_hairline", &icons.rails.h2_hairline),
                ("rails.spoiler_shade", &icons.rails.spoiler_shade),
                ("typo.mid_dot", &icons.typo.mid_dot),
                ("typo.ellipsis", &icons.typo.ellipsis),
                ("typo.breadcrumb_sep", &icons.typo.breadcrumb_sep),
                ("typo.quote_inline", &icons.typo.quote_inline),
                ("typo.em_dash", &icons.typo.em_dash),
                ("typo.en_dash", &icons.typo.en_dash),
                ("typo.arrow_up", &icons.typo.arrow_up),
                ("typo.arrow_down", &icons.typo.arrow_down),
                ("typo.footnote_fallback", &icons.typo.footnote_fallback),
            ];
            for (name, glyph) in slots {
                assert_eq!(
                    text::width(glyph),
                    1,
                    "style {style:?} slot {name} ({glyph:?}) must be strictly 1 cell wide"
                );
                if style == Icons::Ascii {
                    assert!(
                        glyph.is_ascii(),
                        "Ascii preset slot {name} ({glyph:?}) must be 7-bit ASCII"
                    );
                }
            }
            if style == Icons::Ascii {
                assert!(icons.typo.fold_dots.is_ascii());
            }
        }
    }

    #[test]
    fn structural_overrides_apply_and_enforce_single_cell_width() {
        let mut set = IconSet::unicode();
        set.apply_overrides(&IconOverrides {
            selected_rail: Some("||".into()),
            scrollbar_hit: Some("中".into()),
            box_chars: Some(BoxGlyphOverrides {
                top_left: Some("┌\n".into()),
                horizontal: Some("═".into()),
                // Invalid: multi-cell and double-wide CJK must be rejected.
                vertical: Some("||".into()),
                cross: Some("中".into()),
                ..BoxGlyphOverrides::default()
            }),
            rails: Some(RailGlyphOverrides {
                quote: Some("│".into()),
                spoiler_shade: Some("▓".into()),
                h2_hairline: Some("".into()),
                ..RailGlyphOverrides::default()
            }),
            typo: Some(TypoGlyphOverrides {
                mid_dot: Some("•".into()),
                fold_dots: Some("---".into()),
                ellipsis: Some("...".into()), // Invalid: width 3 rejected.
                em_dash: Some("–".into()),
                ..TypoGlyphOverrides::default()
            }),
            ..IconOverrides::default()
        });
        assert_eq!(set.selected_rail, "▎");
        assert_eq!(set.scrollbar_hit, "▪");
        assert_eq!(set.box_chars.top_left, "┌");
        assert_eq!(set.box_chars.horizontal, "═");
        assert_eq!(set.box_chars.vertical, "│");
        assert_eq!(set.box_chars.cross, "┼");
        assert_eq!(set.rails.quote, "│");
        assert_eq!(set.rails.spoiler_shade, "▓");
        assert_eq!(set.rails.h2_hairline, "▔");
        assert_eq!(set.typo.mid_dot, "•");
        assert_eq!(set.typo.fold_dots, "---");
        assert_eq!(set.typo.ellipsis, "…");
        assert_eq!(set.typo.em_dash, "–");
    }
}
