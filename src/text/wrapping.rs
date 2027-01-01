//! Plain-text consumers share the same grapheme boundaries as styled prose.
//! Keep the original glyphs and copy ranges intact until the final conversion.

use super::{
    Glyph, Span, breakable, char_tables, clip, first, glyphs, width, wrap, wrapping_space,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
pub(crate) enum WrapMode {
    Words,
    Balanced,
    /// Preserve every space in a literal comment, including indentation.
    Cells,
}

pub(crate) fn wrap_plain(
    input: &str,
    limit: usize,
    mode: WrapMode,
    cap: Option<(usize, &str)>,
) -> Vec<String> {
    let limit = limit.max(1);
    let mut rows = Vec::<String>::new();
    let mut push = |row: String| {
        if let Some((max_rows, mark)) = cap
            && rows.len() == max_rows
        {
            if let Some(last) = rows.last_mut() {
                let mark = clip(mark, limit);
                last.truncate(clip(last, limit - width(mark)).len());
                last.push_str(mark);
            }
            return false;
        }
        rows.push(row);
        true
    };
    for line in input.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if matches!(mode, WrapMode::Cells) {
            // A pasted comment can be arbitrarily long. Stop at the preview
            // cap without shaping or allocating the rest of that paragraph.
            let mut start = 0;
            let mut used = 0;
            for (i, g) in line.grapheme_indices(true) {
                let w = super::grapheme_width(g);
                if used > 0 && used + w > limit {
                    if !push(line[start..i].to_owned()) {
                        return rows;
                    }
                    start = i;
                    used = 0;
                }
                used += w;
            }
            if !push(line[start..].to_owned()) {
                return rows;
            }
            continue;
        }
        let items = glyphs(&[Span::new(line)], false);
        let mut ranges = wrap(&items, limit);
        if matches!(mode, WrapMode::Balanced) {
            balance_tail(&items, &mut ranges, limit);
        }
        for range in ranges {
            if !push(items[range].iter().map(|g| g.text.as_str()).collect()) {
                return rows;
            }
        }
    }
    rows
}

// Only reconsider a short final line, never increase the row count or move
// text across an explicit line break. Prefer word boundaries; if the first
// pass had to split an unbreakable token, balance that token by grapheme.
fn balance_tail(items: &[Glyph], lines: &mut [Range<usize>], limit: usize) {
    let [.., penultimate, last] = lines else {
        return;
    };
    let cells = |r: Range<usize>| items[r].iter().map(Glyph::width).sum::<usize>();
    let tail = cells(last.clone());
    let head = cells(penultimate.clone());
    if tail == 0 || head <= tail || (last.len() > 1 && tail > limit / 3) {
        return;
    }
    let mut best = head - tail;
    let start = penultimate.start;
    let end = last.end;
    let hard =
        penultimate.end == last.start && !breakable(&items[last.start - 1], &items[last.start]);
    let total = cells(start..end);
    let mut left = 0;
    let mut i = start;
    while i < end {
        left += items[i].width();
        i += 1;
        let mut next = i;
        let mut right = total - left;
        while next < end && wrapping_space(first(&items[next])) {
            right -= items[next].width();
            next += 1;
        }
        if next == end {
            break;
        }
        let a = first(&items[i - 1]);
        let b = first(&items[next]);
        if left <= limit
            && right <= limit
            && left.abs_diff(right) < best
            && !char_tables::is_kinsoku_no_end(a)
            && !char_tables::is_kinsoku_no_start(b)
            && !char_tables::is_non_breaking_space(a)
            && !char_tables::is_non_breaking_space(b)
            && (hard || i != next || breakable(&items[i - 1], &items[next]))
        {
            best = left.abs_diff(right);
            penultimate.end = i;
            last.start = next;
        }
        left = total - right;
        i = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balance_only_within_the_last_pair_of_a_single_physical_line() {
        let title = "ABCDEFGHIJKLMNOPQRSTUVWXY";
        let balanced = wrap_plain(title, 24, WrapMode::Balanced, None);
        assert_eq!(balanced.concat(), title);
        assert_eq!(balanced.len(), 2);
        assert_eq!(balanced[0].len().abs_diff(balanced[1].len()), 1);
        assert_eq!(wrap_plain(title, 24, WrapMode::Words, None)[1], "Y");
        assert_eq!(
            wrap_plain("a b c d\nX", 5, WrapMode::Balanced, None),
            ["a b", "c d", "X"]
        );
        assert_eq!(
            wrap_plain("一二三四五", 8, WrapMode::Balanced, None),
            ["一二", "三四五"]
        );
        assert_eq!(
            wrap_plain("one_two_three", 8, WrapMode::Balanced, None),
            ["one_two_", "three"]
        );
    }

    #[test]
    fn row_cap_reserves_ellipsis_without_splitting_a_grapheme() {
        assert_eq!(
            wrap_plain("abc\ndef", 3, WrapMode::Cells, Some((1, "~"))),
            ["ab~"]
        );
        assert_eq!(
            wrap_plain("  中\nA", 4, WrapMode::Cells, Some((1, "…"))),
            ["  …"]
        );
        assert_eq!(
            wrap_plain("e\u{301}xx", 2, WrapMode::Cells, Some((1, "…"))),
            ["e\u{301}…"]
        );
        assert_eq!(
            wrap_plain("abc", 3, WrapMode::Cells, Some((1, "…"))),
            ["abc"]
        );
        assert!(wrap_plain("abc", 3, WrapMode::Cells, Some((0, "…"))).is_empty());
    }
}
