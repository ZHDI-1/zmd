//! Centralized, zero-allocation character classification, pairing, normalization,
//! script-mapping, and HTML named-entity tables.
//!
//! Keeping these declarative tables in one module avoids scattered non-ASCII
//! character literals across layout, motion, search, and document parsing while
//! making structural invariants easy to test.

/// Unicode replacement character (`U+FFFD`), used when sanitizing control
/// characters or invalid numeric HTML character references.
pub const REPLACEMENT_CHAR: char = '\u{FFFD}';

/// Non-breaking space codepoints preserved across line wrapping (NBSP, figure
/// space, narrow no-break space).
pub const NON_BREAKING_SPACES: &[char] = &['\u{00a0}', '\u{2007}', '\u{202f}'];

/// Returns `true` if `c` is a non-breaking space that suppresses line breaks.
#[inline]
pub fn is_non_breaking_space(c: char) -> bool {
    NON_BREAKING_SPACES.contains(&c)
}

/// Matching ASCII and CJK bracket pairs for `%` motion and bracket text objects.
pub const BRACKET_PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('<', '>'),
    ('（', '）'),
    ('【', '】'),
    ('「', '」'),
    ('『', '』'),
    ('《', '》'),
];

/// Resolves either an opening or closing bracket character to its `(open, close)` pair.
#[inline]
pub fn bracket_pair(ch: char) -> Option<(char, char)> {
    BRACKET_PAIRS
        .iter()
        .copied()
        .find(|&(open, close)| open == ch || close == ch)
}

/// Outer wrapper/prefix/suffix characters trimmed before testing whether a table
/// cell is numeric (parentheses, currency symbols, percent, approximation marks).
pub const NUMERIC_WRAPPER_CHARS: &[char] = &['(', ')', '$', '¥', '￥', '€', '£', '%', '~', '≈'];

/// Non-digit characters permitted inside a numeric table cell (minus sign,
/// sign/decimal/grouping punctuation, ratio/time separators, exponent markers,
/// and multiplication sign).
pub const NUMERIC_BODY_CHARS: &str = "−-+.,/_: eE×";

/// Punctuation characters that act as token break points when measuring table
/// column minimum widths.
pub const TABLE_TOKEN_BREAK_PUNCT: &str = "/?&=_-.:,;()[]{}<>、，。；：？！（）【】「」『』《》";

/// Returns `true` if `c` is an ASCII digit or one of [`NUMERIC_BODY_CHARS`].
#[inline]
pub fn is_numeric_body_char(c: char) -> bool {
    c.is_ascii_digit() || NUMERIC_BODY_CHARS.contains(c)
}

/// Returns `true` if `c` is a punctuation token boundary in [`TABLE_TOKEN_BREAK_PUNCT`].
#[inline]
pub fn is_table_token_break_punct(c: char) -> bool {
    TABLE_TOKEN_BREAK_PUNCT.contains(c)
}

/// Kinsoku line-end-prohibited characters (行末禁則): opening brackets and quotes
/// that must not be orphaned at the end of a wrapped line.
pub const KINSOKU_NO_END: &str = "（【《「“‘『〈〔〖［｛";

/// Kinsoku line-start-prohibited characters (行頭禁則): closing brackets/quotes,
/// CJK punctuation, prolonged/ellipsis marks, and small Japanese kana that must
/// not start a wrapped line.
pub const KINSOKU_NO_START: &str =
    "。，、；：？！）】》」”’…—』〉〕〗］｝％．～ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ";

/// Returns `true` if `c` is prohibited at the end of a wrapped line ([`KINSOKU_NO_END`]).
#[inline]
pub fn is_kinsoku_no_end(c: char) -> bool {
    KINSOKU_NO_END.contains(c)
}

/// Returns `true` if `c` is prohibited at the start of a wrapped line ([`KINSOKU_NO_START`]).
#[inline]
pub fn is_kinsoku_no_start(c: char) -> bool {
    KINSOKU_NO_START.contains(c)
}

/// Source characters supported by Unicode superscript translation (1-to-1 with [`SUPERSCRIPT_TARGET`]).
pub const SUPERSCRIPT_SOURCE: &str =
    "0123456789+-=()inabcdefghjklmoprstuvwxyzABDEGHIJKLMNOPRTUVWαβγδεθφιχ";

/// Target Unicode superscript characters (1-to-1 with [`SUPERSCRIPT_SOURCE`]).
pub const SUPERSCRIPT_TARGET: &str =
    "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁱⁿᵃᵇᶜᵈᵉᶠᵍʰʲᵏˡᵐᵒᵖʳˢᵗᵘᵛʷˣʸᶻᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵅᵝᵞᵟᵋᶿᵠᶥᵡ";

