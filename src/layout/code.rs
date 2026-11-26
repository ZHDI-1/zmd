use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, LazyLock},
};

use syntect::{easy::HighlightLines, highlighting::FontStyle, parsing::SyntaxSet};
use two_face::theme::{self, EmbeddedThemeName};

use crate::{
    text::{self, Span, Style},
    theme::Role,
};

type Key = (String, u64, bool, usize);
type StyledLines = Vec<Vec<Span>>;

#[derive(Default)]
pub struct HighlightCache {
    cache: HashMap<Key, (Arc<str>, Arc<StyledLines>)>,
    bytes: usize,
}

static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static THEMES: LazyLock<theme::EmbeddedLazyThemeSet> = LazyLock::new(theme::extra);

impl HighlightCache {
    pub fn get(
        &mut self,
        language: &str,
        file: &str,
        code: &str,
        light: bool,
        limit: usize,
    ) -> Arc<StyledLines> {
        if matches!(language, "text" | "plain" | "diff") && file.is_empty() || limit == 0 {
            return Arc::new(code.split('\n').map(|line| vec![Span::new(line)]).collect());
        }
        let mut hash = DefaultHasher::new();
        code.hash(&mut hash);
        let key = (format!("{language}\0{file}"), hash.finish(), light, limit);
        if let Some((source, styled)) = self.cache.get(&key)
            && source.as_ref() == code
        {
            return Arc::clone(styled);
        }
        let language = match language {
            "sh" => "bash",
            "js" => "javascript",
            "ts" => "typescript",
            _ => language,
        };
        let syntax = SYNTAX.find_syntax_by_token(language).or_else(|| {
            let extension = file.rsplit_once('.')?.1;
            SYNTAX.find_syntax_by_extension(extension)
        });
        let mut highlight = syntax.map(|syntax| {
            HighlightLines::new(
                syntax,
                THEMES.get(if light {
                    EmbeddedThemeName::GruvboxLight
                } else {
                    EmbeddedThemeName::GruvboxDark
                }),
            )
        });
        let styled: StyledLines = code
            .split('\n')
            .map(|line| {
                if line.len() <= limit
                    && let Some(highlight) = highlight.as_mut()
                {
                    let with_newline = format!("{}\n", text::safe(line));
                    if let Ok(parts) = highlight.highlight_line(&with_newline, &SYNTAX) {
                        return parts
                            .into_iter()
                            .filter_map(|(style, s)| {
                                let s = s.strip_suffix('\n').unwrap_or(s);
                                (!s.is_empty()).then(|| Span {
                                    text: s.into(),
                                    style: Style {
                                        role: Role::Syntax([
                                            style.foreground.r,
                                            style.foreground.g,
                                            style.foreground.b,
                                        ]),
                                        bold: style.font_style.contains(FontStyle::BOLD),
                                        italic: style.font_style.contains(FontStyle::ITALIC),
                                        underline: style.font_style.contains(FontStyle::UNDERLINE),
                                        strike: false,
                                    },
                                    ..Span::default()
                                })
                            })
                            .collect();
                    }
                }
                vec![Span::new(line)]
            })
            .collect();
        let styled = Arc::new(styled);
        if code.len() <= 2_000_000 {
            if self.bytes + code.len() > 8_000_000 || self.cache.len() >= 128 {
                self.cache.clear();
                self.bytes = 0;
            }
            self.bytes += code.len();
            self.cache
                .insert(key, (Arc::from(code), Arc::clone(&styled)));
        }
        styled
    }
}
