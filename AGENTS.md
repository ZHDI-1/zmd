# AGENTS.md

`zmd` is a native Rust pure-text terminal Markdown reader for **SSH + tmux** workflows: minimalist surface, powerhouse engine ("外表简洁，硬实力无敌").

## Read Before Editing (Progressive Disclosure)

Load only the spec relevant to your task:
- **Layout, spacing, folding, tables/cards, figures, cursor, links**: `docs/specs/LAYOUT.md`
- **Icons, Nerd Fonts, CJK fallback, themes & contrast**: `docs/specs/VISUAL_SYSTEM.md`
- **Visual test harness & PNG capture workflow**: `docs/UI_LAB.md`
- **Current UI polish roadmap & open decisions**: `docs/UI_REVIEW_HANDOFF.md`, `docs/TODO.md`
- **Product scope & architecture**: `docs/FEATURES.md`, `docs/ARCHITECTURE.md`

## Core Guardrails

- **No silent regressions**: Never change established layout rules or theme colors as a side effect of unrelated work.
- **Options before subjective UI edits**: For visual/aesthetic changes (icons, fold markers, themes, chrome), present concrete options—with 2× HiDPI PNG comparison sheets when helpful—and wait for user approval before editing production code.
- **Verify empirically, never blindly**: Reproduce subagent/Codex findings against real inputs; visually inspect rendered PNGs (`read_file`) after UI changes; never rely on memory for Nerd Font PUA codepoints.
- **Zero-conflict extensions**: Keep non-standard or conflict-prone Markdown dialects opt-in; never break native terminal selection, SSH/tmux safety, or `--headless` plain-text output.
- **Shared-host resource discipline**: On shared Linux devboxes (e.g., alongside `~/build_part/chengfeng_*`), throttle builds/tests (`CARGO_BUILD_JOBS=4 nice -n 19 ionice -c3`, `--jobs 4`). Batch independent tool calls; never poll background tasks in sleep loops.
- **Git discipline**: Do NOT `git commit` or `git push` unless explicitly requested. When asked to commit, split cleanly by feature/improvement (never one giant mixed commit).

## UI/UX Feature Iteration Loop

For any new UI surface, overlay, or interactive workflow, follow this 5-step loop before writing Rust code:
1. **Pre-scan contracts & keybindings**: `rg` `src/app/mod.rs` and `tools/ui_review.py` to guarantee zero keybinding collisions; inspect `src/layout/mod.rs` (`BlockFrame`, `section_body_frame`, `document_x`), `src/icons.rs` (`IconSet`/`IconOverrides`), and `src/app/ui.rs` (`marker()`) first so new surfaces reuse existing abstractions.
2. **Real terminal-cell mockups before code**: Separate functional RFC approval from visual approval. Never use ASCII boxes or web-style rounded SVG rects as visual mockups—render 2× HiDPI comparison sheets on an **exact monospace terminal cell grid** with real glyphs (`▎`, `┃`, `▔`, `▁`, verified Nerd Font codepoints) in both dark & light themes.
3. **Zero-reflow first**: Place new panels/annotations in natural breathing margin close to the user's gaze; only reflow/push prose (horizontal margin → narrow inline virtual rows) when natural space is insufficient.
4. **Single source of truth for geometry**: Share one computed frame struct (e.g., `BlockFrame`, `review_rail_rect()`) across layout, scroll compensation (`ensure_visible`), and rendering (`ui.rs`)—never duplicate indent/height/spacing math.
5. **Boundary-matrix PNG self-audit**: Cover wide + narrow panes, empty + populated states, heading + wrapped prose rows, and dark + light themes in `tools/ui_review.py`. Inspect PNGs against a strict checklist (aligned with section body/code blocks, ≥2-cell icon breathing room, fixed gutter column with zero cursor jitter, compact auto-growing empty height, clean padding with no double blanks, zero border/rail T-stubs) before reporting done.

## Mandatory Verification

Before finishing code changes:
1. `cargo test` — all unit, integration, snapshot, and PTY tests pass with **0 warnings**.
2. `cargo build --release` + `python3 tools/ui_review.py --binary target/release/zmd suite` — all tmux interactive frames, PNGs, and plain-text width scans pass with **0 failures**.
3. Visually inspect affected PNGs for any UI, layout, icon, or theme change.
