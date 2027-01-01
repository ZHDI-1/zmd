# Visual System Specification (Icons, Fonts & Themes)

Read this contract before modifying `src/theme.rs`, icon tables, or `tools/ui_review.py`.

## Icons & Fonts

- **Pluggable `IconSet` architecture (`src/icons.rs`, `src/diagram/glyphs.rs`, `src/char_tables.rs`)**: All icons, structural box/rail/typography markers (`BoxGlyphs`, `RailGlyphs`, `TypoGlyphs`), and Mermaid diagram primitives (`DiagramGlyphs` via `DiagramPack` trait) route through `IconSet` (`IconPack` trait + `IconOverrides` overlay with single-cell width sanitization). Built-in presets (`Icons::Nerd` default, `Icons::Unicode`, `Icons::Ascii`) borrow static strings with zero heap allocation—making `--icons ascii` strictly 7-bit ASCII across chrome, tables, rules, spoilers, and all Mermaid v11 diagram families—and `HeadingMarkers` provides 4 curated H1–H6 presets (`square` default `▌ ▎ ■ □ ▪ ▫`, `rounded` `▌ ▎ 󱓻 󱓼 ▪ ▫`, `diamond` `▌ ▎ 󰜋 󰜌 ▪ ▫` in Nerd / `◆ ◇` in Unicode, `circle` `▌ ▎ ● ○ ▪ ▫`). Parsing/Kinsoku/bracket/entity character tables live centrally in `src/char_tables.rs`.
- **Decoupled semantic roles**: Folding uses Material chevrons (`󰅂` / `󰅀`), sidebar & popup selected rows use the flush-left vertical rail `▎`, unordered lists use 4-level Nerd Font bullets (`  󰨐 󱓜`) via semantic `Prefix::Bullet`, task lists use the light-outline Material 7-state set (`󰄱 󰱒 󰅘 󰪡 󰘥 󰓎 `) via semantic `Prefix::Task { state, shown }`, code wrap continuations use `󰘍` (`md-subdirectory_arrow_right`), `RuleStyle::Diamond` uses `󰜌`, and Auto-Cards captions use `󰓫`. Footnotes (`¹`) and spoilers (`░░░`) remain zero-noise in body prose; icons (`󰃀` / `󰛑`) appear only in hover/preview/header chrome. Mermaid diagrams (`DiagramGlyphs`, Nerd defaults A1/S1/E1/I1/M1/Q1a) decouple arrows/UML (`EdgeHead`), node badges (`NodeBadge`), architecture relations (`RelArrow`), trees/git lanes (`TreeMarker`/`LaneCell`), and quadrant points (`󰲡..󰿭` with 1-col right margin) from rendered glyphs.
- **Unicode chrome** uses one-cell symbols for outline (`≡`), files (`→`), links (`↗`), backlinks (`↩`) and help (`?`). Deep headings use `▪` and `▫` across Nerd and Unicode presets. Unwrapped code paints a transient `›` (`>` in ASCII) at the clipped right edge. The single-cell `IconOverrides::code_overflow` slot changes that marker without affecting copied text, horizontal movement, or headless output.
- **Review font stack** (`tools/install_nerdfonts.sh`):
  - Primary: `JetBrainsMono Nerd Font Mono` + `Symbols Nerd Font Mono` (with `--font normal` comparison via `JetBrainsMono Nerd Font` + `Symbols Nerd Font`).
  - CJK fallback: **`LXGW Neo ZhiSong Screen`** (`霞鹜新致宋 屏幕阅读版`).
- **Zero glyph-collision rule**:
  - Every Nerd Font icon MUST be verified against the installed TTF `cmap` and `post` tables (never guessed from memory) and visually checked in 2× HiDPI PNGs.
  - Every 1-cell icon MUST satisfy both `zmd::text::width(icon) == 1` and Python `wcwidth == 1` (enforced by `icons::tests::nerd_single_cell_icons_are_strictly_width_one`).
  - Never use symbols missing from `JetBrainsMono Nerd Font Mono` that fall back to 2-cell CJK glyphs while measuring width 1.

## Themes & Contrast

- **Orthogonal `Palette` tokens (`src/theme.rs`)**: Each theme separates `base` (`bg`, `text`, `muted`, `guide`, `code`, `zebra`), `headings` (`[Color; 6]`), and `semantic` (`danger`, `info`, `success`, `important`, `warning`, `quote`, `inline_code`), with `Surface::Delete` / `Surface::Insert` / `Surface::Highlight` derived from theme tokens rather than hardcoded RGB constants.
- **Strict isolation**: Never alter theme colors unless explicitly asked to work on themes.
- **Reference baseline**: Treat `gruvbox-light` (`Warn #9c4300`, `Quote #5c534a`, `InlineCode #af3a03`) as the calibrated baseline reference.
- **WCAG ≥ 4.5:1**: All built-in RGB palettes MUST pass `built_in_palettes_guard_normal_and_muted_contrast` across every surface (including all 6 `Surface::Callout`, `Insert`, `Delete`, `Highlight`, and `InlineCode`).
- **No `Modifier::DIM` on light themes**: Always use explicit muted foreground colors.
