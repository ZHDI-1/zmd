//! The inert subset of HTML used by the reader. Tag and attribute names are
//! ASCII case-insensitive. Values and text remain untouched until decoding.

pub(super) struct Tag<'a> {
    pub name: &'a str,
    pub closing: bool,
    pub self_closing: bool,
    pub attributes: Vec<(&'a str, &'a str)>,
    pub len: usize,
}

impl Tag<'_> {
    pub fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| *value)
    }
}

const TAG_LIMIT: usize = 8192;

pub(super) fn tag(input: &str) -> Option<Tag<'_>> {
    let input = &input[..crate::text::floor_char_boundary(input, TAG_LIMIT)];
    let mut rest = input.strip_prefix('<')?;
    let closing = rest.starts_with('/');
    if closing {
        rest = &rest[1..];
    }
    if !rest.as_bytes().first()?.is_ascii_alphabetic() {
        return None;
    }
    let end = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    let name = &rest[..end];
    rest = &rest[end..];
    let mut attributes = Vec::new();
    loop {
        let trimmed = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let terminator = if trimmed.starts_with('>') {
            Some((false, 1))
        } else if trimmed.starts_with("/>") && !closing {
            Some((true, 2))
        } else {
            None
        };
        if let Some((self_closing, len)) = terminator {
            return Some(Tag {
                name,
                closing,
                self_closing,
                attributes,
                len: input.len() - trimmed.len() + len,
            });
        }
        if closing || trimmed.len() == rest.len() {
            return None;
        }
        let (key, value, tail) = attribute(trimmed)?;
        attributes.push((key, value));
        rest = tail;
    }
}

/// Consume an HTML/Pandoc attribute. Leave the separator for the next caller.
pub(super) fn attribute(input: &str) -> Option<(&str, &str, &str)> {
    let end = input
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
        .count();
    if end == 0 {
        return None;
    }
    let (key, rest) = input.split_at(end);
    let Some(value) = rest
        .trim_start_matches(|c: char| c.is_ascii_whitespace())
        .strip_prefix('=')
    else {
        return Some((key, "", rest));
    };
    let value = value.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if let Some(quote @ ('\'' | '"')) = value.chars().next() {
        let tail = &value[1..];
        let end = tail.find(quote)?;
        return Some((key, &tail[..end], &tail[end + 1..]));
    }
    let end = value
        .bytes()
        .take_while(|b| {
            !b.is_ascii_whitespace() && !matches!(b, b'>' | b'<' | b'=' | b'\'' | b'"' | 96)
        })
        .count();
    (end != 0).then(|| (key, &value[..end], &value[end..]))
}

pub(super) enum Token<'a> {
    Text(&'a str),
    Tag(Tag<'a>),
    Comment,
}

pub(super) fn tokens(input: &str) -> impl Iterator<Item = (usize, Token<'_>)> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        let tail = input.get(offset..).filter(|tail| !tail.is_empty())?;
        let start = offset;
        for (at, _) in tail.match_indices('<') {
            let markup = &tail[at..];
            let parsed = if let Some(comment) = markup.strip_prefix("<!--") {
                let end = comment.find("-->").map_or(markup.len(), |end| end + 7);
                Some((end, Token::Comment))
            } else {
                tag(markup).map(|tag| (tag.len, Token::Tag(tag)))
            };
            if let Some((len, token)) = parsed {
                if at != 0 {
                    offset += at;
                    return Some((start, Token::Text(&tail[..at])));
                }
                offset += len;
                return Some((start, token));
            }
        }
        offset = input.len();
        Some((start, Token::Text(tail)))
    })
}

pub(super) fn decode(input: &str) -> String {
    let mut output = String::new();
    let mut rest = input;
    while let Some(at) = rest.find('&') {
        output.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let decoded = rest
            .get(..crate::text::floor_char_boundary(rest, 16))
            .and_then(|head| head.split_once(';'))
            .and_then(|(name, _)| entity(name).map(|c| (name.len() + 1, c)));
        if let Some((len, c)) = decoded {
            output.push(c);
            rest = &rest[len..];
        } else {
            output.push('&');
        }
    }
    output.push_str(rest);
    output
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        _ => {
            let digits = name.strip_prefix('#')?;
            let number = if let Some(hex) = digits.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                digits.parse().ok()?
            };
            char::from_u32(number).filter(|c| *c != '\0').unwrap_or('�')
        }
    })
}