/// Source characters supported by Unicode subscript translation (1-to-1 with [`SUBSCRIPT_TARGET`]).
pub const SUBSCRIPT_SOURCE: &str = "0123456789+-=()aehijklmnoprstuvxβγρφχ";

/// Target Unicode subscript characters (1-to-1 with [`SUBSCRIPT_SOURCE`]).
pub const SUBSCRIPT_TARGET: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓᵦᵧᵨᵩᵪ";

fn translate_char(c: char, from: &str, to: &str) -> Option<char> {
    from.chars()
        .position(|candidate| candidate == c)
        .and_then(|i| to.chars().nth(i))
}

/// Translates a single character to its Unicode superscript equivalent, if supported.
#[inline]
pub fn superscript_char(c: char) -> Option<char> {
    translate_char(c, SUPERSCRIPT_SOURCE, SUPERSCRIPT_TARGET)
}

/// Translates a single character to its Unicode subscript equivalent, if supported.
#[inline]
pub fn subscript_char(c: char) -> Option<char> {
    translate_char(c, SUBSCRIPT_SOURCE, SUBSCRIPT_TARGET)
}

/// Search and fuzzy-matching punctuation/whitespace normalization groups mapping
/// non-ASCII spaces, CJK punctuation, smart quotes, brackets, and dashes to ASCII.
pub const PUNCT_NORMALIZATION: &[(&[char], char)] = &[
    (&['\u{3000}', '\u{00a0}', '\u{2007}', '\u{202f}'], ' '),
    (&['、', '﹑'], ','),
    (&['。', '｡'], '.'),
    (&['「', '『', '“', '”', '〝', '〞'], '"'),
    (&['‘', '’'], '\''),
    (&['【', '〔'], '['),
    (&['】', '〕'], ']'),
    (&['〈', '《'], '<'),
    (&['〉', '》'], '>'),
    (&['—', '–', '−'], '-'),
];

/// Normalizes fullwidth ASCII (`U+FF01..=U+FF5E`), CJK/typographic punctuation,
/// and non-ASCII spaces into their ASCII equivalents. Returns `None` if `c` needs
/// no normalization.
#[inline]
pub fn normalize_punct(c: char) -> Option<char> {
    if c.is_ascii() {
        return None;
    }
    if ('\u{ff01}'..='\u{ff5e}').contains(&c) {
        return char::from_u32(c as u32 - 0xfee0);
    }
    PUNCT_NORMALIZATION
        .iter()
        .find_map(|&(sources, target)| sources.contains(&c).then_some(target))
}

/// Named HTML entities decoded by the inert HTML parser.
pub const HTML_NAMED_ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{00a0}'),
    ("mdash", '—'),
    ("ndash", '–'),
    ("hellip", '…'),
];

