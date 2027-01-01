#!/usr/bin/env python3
"""Generate Markdown and capture the zmd terminal grid from an isolated tmux server."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import ctypes
import ctypes.util
from dataclasses import asdict, dataclass
from html import escape
import json
import os
from pathlib import Path
import re
import select
import shlex
import shutil
import subprocess
import sys
import tempfile
import time

try:
    from wcwidth import iter_graphemes, wcswidth
except ImportError as error:
    raise SystemExit("Install the review dependency with python3 -m pip install 'wcwidth>=0.6'.") from error

sys.dont_write_bytecode = True
from ui_corpus import generate

REPO = Path(__file__).resolve().parents[1]
THEMES = (
    "gruvbox-light",
    "gruvbox-dark",
    "catppuccin-latte",
    "catppuccin-mocha",
    "one-light",
    "github-light",
    "paper",
    "sepia",
    "terminal",
)
WIDTHS = (36, 52, 70, 96, 140)
FRAME_BEGIN = b"\x1b[?2026h"
FRAME_END = b"\x1b[?2026l"
SGR = re.compile(r"\x1b\[([0-9;:]*)m")
OSC = re.compile(r"\x1b\][^\x1b\x07]*(?:\x07|\x1b\\)")
ANSI = (
    "#17171b", "#cc3642", "#4e9a51", "#a77c26", "#537db5", "#a261a8", "#4d9597", "#c5c8cf",
    "#74747e", "#ff737b", "#89d185", "#ffcc74", "#88b8fa", "#e49ce4", "#82d9d7", "#fff9ed",
)
CELL, ROW = 9, 18
FONT_SIZE, BASELINE = 15, 14
FONT_STACKS = {
    "mono": (
        "JetBrainsMono Nerd Font Mono, Symbols Nerd Font Mono, "
        "LXGW Neo ZhiSong Screen, Noto Serif CJK SC, Droid Sans Fallback, monospace"
    ),
    "normal": (
        "JetBrainsMono Nerd Font, Symbols Nerd Font, "
        "LXGW Neo ZhiSong Screen, Noto Serif CJK SC, Droid Sans Fallback, monospace"
    ),
}
EXPECTED_FONTS = {
    "mono": ("JetBrainsMono Nerd Font Mono", "Symbols Nerd Font Mono", "LXGW Neo ZhiSong Screen"),
    "normal": ("JetBrainsMono Nerd Font", "Symbols Nerd Font", "LXGW Neo ZhiSong Screen"),
}
BLOCKS = {
    "▄": (0, 0.5, 1, 0.5), "▀": (0, 0, 1, 0.5), "█": (0, 0, 1, 1),
    "▌": (0, 0, 0.5, 1), "▋": (0, 0, 0.625, 1), "▎": (0, 0, 0.25, 1), "▏": (0, 0, 0.125, 1),
    "▔": (0, 0, 1, 0.125), "▁": (0, 0.875, 1, 0.125),
}
DEFAULT_FG, DEFAULT_BG = "#dbe0e8", "#202328"


class _RsvgRectangle(ctypes.Structure):
    _fields_ = [
        ("x", ctypes.c_double),
        ("y", ctypes.c_double),
        ("width", ctypes.c_double),
        ("height", ctypes.c_double),
    ]


class _PngRasterizer:
    def __init__(self):
        self.cairo = None
        self.rsvg = None
        self.gobj = None
        self.glib = None
        self._init_native()

    def _init_native(self):
        try:
            cairo = ctypes.CDLL(ctypes.util.find_library("cairo") or "libcairo.so.2")
            rsvg = ctypes.CDLL(ctypes.util.find_library("rsvg-2") or "librsvg-2.so.2")
            gobj = ctypes.CDLL(ctypes.util.find_library("gobject-2.0") or "libgobject-2.0.so.0")
            glib = ctypes.CDLL(ctypes.util.find_library("glib-2.0") or "libglib-2.0.so.0")
        except OSError:
            return
        rsvg.rsvg_handle_new_from_file.argtypes = [ctypes.c_char_p, ctypes.POINTER(ctypes.c_void_p)]
        rsvg.rsvg_handle_new_from_file.restype = ctypes.c_void_p
        rsvg.rsvg_handle_render_document.argtypes = [
            ctypes.c_void_p,
            ctypes.c_void_p,
            ctypes.POINTER(_RsvgRectangle),
            ctypes.POINTER(ctypes.c_void_p),
        ]
        rsvg.rsvg_handle_render_document.restype = ctypes.c_int
        cairo.cairo_image_surface_create.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_int]
        cairo.cairo_image_surface_create.restype = ctypes.c_void_p
        cairo.cairo_create.argtypes = [ctypes.c_void_p]
        cairo.cairo_create.restype = ctypes.c_void_p
        cairo.cairo_scale.argtypes = [ctypes.c_void_p, ctypes.c_double, ctypes.c_double]
        cairo.cairo_surface_write_to_png.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
        cairo.cairo_surface_write_to_png.restype = ctypes.c_int
        cairo.cairo_destroy.argtypes = [ctypes.c_void_p]
        cairo.cairo_surface_destroy.argtypes = [ctypes.c_void_p]
        gobj.g_object_unref.argtypes = [ctypes.c_void_p]
        glib.g_error_free.argtypes = [ctypes.c_void_p]
        self.cairo, self.rsvg, self.gobj, self.glib = cairo, rsvg, gobj, glib

    @property
    def available(self):
        return (self.rsvg is not None and self.cairo is not None) or shutil.which("rsvg-convert") is not None

    def render(self, svg_path, png_path, width, height, scale=2.0):
        scale = max(1.0, float(scale))
        if self.rsvg is not None and self.cairo is not None:
            err = ctypes.c_void_p()
            handle = self.rsvg.rsvg_handle_new_from_file(os.fsencode(svg_path), ctypes.byref(err))
            if not handle:
                if err.value:
                    self.glib.g_error_free(err)
                return False
            surf = self.cairo.cairo_image_surface_create(0, int(round(width * scale)), int(round(height * scale)))
            cr = self.cairo.cairo_create(surf)
            try:
                self.cairo.cairo_scale(cr, scale, scale)
                rect = _RsvgRectangle(0.0, 0.0, float(width), float(height))
                ok = self.rsvg.rsvg_handle_render_document(handle, cr, ctypes.byref(rect), ctypes.byref(err))
                if not ok:
                    if err.value:
                        self.glib.g_error_free(err)
                    return False
                return self.cairo.cairo_surface_write_to_png(surf, os.fsencode(png_path)) == 0
            finally:
                self.cairo.cairo_destroy(cr)
                self.cairo.cairo_surface_destroy(surf)
                self.gobj.g_object_unref(handle)
        if converter := shutil.which("rsvg-convert"):
            result = subprocess.run(
                [converter, "-z", f"{scale:g}", "-o", str(png_path), str(svg_path)],
                capture_output=True,
                check=False,
            )
            return result.returncode == 0
        return False


_PNG = _PngRasterizer()


def check_nerdfonts(font_mode="mono"):
    fc_match = shutil.which("fc-match")
    if not fc_match:
        return {}
    found = {}
    for family in EXPECTED_FONTS[font_mode]:
        res = subprocess.run([fc_match, "-f", "%{family}", family], capture_output=True, text=True, check=False)
        resolved = res.stdout.strip()
        found[family] = (resolved, family.lower() in resolved.lower())
    return found


def warn_missing_nerdfonts(font_mode="mono"):
    status = check_nerdfonts(font_mode)
    missing = [family for family, (_, ok) in status.items() if not ok]
    if missing:
        print(
            f"Note: missing Nerd Font(s) for --font {font_mode}: {', '.join(missing)}. "
            f"Run tools/install_nerdfonts.sh to install Mono & Normal Nerd Fonts.",
            file=sys.stderr,
        )

@dataclass(frozen=True)
class Shot:
    name: str
    theme: str
    width: int
    height: int
    document: str
    keys: tuple = ()
    expect: str = ""
    resize: tuple = ()
    options: tuple = ()
    env: tuple = ()

@dataclass
class Capture:
    shot: Shot
    text: str
    ansi: str
    cursor: tuple
    paint_bytes: int

class Tmux:
    def __init__(self, root):
        self.root = root
        self.config = root / "tmux.conf"
        self.config.write_text("set -g status off\nset -g default-terminal tmux-256color\n", encoding="utf-8")
        self.command = ["tmux", "-S", str(root / "tmux.sock"), "-f", str(self.config)]
        self.env = dict(os.environ, LC_ALL="C.UTF-8", TERM="xterm-256color",
                        XDG_CONFIG_HOME=str(root), SSH_CONNECTION="ui-review",
                        ZMD_NO_UPDATE_CHECK="1")
        for name in ("TMUX", "TMUX_PANE", "STY", "COLORFGBG", "TMUX_TMPDIR"):
            self.env.pop(name, None)

    def call(self, *args, check=True):
        result = subprocess.run(self.command + list(args), env=self.env, capture_output=True,
                                timeout=15, check=False)
        if check and result.returncode:
            raise RuntimeError(f"tmux {args[0]}: {result.stderr.decode(errors='replace').strip()}")
        return result.stdout

    def close(self):
        self.call("kill-server", check=False)

    def capture(self, shot, binary, source, index):
        session = f"capture-{index}"
        pane = f"{session}:0.0"
        fifo = self.root / f"{session}.pipe"
        state = self.root / f"{session}.state"
        config = self.root / "zmd.toml"
        config.write_text("probe_timeout_ms = 25\n", encoding="utf-8")
        os.mkfifo(fifo)
        fd = os.open(fifo, os.O_RDWR | os.O_NONBLOCK)
        marks = bytearray()
        size = 0
        try:
            env_overrides = [f"{k}={v}" for k, v in shot.env]
            argv = ["env", f"XDG_STATE_HOME={state}", *env_overrides, str(binary), "--no-watch", "--osc66", "off",
                    "--config", str(config), "--theme", shot.theme, *shot.options, str(source)]
            gated = shlex.join(self.command + ["wait-for", session]) + " && exec " + shlex.join(argv)
            initial = shot.resize or (shot.width, shot.height)
            self.call("new-session", "-d", "-s", session, "-x", str(initial[0]), "-y", str(initial[1]), gated)
            self.call("pipe-pane", "-O", "-t", pane, "exec cat > " + shlex.quote(str(fifo)))
            self.call("wait-for", "-S", session)
            for step in ((), shot.keys, ("resize",) if shot.resize else ()):
                if step == ("resize",):
                    self.call("resize-window", "-t", f"{session}:0", "-x", str(shot.width), "-y", str(shot.height))
                elif step:
                    self.call("send-keys", "-t", pane, "--", *step)
                elif size:
                    continue
                deadline = time.monotonic() + (45 if source.is_file() and source.stat().st_size > 1_000_000 else 10)
                try:
                    while FRAME_BEGIN not in marks or FRAME_END not in marks:
                        size += self.read(fd, marks, deadline)
                except RuntimeError as error:
                    phase = "initial paint" if not step else " ".join(step)
                    raise RuntimeError(f"{shot.name} / {phase}: {error}") from error
                # Drain queued paints after a batch of keys, then query tmux's grid.
                while select.select([fd], [], [], 0.035)[0]:
                    data = os.read(fd, 65536)
                    size += len(data)
                    marks.extend(data)
                marks.clear()
            text = self.call("capture-pane", "-p", "-t", pane).decode()
            ansi = self.call("capture-pane", "-ep", "-t", pane).decode()
            dims = self.call("display-message", "-p", "-t", pane,
                             "#{pane_width} #{pane_height} #{cursor_x} #{cursor_y}")
            width, height, x, y = map(int, dims.split())
            if (width, height) != (shot.width, shot.height):
                raise RuntimeError(f"{shot.name}: got {width}x{height}, expected {shot.width}x{shot.height}")
            if len(text.splitlines()) != height or not (0 <= x < width and 0 <= y < height):
                raise RuntimeError(f"{shot.name}: grid or cursor outside {width}x{height}")
            if any((cells := wcswidth(line)) < 0 or cells > width for line in text.splitlines()):
                raise RuntimeError(f"{shot.name}: captured text exceeds {width} columns")
            if shot.expect and shot.expect not in text:
                raise RuntimeError(f"{shot.name}: '{shot.expect}' missing in settled frame\n"
                                   + "\n".join(text.splitlines()[:5] + text.splitlines()[-3:]))
            return Capture(shot, text, ansi, (x, y), size)
        finally:
            self.call("kill-session", "-t", session, check=False)
            os.close(fd)

    @staticmethod
    def read(fd, target, deadline):
        timeout = max(0, deadline - time.monotonic())
        if not select.select([fd], [], [], timeout)[0]:
            raise RuntimeError("Timed out waiting for a synchronized zmd terminal frame")
        data = os.read(fd, 65536)
        target.extend(data)
        return len(data)

@dataclass
class Ink:
    fg: str = DEFAULT_FG
    bg: str = DEFAULT_BG
    bold: bool = False
    italic: bool = False
    underline: bool = False
    strike: bool = False
    reverse: bool = False

    def apply(self, sequence):
        codes = iter(int(value) if value else 0 for value in sequence.replace(":", ";").split(";"))
        for code in codes:
            if code == 0:
                self.__dict__.update(Ink().__dict__)
            elif code in (1, 3, 4, 7, 9, 22, 23, 24, 27, 29):
                state = {1:"bold", 3:"italic", 4:"underline", 7:"reverse", 9:"strike",
                         22:"bold", 23:"italic", 24:"underline", 27:"reverse", 29:"strike"}
                setattr(self, state[code], code < 22)
            elif code in (38, 48):
                form = next(codes, 0)
                if form == 2:
                    rgb = tuple(min(255, max(0, next(codes, 0))) for _ in range(3))
                    color = "#{:02x}{:02x}{:02x}".format(*rgb)
                elif form == 5:
                    color = indexed_color(next(codes, 0))
                else:
                    continue
                setattr(self, "fg" if code == 38 else "bg", color)
            elif code == 39:
                self.fg = DEFAULT_FG
            elif code == 49:
                self.bg = DEFAULT_BG
            elif 30 <= code <= 37 or 90 <= code <= 97:
                self.fg = ANSI[code - 30 if code < 90 else code - 90 + 8]
            elif 40 <= code <= 47 or 100 <= code <= 107:
                self.bg = ANSI[code - 40 if code < 100 else code - 100 + 8]

def indexed_color(index):
    if index < 16:
        return ANSI[index]
    if index >= 232:
        gray = min(255, 8 + (index - 232) * 10)
        return f"#{gray:02x}{gray:02x}{gray:02x}"
    index -= 16
    steps = (0, 95, 135, 175, 215, 255)
    rgb = (steps[index // 36], steps[index // 6 % 6], steps[index % 6])
    return "#{:02x}{:02x}{:02x}".format(*rgb)

def terminal_svg(capture, font_mode="mono"):
    shot = capture.shot
    font_stack = FONT_STACKS[font_mode]
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {shot.width*CELL} {shot.height*ROW}" '
           f'width="{shot.width*CELL}" height="{shot.height*ROW}" role="img" xml:space="preserve">',
           f'<title>{escape(shot.name)} · {shot.theme} · {shot.width}×{shot.height} · {font_mode}</title>',
           f'<rect width="100%" height="100%" fill="{DEFAULT_BG}"/>']
    fg_rows = []
    ink = Ink()
    for row, raw in enumerate(OSC.sub("", capture.ansi).splitlines()):
        y = row * ROW
        x = 0
        spans = SGR.split(raw)
        for text_index, value in enumerate(spans):
            if text_index % 2:
                ink.apply(value)
                continue
            cells = wcswidth(value)
            if cells <= 0:
                continue
            fg, bg = (ink.bg, ink.fg) if ink.reverse else (ink.fg, ink.bg)
            if bg != DEFAULT_BG:
                out.append(f'<rect x="{x}" y="{y}" width="{cells*CELL}" height="{ROW}" fill="{bg}"/>')
            attributes = f'fill="{fg}"'
            if ink.bold:
                attributes += ' font-weight="700"'
            if ink.italic:
                attributes += ' font-style="italic"'
            if ink.underline or ink.strike:
                decoration = " ".join(name for on, name in ((ink.underline, "underline"), (ink.strike, "line-through")) if on)
                attributes += f' text-decoration="{decoration}"'
            for run in iter_graphemes(value):
                cell_w = max(0, wcswidth(run))
                width = cell_w * CELL
                if run in BLOCKS:
                    dx, dy, w, h = BLOCKS[run]
                    fg_rows.append(f'<rect x="{x+dx*CELL}" y="{y+dy*ROW}" width="{w*CELL}" height="{h*ROW}" fill="{fg}"/>')
                elif run.strip() and width > 0:
                    dx = 1 if cell_w == 2 else 0
                    fg_rows.append(f'<text x="{x+dx}" y="{y+BASELINE}" {attributes}>{escape(run)}</text>')
                x += width
        if x < shot.width * CELL and ink.bg != DEFAULT_BG:
            out.append(f'<rect x="{x}" y="{y}" width="{shot.width*CELL-x}" height="{ROW}" fill="{ink.bg}"/>')
    out.append(f'<g font-family="{font_stack}" font-size="{FONT_SIZE}" '
               'style="font-variant-ligatures:none">')
    out.extend(fg_rows)
    x, y = capture.cursor
    out.extend(("</g>", f'<path d="M{x*CELL+1} {y*ROW+16.5}h7" stroke="#3182a3" stroke-width="1.5"/>', "</svg>"))
    return "\n".join(out)

def save_gallery(root, captures, font_mode="mono", write_png=True, png_scale=2.0):
    root.mkdir(parents=True, exist_ok=True)
    manifest = []
    figures = []
    links = []
    png_enabled = write_png and _PNG.available
    for cap in captures:
        shot = cap.shot
        svg_path = root / f"{shot.name}.svg"
        for suffix, content in (("txt", cap.text), ("ansi", cap.ansi), ("svg", terminal_svg(cap, font_mode))):
            (root / f"{shot.name}.{suffix}").write_text(content, encoding="utf-8")
        png_ok = False
        if png_enabled:
            png_path = root / f"{shot.name}.png"
            png_ok = _PNG.render(svg_path, png_path, shot.width * CELL, shot.height * ROW, scale=png_scale)
        entry = {**asdict(shot), "cursor": cap.cursor, "paint_bytes": cap.paint_bytes, "font": font_mode}
        if png_ok:
            entry["png"] = f"{shot.name}.png"
        manifest.append(entry)
        group = shot.name
        caption = f"{escape(group)} <span>{shot.theme} · {shot.width}×{shot.height} · NF {font_mode}</span>"
        links.append(f'<a href="#{group}">{caption}</a>')
        img_src = f"{group}.png" if png_ok else f"{group}.svg"
        png_link = f' <a href="{group}.png">PNG</a>' if png_ok else ""
        figures.append(f'<figure id="{group}"><figcaption>{caption} <a href="{group}.txt">Text</a> '
                       f'<a href="{group}.ansi">ANSI</a> <a href="{group}.svg">SVG</a>{png_link}</figcaption>'
                       f'<div class="screen"><img src="{img_src}" alt="{escape(group)} terminal grid" loading="lazy" '
                       f'width="{shot.width*CELL}" height="{shot.height*ROW}"></div></figure>')
    (root / "captures.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    (root / "index.html").write_text("""<!doctype html>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>zmd terminal review</title>
