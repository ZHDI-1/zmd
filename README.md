# zmd

A native Rust pure-text terminal Markdown reader designed for **Vim, SSH, and tmux** workflows.

## Highlights

- **Pure-text editorial typography**: clean spacing, stepped heading hierarchy, CJK/Kinsoku wrapping, Booktabs/Minimal/Box tables, and content-aware Auto-Cards.
- **Full Vim navigation**: real hardware cursor, `h/j/k/l` with sticky column and auto-pan, `zh/zl`, text objects, visual selection, yank operators, unified search, and Neovim-aligned folding.
- **Rich diagrams & math**: built-in Mermaid v11 pure-text renderer, 2D LaTeX math engine, syntax-highlighted code/diff blocks, callouts, footnotes, and wiki/source links.
- **Pluggable icon & theme system**: Nerd Font (default), Unicode, and strict 7-bit ASCII presets (`--icons`), 4 heading marker presets (`--heading-markers`), and WCAG-verified themes (`--theme`).
- **SSH & tmux safe**: native terminal selection (`mouse_capture = false`), OSC 52 clipboard, OSC 66 auto-probe, and zero-ANSI `--headless` output.

## Install

Building zmd requires Rust 1.88 or later.

```bash
cargo install zmd --locked
```

Or install from GitHub:

```bash
cargo install --git https://github.com/ZHDI-1/zmd --locked
```

## Usage

```bash
zmd README.md
zmd --theme gruvbox-light --icons nerd docs/guide.md
zmd --headless --width 80 README.md
```

Press `F1` inside `zmd` to view keyboard shortcuts.

## License

[MIT](LICENSE)
