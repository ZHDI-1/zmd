use std::{
    collections::{HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    path::Path,
    sync::{Arc, LazyLock},
};

use syntect::{
    easy::HighlightLines,
    highlighting::FontStyle,
    parsing::{SyntaxReference, SyntaxSet},
};
use two_face::theme::{self, EmbeddedThemeName};

use crate::{
    text::{self, Span, Style},
    theme::{Role, SyntaxTheme},
};

pub type StyledLines = Vec<Vec<Span>>;

const MAX_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 128;
const MAX_HIGHLIGHT_BYTES: usize = 2 * 1024 * 1024;
const MAX_HIGHLIGHT_LINES: usize = 10_000;
const MAX_HIGHLIGHT_SPANS: usize = 32_768;
const MAX_ANSI_LINE_SPANS: usize = 256;
const MAX_SGR_BYTES: usize = 128;
const MAX_FIRST_LINE_BYTES: usize = 256;

#[derive(Default)]
pub struct HighlightCache {
    entries: VecDeque<CacheEntry>,
    bytes: usize,
}

struct CacheEntry {
    language: Box<str>,
    file: Box<str>,
    hash: u64,
    theme: SyntaxTheme,
    limit: usize,
    source: Box<str>,
    styled: Arc<StyledLines>,
    bytes: usize,
}

static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static THEMES: LazyLock<theme::EmbeddedLazyThemeSet> = LazyLock::new(theme::extra);
static SYNTAX_TOKENS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    SYNTAX
        .syntaxes()
        .iter()
        .flat_map(|syntax| std::iter::once(&syntax.name).chain(&syntax.file_extensions))
        .map(|token| token.to_ascii_lowercase())
        .collect()
});

fn language_token(language: &str) -> &str {
    language.trim().trim_start_matches('.')
}

/// Returns the lowercase canonical token for a supported language or alias.
/// Unrecognized tokens retain their spelling after trimming and removing leading dots.
pub fn canonical_language(language: &str) -> &str {
    let language = language_token(language);
    if is_diff_language(language) {
        return "diff";
    }
    let lowercase = if language.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Some(language.to_ascii_lowercase())
    } else {
        None
    };
    let token = lowercase.as_deref().unwrap_or(language);
    match token {
        "bash"
        | "bourne again shell (bash)"
        | "sh"
        | "shell"
        | "zsh"
        | "ksh"
        | "ash"
        | "dash"
        | "shell-session"
        | "shellsession"
        | "console" => "bash",
        "js" | "mjs" | "cjs" | "javascript" => "javascript",
        "jsx" | "tsx" | "typescriptreact" => "tsx",
        "ts" | "mts" | "cts" | "typescript" => "typescript",
        "golang" | "go" => "go",
        "rs" | "rust" => "rust",
        "py" | "py3" | "python3" | "python" => "python",
        "jsonc" | "json5" | "json" => "json",
        "yml" | "yaml" => "yaml",
        "docker" | "dockerfile" | "containerfile" => "dockerfile",
        "psql" | "mysql" | "postgresql" | "postgres" | "sqlite" | "plsql" | "tsql" | "sql" => "sql",
        "tf" | "hcl" | "terraform" => "terraform",
        "proto" | "protobuf" | "protocol buffer" => "proto",
        "gql" | "graphql" => "graphql",
        "logs" | "log" => "log",
        "c++" | "cxx" | "cc" | "cpp" | "hpp" | "hh" | "hxx" => "cpp",
        "h" | "c" => "c",
        "rb" | "ruby" => "ruby",
        "kt" | "kts" | "kotlin" => "kotlin",
        "md" | "markdown" => "markdown",
        "mk" | "makefile" => "makefile",
        "ini" | "cfg" | "conf" => "ini",
        "xml" | "svg" | "plist" => "xml",
        "htm" | "html" => "html",
        "vim" | "viml" | "vimscript" => "viml",
        "text" | "plain" | "txt" | "plaintext" | "plain text" | "none" | "raw" => "text",
        "ansi" | "terminal" | "console-ansi" => "ansi",
        _ if lowercase.is_some() => SYNTAX_TOKENS.get(token).map_or(language, String::as_str),
        _ => language,
    }
}

