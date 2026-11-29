# Visual System Specification (Icons, Fonts & Themes)

Read this contract before modifying `src/theme.rs`, icon tables, or `tools/ui_review.py`.

## Icons & Fonts

- **Mono Nerd Font default**: `Icons::Nerd` is the default (`Icons::Unicode` and `Icons::Ascii` are optional fallbacks via config and `--icons`). Design for strict **1-cell Mono Nerd Font** alignment.
- **Review font stack** (`tools/install_nerdfonts.sh`):
  - Primary: `JetBrainsMono Nerd Font Mono` + `Symbols Nerd Font Mono` (with `--font normal` comparison via `JetBrainsMono Nerd Font` + `Symbols Nerd Font`).
  - CJK fallback: **`LXGW Neo ZhiSong Screen`** (`霞鹜新致宋 屏幕阅读版`).
- **Zero glyph-collision rule**:
  - Every Nerd Font icon MUST be verified against the installed TTF `cmap` and `post` tables (never guessed from memory) and visually checked in 2× HiDPI PNGs.
  - Every 1-cell icon MUST satisfy both `zmd::text::width(icon) == 1` and Python `wcwidth == 1`.
  - Never use symbols missing from `JetBrainsMono Nerd Font Mono` that fall back to 2-cell CJK glyphs while measuring width 1.

## Themes & Contrast

- **Strict isolation**: Never alter theme colors unless explicitly asked to work on themes.
- **Reference baseline**: Treat `gruvbox-light` as a carefully tuned baseline reference.
- **WCAG ≥ 4.5:1**: All built-in RGB palettes MUST pass `built_in_palettes_guard_normal_and_muted_contrast` across every surface.
- **No `Modifier::DIM` on light themes**: Always use explicit muted foreground colors.
