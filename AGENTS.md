# AGENTS.md

`zmd` is a native Rust pure-text terminal Markdown reader for **SSH + tmux** workflows: minimalist surface, powerhouse engine ("外表简洁，硬实力无敌").

## Read Before Editing (Progressive Disclosure)

Load only the spec relevant to your task:
- **Layout, spacing, folding, tables/cards, figures, cursor, links**: `docs/specs/LAYOUT.md`
- **Icons, Nerd Fonts, CJK fallback, themes & contrast**: `docs/specs/VISUAL_SYSTEM.md`
- **Visual test harness & PNG capture workflow**: `docs/UI_LAB.md`
- **Current UI polish roadmap & open decisions**: `docs/UI_REVIEW_HANDOFF.md`
- **Product scope & architecture**: `docs/FEATURES.md`, `docs/ARCHITECTURE.md`

## Core Guardrails

- **No silent regressions**: Never change established layout rules or theme colors as a side effect of unrelated work.
- **Options before subjective UI edits**: For visual/aesthetic changes (icons, fold markers, themes, chrome), present concrete options—with 2× HiDPI PNG comparison sheets when helpful—and wait for user approval before editing production code.
- **Verify empirically, never blindly**: Reproduce subagent/Codex findings against real inputs; visually inspect rendered PNGs (`read_file`) after UI changes; never rely on memory for Nerd Font PUA codepoints.
- **Zero-conflict extensions**: Keep non-standard or conflict-prone Markdown dialects opt-in; never break native terminal selection, SSH/tmux safety, or `--headless` plain-text output.
- **Shared-host resource discipline**: On shared Linux devboxes (e.g., alongside `~/build_part/chengfeng_*`), throttle builds/tests (`CARGO_BUILD_JOBS=4 nice -n 19 ionice -c3`, `--jobs 4`). Batch independent tool calls; never poll background tasks in sleep loops.
- **Git discipline**: Do NOT `git commit` or `git push` unless explicitly requested. When asked to commit, split cleanly by feature/improvement (never one giant mixed commit).

## Mandatory Verification

Before finishing code changes:
1. `cargo test` — all unit, integration, snapshot, and PTY tests pass with **0 warnings**.
2. `cargo build --release` + `python3 tools/ui_review.py --binary target/release/zmd suite` — all tmux interactive frames, PNGs, and plain-text width scans pass with **0 failures**.
3. Visually inspect affected PNGs for any UI, layout, icon, or theme change.
