use std::{collections::BTreeMap, io, path::Path};

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

macro_rules! choices {
    ($name:ident, $first:ident $(, $other:ident)*) => {
        #[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, ValueEnum)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { #[default] $first, $($other),* }
    };
}

choices!(Osc66, Auto, On, Off);
choices!(MathGlyphs, Unicode, Portable);
choices!(Alignment, Center, Left, Full);
choices!(Separators, Adaptive, Always, HeaderOnly);
choices!(TableStyle, Auto, Grid, Cards);
choices!(TableBorder, Booktabs, Minimal, Box);
choices!(CardStyle, Rule, Bands);
choices!(ListSpacing, Structural, Source, Wrapped);
choices!(RuleStyle, Tapered, Diamond, Dot);
choices!(HeadingMarkers, Square, Rounded, Diamond, Circle);
choices!(Frontmatter, Open, Closed, Hidden);
choices!(Icons, Nerd, Unicode, Ascii);
choices!(CodeWidth, Measure, Full);
choices!(CodeLinks, Reader, Editor);
choices!(CommentEditorMode, Emacs, Vim);
choices!(CheckUpdates, Auto, Off);
choices!(
    Theme,
    Auto,
    GruvboxLight,
    GruvboxDark,
    CatppuccinLatte,
    CatppuccinMocha,
    OneLight,
    GithubLight,
    Paper,
    Sepia,
    Terminal
);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub measure: usize,
    pub alignment: Alignment,
    pub org_indent: bool,
    pub section_indent: bool,
    pub section_rule: bool,
    pub indent_width: usize,
    pub list_spacing: ListSpacing,
    pub rule_style: RuleStyle,
    pub heading_markers: HeadingMarkers,
    pub pangu: bool,
    pub mouse_capture: bool,
    pub scrolloff: usize,
    pub math_glyphs: MathGlyphs,
    pub kitty_math: bool,
    pub osc66: Osc66,
    pub osc66_levels: u8,
    pub osc8: bool,
    pub probe_timeout_ms: u64,
    pub code_width: CodeWidth,
    pub code_links: CodeLinks,
    pub editor: Option<String>,
    pub subscript: bool,
    pub superscript: bool,
    pub underline: bool,
    pub smart_punctuation: bool,
    pub wikilinks_title_before_pipe: bool,
    pub greentext: bool,
    pub code_wrap: bool,
    pub line_numbers: bool,
    pub highlight_line_limit: usize,
    pub tab_width: usize,
    pub table_row_sep: Separators,
    pub table_style: TableStyle,
    pub table_border: TableBorder,
    pub max_table_width: usize,
    pub card_width: usize,
    pub card_align: Alignment,
    pub card_style: CardStyle,
    pub zebra: bool,
    pub frontmatter: Frontmatter,
    pub icons: Icons,
    pub live_reload: bool,
    pub theme: Theme,
    pub comment_editor_mode: CommentEditorMode,
    pub check_updates: CheckUpdates,
    pub keys: BTreeMap<String, String>,
    pub tmux_hook: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            measure: 96,
            alignment: Alignment::Center,
            org_indent: false,
            section_indent: true,
            section_rule: true,
            indent_width: 2,
            list_spacing: ListSpacing::Structural,
            rule_style: RuleStyle::Tapered,
            heading_markers: HeadingMarkers::Square,
            pangu: true,
            mouse_capture: false,
            scrolloff: 5,
            math_glyphs: MathGlyphs::Unicode,
            kitty_math: false,
            osc66: Osc66::Auto,
            osc66_levels: 6,
            osc8: true,
            probe_timeout_ms: 300,
            code_width: CodeWidth::Measure,
            code_links: CodeLinks::Reader,
            editor: None,
            subscript: false,
            superscript: false,
            underline: false,
            smart_punctuation: false,
            wikilinks_title_before_pipe: false,
            greentext: false,
            code_wrap: false,
            line_numbers: false,
            highlight_line_limit: 2048,
            tab_width: 4,
            table_row_sep: Separators::Adaptive,
            table_style: TableStyle::Auto,
            table_border: TableBorder::Booktabs,
            max_table_width: 240,
            card_width: 88,
            card_align: Alignment::Center,
            card_style: CardStyle::Rule,
            zebra: true,
            frontmatter: Frontmatter::Open,
            icons: Icons::Nerd,
            live_reload: true,
            theme: Theme::Auto,
            comment_editor_mode: CommentEditorMode::Emacs,
            check_updates: CheckUpdates::Auto,
            keys: BTreeMap::new(),
            tmux_hook: Vec::new(),
        }
    }
}

impl Config {
    pub fn load(explicit: Option<&Path>) -> Result<Self, Box<dyn std::error::Error>> {
        let default = dirs::config_dir().map(|p| p.join("zmd/config.toml"));
        let Some(path) = explicit.or(default.as_deref()) else {
            return Ok(Self::default());
        };
        let source =
            match crate::navigation::read_regular_file(path, crate::navigation::MAX_DOCUMENT_BYTES)
            {
                Ok(source) => source,
                Err(error) if explicit.is_none() && error.kind() == io::ErrorKind::NotFound => {
                    return Ok(Self::default());
                }
                Err(error) => return Err(format!("{}: {error}", path.display()).into()),
            };
        let mut config: Self =
            toml::from_str(&source).map_err(|error| format!("{}: {error}", path.display()))?;
        config.measure = config.measure.clamp(1, 4096);
        config.indent_width = config.indent_width.clamp(1, 16);
        config.tab_width = config.tab_width.clamp(1, 16);
        config.max_table_width = config.max_table_width.clamp(1, 4096);
        config.card_width = config.card_width.clamp(20, 4096);
        config.osc66_levels = config.osc66_levels.min(6);
        config.probe_timeout_ms = config.probe_timeout_ms.clamp(20, 3000);
        Ok(config)
    }
}
