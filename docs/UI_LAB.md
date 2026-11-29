# Terminal UI review

The review harness runs zmd inside a disposable tmux server. It captures the cells, SGR styles, cursor position, and synchronized repaint bytes. It uses the standard grid heading mode so captures are comparable across machines. The Rust PTY suite separately exercises OSC 66.

The default reading style uses flat headings and a single section guide. Set `reading_style = "classic"` in a zmd config to use heading bands and a guide at each indentation level. `table_row_sep` accepts `adaptive` (the default), `always`, and `header-only`.

## Nerd Fonts & PNG rasterization

`zmd` defaults to Nerd Font icons (`icons = "nerd"`, with `--icons unicode` and `--icons ascii` available as fallbacks). The UI review kit supports both **Mono Nerd Font** (`--font mono`, default, strict 1-cell glyphs) and **Normal Nerd Font** (`--font normal`, proportional icons that can spill into a trailing space).

Install the bundled font kit (JetBrainsMono Nerd Font Mono + Normal, Symbols Nerd Font Mono + Normal, and LXGW Neo ZhiSong Screen CJK fallback) and verify detection:

    bash tools/install_nerdfonts.sh
    python3 tools/ui_review.py check-fonts

When `librsvg-2` + `libcairo` (or `rsvg-convert`) are available on the host, every captured frame automatically emits a crisp 2× HiDPI `.png` alongside `.svg`, `.ansi`, and `.txt` so visual reviews work even without browser font support. Pass `--font normal` to compare non-mono Nerd Font rendering, `--scale 1.0` to adjust PNG scale, or `--no-png` to emit SVG only.

## Capture a document

Build the reader and install the Python width helper in a local virtual environment if it is missing.

    cargo build --release
    python3 -m venv target/ui-review-env
    target/ui-review-env/bin/python -m pip install 'wcwidth>=0.6'

Capture one pane at a specific size. Keys use tmux names such as Escape, Enter, Down, and C-d. A typed word can be one argument.

    target/ui-review-env/bin/python tools/ui_review.py capture examples/showcase.md --size 72x24 --theme gruvbox-light --keys t reading --show plain
    target/ui-review-env/bin/python tools/ui_review.py --font normal capture docs/UI_SPECIMEN.md --size 110x34 --theme catppuccin-mocha --icons nerd

Omit --show for files only or set --show ansi to print the color capture in your terminal. Open target/ui-lab/capture/index.html to inspect the cells in a browser. The gallery includes PNG, SVG, plain text, and ANSI for each scene. Use --binary before the subcommand to compare another build.

## Run the corpus and scene suite

    target/ui-review-env/bin/python tools/ui_review.py suite

The default run generates 512 seeded Markdown documents across eight directory batches, plus an index and four review fixtures. One fixture has 104,003 source lines. The corpus includes mixed CJK prose, long headings and paths, emoji, nested quotes and lists, all callout types, YAML and TOML, adaptive tables, syntax highlighting, Mermaid, LaTeX, and links between files.

The suite opens a real pane for each keyboard-driven scene. It checks the final viewport and cursor dimensions, and expects a scene-specific result after the keys are sent. The separate plain-text pass checks output at 36, 52, 70, 96, and 140 columns. It reports overwide lines, unexpected escapes, stderr, failed renders, and EOF truncation in the long file.

- Open target/ui-lab/gallery/index.html for the terminal frames.
- Read target/ui-lab/scan.json for the width scan.
- Use generate for the files alone, scan for the width scan, or suite --screens-only for the interactive scenes.
- Set --out before the subcommand for a second corpus or a comparison build. The generated output stays under target by default.