pub fn is_diff_language(language: &str) -> bool {
    let token = language_token(language);
    ["diff", "patch", "udiff"]
        .iter()
        .any(|alias| token.eq_ignore_ascii_case(alias))
}

pub fn is_ansi_language(language: &str) -> bool {
    canonical_language(language) == "ansi"
}

/// Looks for a shebang or other grammar marker in at most 256 bytes of the first line.
pub fn infer_language(first_line: &str) -> Option<&'static str> {
    let prefix =
        &first_line[..crate::text::floor_char_boundary(first_line, MAX_FIRST_LINE_BYTES)];
    let line = prefix.split('\n').next()?.trim_end_matches('\r');
    SYNTAX
        .find_syntax_by_first_line(line)
        .map(|syntax| canonical_language(&syntax.name))
}

fn syntax_for_language(language: &str) -> Option<&'static SyntaxReference> {
    match language {
        "c" => SYNTAX.find_syntax_by_name("C"),
        "cpp" => SYNTAX.find_syntax_by_name("C++"),
        "" | "text" | "ansi" => None,
        _ => SYNTAX.find_syntax_by_token(language),
    }
}

fn syntax_for_path(path: &Path) -> Option<&'static SyntaxReference> {
    if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
        if let Some(syntax) = SYNTAX.find_syntax_by_extension(name) {
            return Some(syntax);
        }
        if name.eq_ignore_ascii_case("Containerfile") {
            return syntax_for_language("dockerfile");
        }
        if name.eq_ignore_ascii_case("Justfile") {
            // The bundle has no Just grammar. Makefile highlights its recipe syntax.
            return syntax_for_language("makefile");
        }
    }
    let extension = path.extension()?.to_str()?;
    match canonical_language(extension) {
        "text" => Some(SYNTAX.find_syntax_plain_text()),
        language => syntax_for_language(language),
    }
}

/// Picks a fence language for a source path without opening the file.
#[allow(
    dead_code,
    reason = "Available to the source-file viewer in the next layout change"
)]
pub fn detect_language_for_path(path: &Path) -> String {
    syntax_for_path(path)
        .map_or("text", |syntax| canonical_language(&syntax.name))
        .to_owned()
}

impl HighlightCache {
    pub fn get(
        &mut self,
        language: &str,
        file: &str,
        code: &str,
        light: bool,
        limit: usize,
    ) -> Arc<StyledLines> {
        let theme = if light {
            SyntaxTheme::GruvboxLight
        } else {
            SyntaxTheme::GruvboxDark
        };
        self.get_with_theme(language, file, code, theme, limit)
    }

