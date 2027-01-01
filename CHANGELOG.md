# Changelog

All notable changes to `zmd` are documented in this file.

## [0.1.5] - 2027-01-02

- **Layout engine & incremental cache**: Unified page geometry, spacing rules, shared wrapping/width allocation, and block-level layout cache (cuts long-document fold latency roughly in half).
- **Bilingual man pages (`zmd(1)`) & one-step install**: Built-in English and Chinese manuals detected from your Unix locale (`LC_ALL` / `LC_MESSAGES` / `LANG`). Run `zmd --man | man -l -` to read directly, `zmd --install-man [DIR]` (or press `m` in the changelog popup) to install both English (`man1/zmd.1`) and Chinese (`zh_CN/man1/zmd.1`) manuals after `cargo install zmd --locked`.
- **Non-blocking update checker & Changelog popup (`gU`)**: Background `ureq` + `rustls` check against crates.io with 24h cache, automatic install-method detection (`cargo install`, git, future package managers), subtle bottom-bar update notice, post-update What's New popup, and `--check-update` / `--changelog` CLI flags.
- **Mermaid & math enhancements**: Keyboard cursor path highlighting and edge annotations (`K` preview, `gD` static legend toggle), accurate sequence-diagram parse line numbers, rightmost self-call budget fix, plus optional `--math-glyphs portable` and `--kitty-math` preview.
- **Navigation & review polish**: Filter outline (`t`) by heading level with Left/Right arrows, center whole blocks with `zZ`, keep wide blocks clear of the review rail, and harden wrapped-line / Auto-Cards cursor restoration.

## [0.1.4] - 2026-12-08

- Rebuilt the Mermaid 2D compound layout and orthogonal edge-routing engine.

## [0.1.3] - 2026-12-02

- Fixed layout and Editorial Rail dimensions when closing the comment modal.

## [0.1.2] - 2026-12-02

- Allowed wide code blocks to break out past prose measure.
- Improved 2D pure-text LaTeX math layout, scripts, radicals, accents, and arrays.
- Added `one-light` and `github-light` themes with dedicated syntax palettes.

## [0.1.1] - 2026-12-01

- Added the document review workflow, Editorial Rail UI, built-in Emacs/Vim comment editor, and sharded per-document state store.
- Improved search performance, nearest-match selection, wrapped-paragraph cursor restoration, and backlink diagnostics.

## [0.1.0] - 2026-11-30

- Initial crates.io release of `zmd`: pure-text terminal Markdown reader for Vim, SSH, and tmux with Nerd/Unicode/ASCII icons, Mermaid v11 diagrams, 2D LaTeX math, tables/Auto-Cards, and `--headless` output.
