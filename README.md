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
# Install both English and Chinese man pages to ~/.local/share/man
zmd --install-man
```

Or install from GitHub:

```bash
cargo install --git https://github.com/ZHDI-1/zmd --locked
zmd --install-man
```

## Usage

```bash
zmd README.md
zmd --theme gruvbox-light --icons nerd docs/guide.md
zmd --headless --width 80 README.md
zmd --check-update
```

Press `F1` inside `zmd` to view keyboard shortcuts, or `gU` for the update & changelog popup (press `m` there to install/update the man pages).

## Manual

`zmd` ships with built-in [English](man/zmd.1) and [Chinese](man/zh_CN/zmd.1) `zmd(1)` manuals selected automatically from your Unix locale (`LC_ALL` / `LC_MESSAGES` / `LANG`).
They cover navigation, review, diagrams, command-line options, and all TOML settings.

```sh
# Read directly from the installed binary (auto-selects locale)
zmd --man | man -l -
# Install both English (man1/zmd.1) and Chinese (zh_CN/man1/zmd.1) manuals
zmd --install-man
man zmd
# Or install from this checkout
make install-man PREFIX="$HOME/.local"
```

Use `t` and the left/right arrows to filter headings by level, and `zZ` to
center a code block, table or diagram. In routed Mermaid diagrams, move the
cursor over a wire, badge or node to highlight the path. Press `K` for the
full label or `gD` to switch back to the static legend. See the
[edge example](tests/fixtures/edge-trace.md) and [math preview guide](docs/MATH_PREVIEW.md).

## License

[MIT](LICENSE)