    pub fn get_with_theme(
        &mut self,
        language: &str,
        file: &str,
        code: &str,
        theme: SyntaxTheme,
        limit: usize,
    ) -> Arc<StyledLines> {
        // The layout owns insertion/deletion surfaces for a bare diff fence.
        let bare_diff = file.is_empty() && language.eq_ignore_ascii_case("diff");
        let header_language = language_token(language).eq_ignore_ascii_case("h");
        let path = Path::new(file);
        let language = match path.extension().and_then(|ext| ext.to_str()) {
            Some("m") if header_language => "objective-c",
            Some(ext) if header_language && (ext == "M" || ext.eq_ignore_ascii_case("mm")) => {
                "objective-c++"
            }
            _ => canonical_language(language),
        };
        let ansi = is_ansi_language(language);
        if !ansi && (limit == 0 || bare_diff || (language == "text" && file.is_empty())) {
            return Arc::new(plain_lines(code));
        }

        let hash = (code.len() <= MAX_HIGHLIGHT_BYTES).then(|| {
            let mut hash = DefaultHasher::new();
            code.hash(&mut hash);
            hash.finish()
        });
        if let Some(hash) = hash
            && let Some(entry) = self.entries.iter().rev().find(|entry| {
                entry.hash == hash
                    && entry.theme == theme
                    && entry.limit == limit
                    && entry.language.as_ref() == language
                    && entry.file.as_ref() == file
                    && entry.source.as_ref() == code
            })
        {
            return Arc::clone(&entry.styled);
        }

        let styled = if ansi {
            if limit == 0 {
                render_ansi(code, theme.is_light(), 0)
            } else {
                parse_ansi_lines(code, theme.is_light())
            }
        } else {
            let syntax = syntax_for_language(language)
                .or_else(|| syntax_for_path(path))
                .or_else(|| {
                    if language.is_empty() {
                        infer_language(code).and_then(syntax_for_language)
                    } else {
                        None
                    }
                });
            match syntax {
                Some(syntax) if syntax.scope != SYNTAX.find_syntax_plain_text().scope => {
                    highlight_lines(code, syntax, theme, limit)
                }
                _ => return Arc::new(plain_lines(code)),
            }
        };
        let styled = Arc::new(styled);

        if let Some(hash) = hash {
            let bytes = code.len() + language.len() + file.len() + styled_size(&styled);
            if bytes <= MAX_CACHE_BYTES {
                while self.bytes + bytes > MAX_CACHE_BYTES
                    || self.entries.len() >= MAX_CACHE_ENTRIES
                {
                    let oldest = self.entries.pop_front().expect("cache accounting drift");
                    self.bytes -= oldest.bytes;
                }
                self.entries.push_back(CacheEntry {
                    language: language.into(),
                    file: file.into(),
                    hash,
                    theme,
                    limit,
                    source: code.into(),
                    styled: Arc::clone(&styled),
                    bytes,
                });
                self.bytes += bytes;
            }
        }
        styled
    }
}

fn plain_lines(code: &str) -> StyledLines {
    code.split('\n').map(|line| vec![Span::new(line)]).collect()
}

fn styled_size(lines: &[Vec<Span>]) -> usize {
    lines.len() * size_of::<Vec<Span>>()
        + lines
            .iter()
            .flatten()
            .map(|span| 64 + span.text.len())
            .sum::<usize>()
}

fn highlight_lines(
    code: &str,
    syntax: &SyntaxReference,
    theme: SyntaxTheme,
    limit: usize,
) -> StyledLines {
    let theme = THEMES.get(match theme {
        SyntaxTheme::GruvboxLight => EmbeddedThemeName::GruvboxLight,
        SyntaxTheme::GruvboxDark => EmbeddedThemeName::GruvboxDark,
        SyntaxTheme::OneHalfLight => EmbeddedThemeName::OneHalfLight,
        SyntaxTheme::Github => EmbeddedThemeName::Github,
    });
    let mut highlighter = None;
    let mut work_left = MAX_HIGHLIGHT_BYTES;
    let mut spans_left = MAX_HIGHLIGHT_SPANS;
    code.split('\n')
        .enumerate()
        .map(|(index, line)| {
            if index >= MAX_HIGHLIGHT_LINES || work_left == 0 || spans_left == 0 {
                return vec![Span::new(line)];
            }
            if line.len() > limit {
                // The parser cannot carry scopes over a line it never read.
                highlighter = None;
                return vec![Span::new(line)];
            }
            if line.len() >= work_left {
                work_left = 0;
                return vec![Span::new(line)];
            }
            let mut input = text::safe(line);
            input.push('\n');
            // Some grammar patterns rescan the remaining line at each byte.
            // Charge longer lines more to bound that work as well as parsed bytes.
            let work = input.len().saturating_mul(input.len().div_ceil(32));
            if work > work_left {
                work_left = 0;
                return vec![Span::new(line)];
            }
            work_left -= work;
            let parser = highlighter.get_or_insert_with(|| HighlightLines::new(syntax, theme));
            let Ok(parts) = parser.highlight_line(&input, &SYNTAX) else {
                highlighter = None;
                return vec![Span::new(line)];
            };
            if parts.len() > spans_left {
                spans_left = 0;
                return vec![Span::new(line)];
            }
            spans_left -= parts.len();
            parts
                .into_iter()
                .filter_map(|(style, part)| {
                    let part = part.strip_suffix('\n').unwrap_or(part);
                    (!part.is_empty()).then(|| Span {
                        text: part.into(),
                        style: Style {
                            role: Role::Syntax([
                                style.foreground.r,
                                style.foreground.g,
                                style.foreground.b,
                            ]),
                            bold: style.font_style.contains(FontStyle::BOLD),
                            italic: style.font_style.contains(FontStyle::ITALIC),
                            underline: style.font_style.contains(FontStyle::UNDERLINE),
                            ..Style::default()
                        },
                        ..Span::default()
                    })
                })
                .collect()
        })
        .collect()
}