/// Looks up a named HTML entity (without leading `&` or trailing `;`).
#[inline]
pub fn lookup_html_entity(name: &str) -> Option<char> {
    HTML_NAMED_ENTITIES
        .iter()
        .find_map(|&(key, ch)| (key == name).then_some(ch))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn superscript_and_subscript_tables_have_matching_lengths_and_unique_sources() {
        assert_eq!(
            SUPERSCRIPT_SOURCE.chars().count(),
            SUPERSCRIPT_TARGET.chars().count()
        );
        assert_eq!(
            SUBSCRIPT_SOURCE.chars().count(),
            SUBSCRIPT_TARGET.chars().count()
        );

        let sup_sources: HashSet<char> = SUPERSCRIPT_SOURCE.chars().collect();
        assert_eq!(sup_sources.len(), SUPERSCRIPT_SOURCE.chars().count());
        let sub_sources: HashSet<char> = SUBSCRIPT_SOURCE.chars().collect();
        assert_eq!(sub_sources.len(), SUBSCRIPT_SOURCE.chars().count());

        for (src, dst) in SUPERSCRIPT_SOURCE.chars().zip(SUPERSCRIPT_TARGET.chars()) {
            assert_eq!(superscript_char(src), Some(dst));
        }
        for (src, dst) in SUBSCRIPT_SOURCE.chars().zip(SUBSCRIPT_TARGET.chars()) {
            assert_eq!(subscript_char(src), Some(dst));
        }
        assert_eq!(superscript_char('q'), None);
        assert_eq!(subscript_char('z'), None);
    }

    #[test]
    fn bracket_pairs_are_unique_and_resolve_both_ends() {
        let mut seen = HashSet::new();
        for &(open, close) in BRACKET_PAIRS {
            assert_ne!(open, close);
            assert!(seen.insert(open), "duplicate bracket char {open:?}");
            assert!(seen.insert(close), "duplicate bracket char {close:?}");
            assert_eq!(bracket_pair(open), Some((open, close)));
            assert_eq!(bracket_pair(close), Some((open, close)));
        }
        assert_eq!(bracket_pair('a'), None);
        assert_eq!(bracket_pair(' '), None);
    }

    #[test]
    fn html_named_entities_have_unique_lowercase_keys() {
        let mut seen = HashSet::new();
        for &(key, ch) in HTML_NAMED_ENTITIES {
            assert!(!key.is_empty());
            assert!(
                key.bytes().all(|b| b.is_ascii_lowercase()),
                "entity key {key:?} must be ASCII lowercase"
            );
            assert!(seen.insert(key), "duplicate HTML entity key {key:?}");
            assert_eq!(lookup_html_entity(key), Some(ch));
        }
        assert_eq!(lookup_html_entity("AMP"), None);
        assert_eq!(lookup_html_entity("unknown"), None);
    }

    #[test]
    fn punct_normalization_has_unique_sources_and_maps_expected_chars() {
        let mut seen = HashSet::new();
        for &(sources, target) in PUNCT_NORMALIZATION {
            assert!(target.is_ascii(), "target {target:?} must be ASCII");
            for &src in sources {
                assert!(!src.is_ascii(), "source {src:?} must be non-ASCII");
                assert!(
                    !('\u{ff01}'..='\u{ff5e}').contains(&src),
                    "source {src:?} overlaps fullwidth ASCII range"
                );
                assert!(seen.insert(src), "duplicate normalization source {src:?}");
                assert_eq!(normalize_punct(src), Some(target));
            }
        }

        // Spot-check CJK, dash, space, and fullwidth ASCII mappings.
        assert_eq!(normalize_punct('\u{3000}'), Some(' '));
        assert_eq!(normalize_punct('、'), Some(','));
        assert_eq!(normalize_punct('。'), Some('.'));
        assert_eq!(normalize_punct('「'), Some('"'));
        assert_eq!(normalize_punct('’'), Some('\''));
        assert_eq!(normalize_punct('【'), Some('['));
        assert_eq!(normalize_punct('】'), Some(']'));
        assert_eq!(normalize_punct('《'), Some('<'));
        assert_eq!(normalize_punct('》'), Some('>'));
        assert_eq!(normalize_punct('—'), Some('-'));
        assert_eq!(normalize_punct('！'), Some('!'));
        assert_eq!(normalize_punct('Ａ'), Some('A'));
        assert_eq!(normalize_punct('～'), Some('~'));
        assert_eq!(normalize_punct('a'), None);
        assert_eq!(normalize_punct(' '), None);
        assert_eq!(normalize_punct('中'), None);
    }

    #[test]
    fn kinsoku_and_table_tables_are_disjoint_and_deduplicated() {
        let no_end: HashSet<char> = KINSOKU_NO_END.chars().collect();
        let no_start: HashSet<char> = KINSOKU_NO_START.chars().collect();
        assert_eq!(no_end.len(), KINSOKU_NO_END.chars().count());
        assert_eq!(no_start.len(), KINSOKU_NO_START.chars().count());
        assert!(no_end.is_disjoint(&no_start));

        for ch in KINSOKU_NO_END.chars() {
            assert!(is_kinsoku_no_end(ch));
            assert!(!is_kinsoku_no_start(ch));
        }
        for ch in KINSOKU_NO_START.chars() {
            assert!(is_kinsoku_no_start(ch));
            assert!(!is_kinsoku_no_end(ch));
        }

        let wrappers: HashSet<char> = NUMERIC_WRAPPER_CHARS.iter().copied().collect();
        assert_eq!(wrappers.len(), NUMERIC_WRAPPER_CHARS.len());
        let body: HashSet<char> = NUMERIC_BODY_CHARS.chars().collect();
        assert_eq!(body.len(), NUMERIC_BODY_CHARS.chars().count());
        let tok: HashSet<char> = TABLE_TOKEN_BREAK_PUNCT.chars().collect();
        assert_eq!(tok.len(), TABLE_TOKEN_BREAK_PUNCT.chars().count());

        assert!(is_numeric_body_char('7'));
        assert!(is_numeric_body_char('−'));
        assert!(is_numeric_body_char('×'));
        assert!(!is_numeric_body_char('z'));
        assert!(is_table_token_break_punct('/'));
        assert!(is_table_token_break_punct('。'));
        assert!(!is_table_token_break_punct('a'));
        assert!(is_non_breaking_space('\u{00a0}'));
        assert!(!is_non_breaking_space(' '));
        assert_eq!(REPLACEMENT_CHAR, '\u{FFFD}');
    }
}
