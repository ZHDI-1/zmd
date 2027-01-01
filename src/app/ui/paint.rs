//! Encode selected styles and link targets. No viewport or wrapping decisions.
use crate::{
    app::App,
    layout::Line,
    navigation::{self, Destination},
    terminal::{self, ColorMode},
    text::{Style, Target},
    theme::Surface,
};
use crossterm::style::Color;
use std::{
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
};
pub(super) fn sgr_color(out: &mut String, color: Color, background: bool, mode: ColorMode) {
    if mode == ColorMode::None {
        return;
    }
    let code = match color {
        Color::Reset => {
            if background {
                49
            } else {
                39
            }
        }
        Color::Black => 30,
        Color::DarkGrey => 90,
        Color::Red => 91,
        Color::DarkRed => 31,
        Color::Green => 92,
        Color::DarkGreen => 32,
        Color::Yellow => 93,
        Color::DarkYellow => 33,
        Color::Blue => 94,
        Color::DarkBlue => 34,
        Color::Magenta => 95,
        Color::DarkMagenta => 35,
        Color::Cyan => 96,
        Color::DarkCyan => 36,
        Color::White => 97,
        Color::Grey => 37,
        Color::Rgb { r, g, b } => {
            let channel = if background { 48 } else { 38 };
            if mode == ColorMode::Ansi256 {
                let index = crate::theme::xterm_index(r, g, b);
                let _ = write!(out, ";{channel};5;{index}");
            } else {
                let _ = write!(out, ";{channel};2;{r};{g};{b}");
            }
            return;
        }
        Color::AnsiValue(code) => {
            let _ = write!(out, ";{};5;{code}", if background { 48 } else { 38 });
            return;
        }
    };
    let _ = write!(
        out,
        ";{}",
        if background && color != Color::Reset {
            code + 10
        } else {
            code
        }
    );
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Ink {
    colors: (Color, Color),
    style: Style,
    mode: ColorMode,
    reverse: bool,
}

impl Ink {
    pub(super) fn new(app: &App, style: Style, surface: Option<Surface>, focused: bool) -> Self {
        let mode = app.capabilities.color;
        if mode == ColorMode::None {
            return Self {
                colors: (Color::Reset, Color::Reset),
                style,
                mode,
                reverse: matches!(surface, Some(Surface::Selected | Surface::Found)),
            };
        }
        let bg = surface.map_or(app.palette.bg, |surface| app.palette.surface(surface));
        let fg = app.palette.foreground(style.role, surface, focused);
        Self {
            colors: (fg, bg),
            style,
            mode,
            reverse: false,
        }
    }

    pub(super) fn needs_fill(self) -> bool {
        self.colors.1 != Color::Reset || self.reverse
    }

    pub(super) fn write(self, out: &mut String) {
        out.push_str(if self.reverse {
            "\x1b[0m\x1b[7"
        } else {
            "\x1b[0"
        });
        for (on, code) in [
            (self.style.bold, '1'),
            (self.style.italic, '3'),
            (self.style.underline, '4'),
            (self.style.strike, '9'),
        ] {
            if on {
                out.push(';');
                out.push(code);
            }
        }
        sgr_color(out, self.colors.0, false, self.mode);
        sgr_color(out, self.colors.1, true, self.mode);
        out.push('m');
    }
}

pub(super) fn url(app: &App, target: &Target) -> Option<String> {
    const MAX_OSC8_URI: usize = 2083;
    if !app.config.osc8 || matches!(target, Target::Footnote(_)) {
        return None;
    }
    let dest = app.resolve_target(target);
    if let Destination::External(url) = dest {
        if url.len() > MAX_OSC8_URI {
            return None;
        }
        let uri = terminal::uri_escape(&url);
        return (uri.len() <= MAX_OSC8_URI).then_some(uri);
    }
    if terminal::over_ssh() {
        return None;
    }
    let (path, fragment) = match &dest {
        Destination::File(path) | Destination::Directory(path) => (path.as_path(), None),
        Destination::Source(path, range) => (
            path.as_path(),
            range.as_ref().map(crate::app::links::line_fragment),
        ),
        Destination::Editor(path, _) => (
            path.as_path(),
            navigation::editor_target_range(target.label(), path)
                .as_ref()
                .map(crate::app::links::line_fragment),
        ),
        Destination::Document(path, fragment) => (path.as_path(), fragment.clone()),
        Destination::Anchor(fragment) => (app.path.as_deref()?, Some(fragment.clone())),
        _ => return None,
    };
    if !path.exists() {
        return None;
    }
    let mut uri = terminal::file_uri(path);
    if let Some(fragment) = fragment {
        uri.push('#');
        uri.push_str(&terminal::uri_escape(
            &fragment.replace('%', "%25").replace('#', "%23"),
        ));
    }
    (uri.len() <= MAX_OSC8_URI).then_some(uri)
}

pub(super) struct Paint<'a> {
    app: &'a App,
    pub(super) output: &'a mut String,
    ink: Option<Ink>,
    semantic: Option<(Style, Option<Surface>)>,
    target: Option<(&'a Target, Option<usize>)>,
    block: Option<usize>,
    hyperlink: bool,
    focused: bool,
}

impl<'a> Paint<'a> {
    pub(super) fn new(app: &'a App, output: &'a mut String, focused: bool, line: &Line) -> Self {
        Self {
            app,
            output,
            ink: None,
            semantic: None,
            target: None,
            block: line.block,
            hyperlink: false,
            focused,
        }
    }

    pub(super) fn style(&mut self, style: Style, surface: Option<Surface>) {
        if self.semantic == Some((style, surface)) {
            return;
        }
        self.semantic = Some((style, surface));
        let ink = Ink::new(self.app, style, surface, self.focused);
        if self.ink != Some(ink) {
            ink.write(self.output);
            self.ink = Some(ink);
        }
    }

    pub(super) fn target(&mut self, target: Option<(&'a Target, Option<usize>)>) {
        if self.target == target {
            return;
        }
        if self.hyperlink {
            self.output.push_str("\x1b]8;;\x1b\\");
        }
        self.target = target;
        let uri = target.and_then(|(target, id)| {
            let uri = url(self.app, target)?;
            let mut hash = DefaultHasher::new();
            (self.block, id, target.label()).hash(&mut hash);
            Some((hash.finish() as u32, uri))
        });
        self.hyperlink = uri.is_some();
        if let Some((id, uri)) = uri {
            let _ = write!(self.output, "\x1b]8;id=z{id:08x};{uri}\x1b\\");
        }
    }

    pub(super) fn finish(mut self, surface: Option<Surface>, remaining: usize) {
        self.target(None);
        if self.app.capabilities.color != ColorMode::None
            && surface.is_some_and(|surface| self.app.palette.surface(surface) != Color::Reset)
        {
            self.style(Style::default(), surface);
            self.output.push_str(&" ".repeat(remaining));
        }
    }
}