<style>
* {box-sizing:border-box} html {color-scheme:light dark}
body {margin:0;padding:24px;max-width:1560px;font:15px system-ui;color:#242426;background:#f3f1ec}
h1 {margin:0 0 16px;font-size:26px;letter-spacing:-.02em}
a {color:#285e74;text-underline-offset:3px}
nav {display:flex;flex-wrap:wrap;gap:9px 18px;margin-bottom:32px}
figure {margin:0 0 24px;padding:12px;border:1px solid #d6d1c6;border-radius:6px;background:#fffefa}
figcaption {display:flex;align-items:center;gap:12px;padding:0 0 10px;font-weight:650}
span {color:#625e55;font-size:13px;font-weight:400}
.screen {overflow:auto} img {display:block;max-width:none}
@media (prefers-color-scheme:dark) {
 body {color:#ece7dc;background:#201f20} figure {border-color:#48434a;background:#2a292c}
 span {color:#bab2a6} a {color:#91bdd0}
}
</style>
<h1>zmd terminal review</h1>
<nav>""" + "".join(links) + "</nav>\n" + "\n".join(figures) + "\n", encoding="utf-8")

def scenarios(root):
    note = "fixtures/reader-notes.md"
    file = "fixtures/wide-metrics.md"
    showcase = str(REPO / "examples/showcase.md")
    for theme in THEMES:
        yield Shot(f"opening-{theme}", theme, 80, 24, note, expect="Design notes")
    for width in (36, 52, 70, 120, 140):
        yield Shot(f"prose-{width}", "paper", width, 24, note, expect="Design notes")
    yield Shot("showcase-metadata", "gruvbox-light", 90, 26, showcase, expect="YAML frontmatter")
    yield Shot("narrow-breadcrumb", "sepia", 32, 17, note, ("]", "h", "]", "h"), expect="Nested")
    yield Shot("table-grid", "catppuccin-latte", 110, 24, note, ("/Shard", "Enter", "k", "z", "t"), "109,432")
    yield Shot("table-cards", "gruvbox-dark", 46, 25, file, expect="items")
    yield Shot("table-zoom", "catppuccin-mocha", 60, 20, file, ("/Requests", "Enter", "Enter", "l", "l"), "Table zoom")
    yield Shot("layout-after-resize", "gruvbox-light", 48, 20, note, expect="Design notes", resize=(130, 28))
    yield Shot("toc-picker", "paper", 64, 22, note, ("t", "source"), "Runtime source")
    yield Shot("toc-level", "catppuccin-mocha", 96, 22, note, ("t", "source", "Right", "Right"), "H2  ")
    yield Shot("toc-level-empty", "paper", 36, 15, note, ("t", "source", "Left"), "No matches")
    yield Shot("center-code", "paper", 76, 22, note, ("/pub fn", "Enter", "z", "Z"), "pub fn commit")
    yield Shot("center-table", "gruvbox-dark", 100, 22, note, ("/Shard", "Enter", "z", "Z"), "109,432")
    yield Shot("toc-sidebar", "gruvbox-dark", 112, 25, note, ("T", "]", "h", "]", "h"), "Nested layouts")
    yield Shot("file-picker", "catppuccin-mocha", 74, 22, "corpus", ("r", "note-000"), "note-000")
    yield Shot("search", "gruvbox-light", 74, 22, note, ("/NIGHTSHIFT",), "Match 1 / 3")
    yield Shot("quick-help", "sepia", 55, 19, note, ("?",), "Quick keys")
    yield Shot("full-help", "catppuccin-latte", 72, 24, note, ("F1",), "Keyboard shortcuts")
    yield Shot("update-popup-dark", "gruvbox-dark", 96, 22, note, ("g", "U"), "Changelog")
    yield Shot("update-popup-light", "gruvbox-light", 96, 22, note, ("g", "U"), "Changelog")
    yield Shot("update-popup-narrow", "catppuccin-mocha", 54, 18, note, ("g", "U"), "Manual")
    yield Shot("update-popup-zh", "gruvbox-dark", 96, 22, note, ("g", "U"), "本地手册",
               env=(("LC_ALL", "zh_CN.UTF-8"),))
    specimen = str(REPO / "docs/UI_SPECIMEN.md")
    for name, theme, width in (("light", "gruvbox-light", 74), ("dark", "catppuccin-mocha", 40)):
        yield Shot(f"unicode-headings-{name}", theme, width, 21, specimen,
                   ("/H5", "Enter", "z", "t"), "▫ H6", options=("--icons", "unicode"))
        yield Shot(f"filtered-links-{name}", theme, width, 20, note,
                   ("g", "l", "ext"), "external", options=("--icons", "unicode"))
        yield Shot(f"empty-filter-{name}", theme, width, 18, note,
                   ("t", "xxxzzz"), "No matches")
    yield Shot("unicode-outline", "catppuccin-latte", 114, 25, note,
               ("T", "]", "h"), "≡ Outline", options=("--icons", "unicode"))
    yield Shot("stacked-help", "gruvbox-dark", 40, 19, note, ("F1",), "Navigation")
    yield Shot("help-groups", "catppuccin-mocha", 82, 24, note, ("F1",) + ("j",) * 16, "Copy & View")
    yield Shot("unwrapped-code", "paper", 39, 16, note, ("/pub fn", "Enter", "z", "t"), "›")
    yield Shot("folded-details", "paper", 70, 22, note, ("/Expansion", "Enter", "z", "t"), "Expansion details")
    yield Shot("callout", "catppuccin-mocha", 65, 23, note, ("/Reader controls", "Enter", "z", "t"), "Reader controls")
    graph = str(REPO / "tests/fixtures/edge-trace.md")
    badge = ("/[1]", "Enter")
    for width, height, mode in [(144, 28, "rail"), (44, 19, "dock")]:
        for theme in ("catppuccin-mocha", "catppuccin-latte"):
            yield Shot(f"edge-{mode}-{theme}", theme, width, height, graph, badge, "K expand")
    yield Shot("edge-preview", "paper", 48, 18, graph, (*badge, "K"), "Diagram edges")
    yield Shot("edge-off", "gruvbox-dark", 80, 26, graph, (*badge, "g", "D"), "Diagram edges off")
    yield Shot("rendered-figures", "paper", 84, 34, note, ("/Rendered figures", "Enter", "z", "t"), "LaTeX")
    math_note = str(REPO / "examples/math-preview.md")
    yield Shot("portable-math", "gruvbox-light", 70, 16, math_note,
               expect="Compare ∇, 1 and N with ℝ.", options=("--math-glyphs", "portable"))
    yield Shot("math-text-zoom", "gruvbox-dark", 56, 16, math_note, ("Enter",),
               "Math zoom", options=("--kitty-math",))
    yield Shot("syntax-and-diff", "gruvbox-dark", 90, 24, note, ("/Runtime source", "Enter", "z", "t"), "checkpoint.diff")
    yield Shot("raw-code", "terminal", 65, 18, note, ("/pub fn", "Enter", "R"), "pub fn commit")
    yield Shot("code-hints", "gruvbox-dark", 85, 22, note, ("/Runtime source", "Enter", "g", "c"), "COPY HINTS")
    for width, theme in ((180, "paper"), (150, "catppuccin-mocha")):
        yield Shot(f"comment-breakout-{width}", theme, width, 14,
                   "fixtures/review-breakout.md", ("c",), "Ctrl-s Save")
    yield Shot("comment-modal", "catppuccin-mocha", 85, 22, note, ("/Runtime source", "Enter", "c"), "Ctrl-s Save")
    yield Shot("comment-wide-rail", "catppuccin-mocha", 136, 24, note, ("/Runtime source", "Enter", "c", "M-2", "Check lock", "C-s", "g", "R", "j", "j", "c"), "Ctrl-s Save")
    for theme, width in (("gruvbox-light", 46), ("gruvbox-dark", 140)):
        yield Shot(f"review-selection-{width}", theme, width, 23, note,
                   ("/A quiet", "Enter", "w", "v", "e", "c", "Clarify", "C-s",
                    "g", "r", "Enter"), "Clarify")
    yield Shot("review-picker", "paper", 72, 22, note,
               ("/A quiet", "Enter", "c", "Verify", "C-s", "g", "r"), "Verify")
    yield Shot("link-hints", "catppuccin-latte", 70, 23, note, ("/Final notes", "Enter", "f"), "LINK HINTS")
    yield Shot("visual-selection", "catppuccin-mocha", 70, 20, note, ("/A quiet", "Enter", "V", "j", "j"), "VISUAL LINE")
    yield Shot("empty-document", "paper", 52, 18, "fixtures/empty.md", expect="No content")
    for number in range(9):
        name = f"note-{number:04}.md"
        document = f"corpus/batch-00/{name}"
        if (root / document).exists():
            yield Shot(f"corpus-figures-{number:02}", THEMES[number % len(THEMES)], 96, 29,
                       document, ("/Figure and formula", "Enter", "z", "t"), "Mermaid")
    yield Shot("footnote-preview", "paper", 69, 23, note,
               ("/Footnotes", "Enter", "f", "a"), "Footnote aside")
    if (root / "fixtures/100k-lines.md").exists():
        yield Shot("long-document", "gruvbox-light", 80, 20, "fixtures/100k-lines.md", ("G",), "END-OF-CORPUS")

def capture_suite(root, binary, destination, shots, font_mode="mono", write_png=True, png_scale=2.0):
    warn_missing_nerdfonts(font_mode)
    captures = []
    with tempfile.TemporaryDirectory(prefix="zmd-ui-") as directory:
        mux = Tmux(Path(directory))
        try:
            for index, shot in enumerate(shots):
                captures.append(mux.capture(shot, binary, (root / shot.document).resolve(), index))
        finally:
            mux.close()
            if captures:
                save_gallery(destination, captures, font_mode=font_mode, write_png=write_png, png_scale=png_scale)
    png_note = f" + PNG ({font_mode} NF)" if (write_png and _PNG.available) else ""
    print(f"Captured {len(captures)} real terminal frames{png_note} at {destination / 'index.html'}")
    return captures

def scan(root, binary, paths, jobs):
    stress = root / "fixtures" / "100k-lines.md"
    all_paths = [*paths, root / "corpus" / "README.md", root / "fixtures" / "reader-notes.md",
                 root / "fixtures" / "wide-metrics.md", root / "fixtures" / "empty.md"]
    env = dict(os.environ, XDG_CONFIG_HOME=str(root / "headless-config"))
    cases = [(path, width) for path in all_paths for width in WIDTHS] + [(stress, width) for width in (52, 96, 140)]

    def check(case):
        path, width = case
        result = subprocess.run([binary, "--headless", "--width", str(width), path],
                                capture_output=True, timeout=45, env=env)
        tag = f"{path.relative_to(root)} at {width} columns"
        if result.returncode or result.stderr:
            return f"{tag}: exit {result.returncode}, {result.stderr[:240]!r}"
        output = result.stdout.decode()
        if "\x1b" in output:
            return f"{tag}: ANSI escape in plain output"
        if path == stress and "END-OF-CORPUS / 结束" not in output:
            return f"{tag}: reached EOF without rendering final marker"
        for index, line in enumerate(output.splitlines(), 1):
            if (cells := wcswidth(line)) < 0 or cells > width:
                return f"{tag}: row {index} measures {cells} cells: {line[:90]}"
            if line.endswith(" "):
                return f"{tag}: trailing padding on row {index}"
        return None

    with ThreadPoolExecutor(max_workers=jobs) as workers:
        problems = [problem for problem in workers.map(check, cases) if problem]
    report = {"files": len(all_paths) + 1, "runs": len(cases), "widths": WIDTHS, "failures": problems}
    (root / "scan.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"Checked {len(cases)} plain renders from {len(all_paths)+1} files; {len(problems)} failures")
    for problem in problems[:12]:
        print(problem)
    return not problems

def size(arg):
    parts = arg.lower().split("x")
    if len(parts) != 2 or not all(part.isdecimal() and 0 < int(part) <= 512 for part in parts):
        raise argparse.ArgumentTypeError("Use COLSxROWS, for example 80x24")
    return tuple(map(int, parts))

def positive(arg):
    number = int(arg)
    if number < 1:
        raise argparse.ArgumentTypeError("Must be at least 1")
    return number

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=REPO / "target" / "ui-lab")
    parser.add_argument("--binary", type=Path, default=REPO / "target" / "release" / "zmd")
    parser.add_argument("--font", choices=tuple(FONT_STACKS), default="mono",
                        help="Nerd Font variant for SVG/PNG rendering (default: mono)")
    parser.add_argument("--no-png", action="store_true", help="Skip PNG rasterization alongside SVGs")
    parser.add_argument("--scale", type=float, default=2.0, help="PNG HiDPI scale factor (default: 2.0)")
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("generate", "suite", "scan"):
        command = sub.add_parser(name)
        command.add_argument("--count", type=positive, default=512)
        if name in ("suite", "scan"):
            command.add_argument("--jobs", type=positive, default=min(8, os.cpu_count() or 1))
        if name == "suite":
            command.add_argument("--screens-only", action="store_true")
            command.add_argument("--gallery", default="gallery", help="Gallery directory within --out")
    single = sub.add_parser("capture")
    single.add_argument("file", type=Path)
    single.add_argument("--name", default="capture", help="Output filename stem inside capture/")
    single.add_argument("--size", type=size, default=(80, 24))
    single.add_argument("--theme", default="gruvbox-light", choices=THEMES)
    single.add_argument("--icons", choices=("nerd", "unicode", "ascii"), help="Override zmd --icons mode")
    single.add_argument("--keys", nargs="*", default=[])
    single.add_argument("--expect", default="")
    single.add_argument("--show", choices=("plain", "ansi"))
    sub.add_parser("check-fonts", help="Verify installed Mono and Normal Nerd Fonts and PNG rasterizer")
    args = parser.parse_args()
    if args.command == "check-fonts":
        all_ok = True
        for mode in ("mono", "normal"):
            print(f"[{mode}] stack: {FONT_STACKS[mode]}")
            for family, (resolved, ok) in check_nerdfonts(mode).items():
                mark = "OK" if ok else "MISSING"
                print(f"  {mark:7} {family} -> {resolved}")
                all_ok = all_ok and ok
        print(f"[png]   rasterizer available: {_PNG.available} (native librsvg+cairo: {_PNG.rsvg is not None})")
        return 0 if all_ok else 1
    args.out = args.out.resolve()
    args.binary = args.binary.resolve()
    if args.command != "generate" and not args.binary.is_file():
        parser.error(f"Build zmd or supply --binary. Missing {args.binary}")
    if args.command != "capture":
        paths = generate(args.out, args.count)
        print(f"Generated {len(paths)} seeded documents plus review fixtures in {args.out}")
        if args.command == "generate":
            return 0
    if args.command == "capture":
        options = ("--icons", args.icons) if args.icons else ()
        shot = Shot(args.name, args.theme, *args.size, str(args.file.resolve()), tuple(args.keys),
                    args.expect, options=options)
        [capture] = capture_suite(
            args.out, args.binary, args.out / "capture", [shot],
            font_mode=args.font, write_png=not args.no_png, png_scale=args.scale,
        )
        if args.show:
            print(capture.ansi if args.show == "ansi" else capture.text, end="\x1b[0m\n" if args.show == "ansi" else "")
        return 0
    if args.command == "suite":
        capture_suite(
            args.out, args.binary, args.out / args.gallery, scenarios(args.out),
            font_mode=args.font, write_png=not args.no_png, png_scale=args.scale,
        )
        if args.screens_only:
            return 0
    return 0 if scan(args.out, args.binary, paths, args.jobs) else 1

if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
        raise SystemExit(f"UI review: {error}") from error