#[derive(Default)]
struct AnsiStyle {
    style: Style,
    dim: bool,
}

impl AnsiStyle {
    fn visible_style(&self) -> Style {
        if self.dim {
            Style {
                role: Role::Muted,
                ..self.style
            }
        } else {
            self.style
        }
    }

    fn apply(&mut self, params: &str, light: bool) {
        if params.len() > MAX_SGR_BYTES
            || !params
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b';' | b':'))
        {
            return;
        }

        let mut params = params.split(';');
        while let Some(param) = params.next() {
            let code = if param.is_empty() {
                Some(0)
            } else {
                param.parse::<u8>().ok()
            };
            match code {
                Some(0) => *self = Self::default(),
                Some(1) => self.style.bold = true,
                Some(2) => self.dim = true,
                Some(3) => self.style.italic = true,
                Some(4) => self.style.underline = true,
                Some(9) => self.style.strike = true,
                Some(22) => {
                    self.style.bold = false;
                    self.dim = false;
                }
                Some(23) => self.style.italic = false,
                Some(24) => self.style.underline = false,
                Some(29) => self.style.strike = false,
                Some(39) => self.style.role = Role::Text,
                Some(code @ 30..=37) => {
                    self.style.role = Role::Syntax(ansi_color(code - 30, light))
                }
                Some(code @ 90..=97) => {
                    self.style.role = Role::Syntax(ansi_color(code - 82, light))
                }
                Some(code @ (38 | 48 | 58)) => {
                    // Consume all operands of background and underline colors too.
                    let color = match params.next().and_then(|mode| mode.parse::<u8>().ok()) {
                        Some(5) => params
                            .next()
                            .and_then(|n| n.parse().ok())
                            .map(|n| ansi_color(n, light)),
                        Some(2) => {
                            let rgb =
                                std::array::from_fn(|_| params.next().and_then(|n| n.parse().ok()));
                            match rgb {
                                [Some(r), Some(g), Some(b)] => Some([r, g, b]),
                                _ => None,
                            }
                        }
                        _ => break,
                    };
                    if code == 38
                        && let Some(rgb) = color
                    {
                        self.style.role = Role::Syntax(rgb);
                    }
                }
                _ => {}
            }
        }
    }
}

fn ansi_color(index: u8, light: bool) -> [u8; 3] {
    const DARK: [u32; 16] = [
        0xaca49a, 0xf09089, 0xa9be76, 0xe8b264, 0x8eb6d8, 0xd9a3ce, 0x8dc4ba, 0xe3d9c7, 0xbfb8b0,
        0xffa9a0, 0xc3d58c, 0xffcb78, 0xa7c9f0, 0xeeb9e3, 0xa9dbce, 0xfff5e3,
    ];
    const LIGHT: [u32; 16] = [
        0x292522, 0x8d191d, 0x39591b, 0x704500, 0x204e83, 0x722755, 0x205654, 0x5e594d, 0x423a34,
        0xa32e30, 0x4a611f, 0x795007, 0x315c91, 0x843667, 0x28635c, 0x646052,
    ];
    match index {
        0..=15 => {
            let palette = if light { &LIGHT } else { &DARK };
            let [_, r, g, b] = palette[usize::from(index)].to_be_bytes();
            [r, g, b]
        }
        16..=231 => {
            let cube = index - 16;
            [cube / 36, cube / 6 % 6, cube % 6].map(|n| if n == 0 { 0 } else { 55 + 40 * n })
        }
        _ => [8 + 10 * (index - 232); 3],
    }
}

