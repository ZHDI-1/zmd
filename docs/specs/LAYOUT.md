# Layout & Interaction Specification

Read this contract before modifying `src/layout/`, `src/document/`, `src/app/`, `src/diagram/`, or `src/math/`.

## Runtime & UX Contracts

- **Pure-text by default**: No bitmap/image protocols enabled by default; preserve native selection and `tmux` copy-mode (`mouse_capture = false` by default).
- **Full keyboard Vim navigation**: Real hardware cursor, Vim motions + text objects + `y` operator combinations (`h/j/k/l` with sticky `curswant` column, unified horizontal character motion across prose/tables/code/Mermaid with automatic horizontal viewport panning + explicit `zh`/`zl` pan, `w/W/b/B/e/E/ge/gE`, `f/F/t/T/;/,/%`, `iw/aw/iW/ip/i"/i(`, `ye/ve/yiw`), and Neovim-aligned folding across headings, composite list items, `<details>`, callouts, frontmatter, and code/figure blocks.
- **Protocols**: `OSC 66` auto-probed (`auto`), `OSC 52` clipboard, `CSI ?2026h/l` synchronized paint, clean signal/panic teardown, `NO_COLOR` / 256-color fallback.
- **Zero-conflict dialects**: Standard GFM/CommonMark/Obsidian/Mermaid v11/LaTeX work out-of-the-box; conflict-prone extensions (`subscript`, `superscript`, `underline`, `smart_punctuation`, `wikilinks_title_before_pipe`, `greentext`) stay opt-in.
- **Links**: Markdown links open directly inside `zmd` with jump history (`Ctrl-O`/`Ctrl-I`); source code links default to in-reader view (`code_links = "reader"`), with optional `editor` mode supporting Neovim `+line` syntax.
- **Headless contract**: `--headless` MUST output zero ANSI escapes, zero lines exceeding `--width`, and zero trailing spaces.

## Typography & Layout Invariants

- **Single reading style**: `Classic` mode has been permanently removed. Never reintroduce heading background bands, `▄`/`▀` heading caps, or default multi-rail `│` vertical cages.
- **Headings & indentation**:
  - H1: full-width rule below; H2: 2 blank lines above with 1/8-height top micro-rule `▔` by default (`section_rule = true`, toggle `z-`); H3–H4: 1 blank line above and 1 below; H5–H6: compact (`0` below).
  - Guide-free stepped section indentation (`section_indent = true`, `org_indent = false` by default; keep `org_indent` toggleable via `zi`).
- **Lists**:
  - Top-level lists indent `+2` relative to prose; wrapped continuations hang cleanly under the first text column.
  - Default `list_spacing = "structural"`: plain sibling items stay compact (`0` blank lines), composite items with child blocks get `1` blank line, explicit source blank lines are always respected (`source` and `wrapped` remain options).
- **Cursor & gutter (`A2`)**:
  - Left cursor gutter (`▏`) stays anchored at `body_x - 2` (or wide table/card left edge) and never disappears or jumps to column 0 on blank lines.
  - Hardware cursor on blank lines stays at the contextual text column (`A2`).
- **Tables & Auto-Cards (`C2`)**:
  - Default grid border: `booktabs` (`minimal` and `box` optional). Stay within prose `measure` first (soft-cap `Narrative` columns); break out & center only for genuinely multi-column tables.
  - Content-Aware Auto-Cards (`table_style = "auto"`, toggle `T`): auto-switch dense multi-column prose tables or narrow-overflow tables to Card View (`rule` default, `bands` via `zK`).
  - **C2 caption**: bold primary column left-aligned with card titles; muted metadata right-aligned and indented 2 cols to align with `1 / N`. Display `N cols` **only** when triggered by content-density Auto-Cards (not manual `T` or narrow-pane fallback). Keep card field labels consistently styled and visually distinct from values.
- **Mermaid & LaTeX figures**:
  - May expand up to full pane width; source fallback headers MUST state the explicit reason (e.g., `too wide: need X cols, pane Y · s retry`).
  - Adaptive framing: in very wide text areas (`body > 104`), small/medium figures left-align with prose while large figures center; in normal text areas, figures center with a card-like minimum width proportional to prose width.

## Review rail and breakout geometry

A visible review rail leaves four clear columns after prose. In a naturally wide pane, opening a comment keeps the original prose measure and origin. Otherwise the pane may shrink to make room for the rail. In either case the **exclusive right edge** for wide code, grid tables, cards, Mermaid and math is the rail's left edge minus four columns, relative to the document pane. A sidebar offset is applied only when converting to screen coordinates.

`PageGeometry` owns the prose and breakout limits. Small centered figures keep their original center until they would intersect the gap. Larger blocks shift left before shrinking. Unwrapped code remains horizontally pannable. Opening or closing the rail invalidates the breakout limit even when the pane width is unchanged. Narrow inline comments, zoom, raw and headless modes have no rail limit.

`SpacingRule` resolves adjacent visible blocks into blank rows, shared container depth and an optional H2 micro-rule. List spacing is finalized after item heights are known, with streaming output buffering at most the current list group for this step. Block caches must exclude inter-block gaps and list post-processing.