#[derive(Clone, Copy, Default)]
enum AnsiControl {
    #[default]
    Ground,
    Escape,
    EscapeIntermediate,
    Csi(usize),
    ControlString {
        osc: bool,
        escaped: bool,
    },
}

enum AnsiEvent {
    Text,
    Sgr(Range<usize>),
    Ignore,
}

impl AnsiControl {
    fn consume(&mut self, ch: char, at: usize) -> AnsiEvent {
        if let Self::ControlString { osc, escaped } = self {
            if ch == '\u{9c}'
                || (*osc && ch == '\x07')
                || (*escaped && ch == '\\')
                || matches!(ch, '\x18' | '\x1a')
            {
                *self = Self::Ground;
            } else {
                *escaped = ch == '\x1b';
            }
            return AnsiEvent::Ignore;
        }

        *self = match (ch, *self) {
            ('\x1b', _) => Self::Escape,
            ('\u{9b}', _) => Self::Csi(at + ch.len_utf8()),
            ('\u{9d}', _) | (']', Self::Escape) => Self::ControlString {
                osc: true,
                escaped: false,
            },
            ('\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}', _)
            | ('P' | 'X' | '^' | '_', Self::Escape) => Self::ControlString {
                osc: false,
                escaped: false,
            },
            ('\x18' | '\x1a', _) => Self::Ground,
            ('[', Self::Escape) => Self::Csi(at + 1),
            ('m', Self::Csi(start)) => {
                *self = Self::Ground;
                return AnsiEvent::Sgr(start..at);
            }
            ('\x40'..='\x7e', Self::Csi(_)) => Self::Ground,
            ('\x20'..='\x2f', Self::Escape | Self::EscapeIntermediate) => Self::EscapeIntermediate,
            ('\x30'..='\x7e', Self::Escape | Self::EscapeIntermediate) => Self::Ground,
            (_, Self::Ground) if ch == '\t' || !ch.is_control() => return AnsiEvent::Text,
            (_, state) => state,
        };
        AnsiEvent::Ignore
    }
}

/// Renders SGR attributes and removes other terminal controls from the displayed text.
pub fn parse_ansi_lines(code: &str, light: bool) -> StyledLines {
    render_ansi(code, light, MAX_HIGHLIGHT_SPANS)
}

fn render_ansi(code: &str, light: bool, mut spans_left: usize) -> StyledLines {
    let mut state = AnsiControl::default();
    let mut style = AnsiStyle::default();
    let mut lines = Vec::new();
    let mut line: Vec<Span> = Vec::new();
    let mut plain_tail = String::new();
    let mut at = 0;

    for source in code.split('\n') {
        for (offset, ch) in source.char_indices() {
            let index = at + offset;
            // Continue stripping controls after the styling budget is spent.
            let can_style =
                index < MAX_HIGHLIGHT_BYTES && lines.len() < MAX_HIGHLIGHT_LINES && spans_left > 0;
            match state.consume(ch, index) {
                AnsiEvent::Sgr(params) if can_style => style.apply(&code[params], light),
                AnsiEvent::Text if can_style && plain_tail.is_empty() => {
                    let visible = style.visible_style();
                    if let Some(last) = line.last_mut().filter(|span| span.style == visible) {
                        last.text.push(ch);
                    } else if line.len() < MAX_ANSI_LINE_SPANS {
                        let mut span = Span {
                            style: visible,
                            ..Span::default()
                        };
                        span.text.push(ch);
                        line.push(span);
                        spans_left -= 1;
                    } else {
                        plain_tail.push(ch);
                    }
                }
                AnsiEvent::Text => plain_tail.push(ch),
                _ => {}
            }
        }
        at += source.len();
        if at < code.len() {
            state.consume('\n', at);
            at += 1;
        }
        if !plain_tail.is_empty() || line.is_empty() {
            line.push(Span::new(std::mem::take(&mut plain_tail)));
        }
        lines.push(std::mem::take(&mut line));
    }
    lines
}
