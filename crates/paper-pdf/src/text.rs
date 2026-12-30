//! Text selection on one page: which character is under a point, the
//! rectangles of the selected lines, and the selected text. Pure geometry on
//! the characters `Pdf::text` returns, so the reader and the tests need no
//! PDFium.

use std::ops::Range;

use paper_ids::Identifier;
use unicode_normalization::char::decompose_canonical;

use crate::{Rect, TextChar};

/// The character under `(x, y)` (PDF user space), or else the nearest one.
/// Nearness counts the vertical distance four times, so a point between two
/// words of a line picks that line, not the line above. `None` when the page
/// has no text with boxes.
pub fn char_at(chars: &[TextChar], x: f32, y: f32) -> Option<usize> {
    let distance = |rect: &Rect| {
        let dx = (rect.left - x).max(x - rect.right).max(0.);
        let dy = (rect.bottom - y).max(y - rect.top).max(0.);
        dx + 4. * dy
    };
    chars
        .iter()
        .enumerate()
        .filter_map(|(index, char)| char.rect.map(|rect| (index, distance(&rect))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// The caret position for `(x, y)`: the boundary before the nearest
/// character, or after it when the point is past its middle. A drag selects
/// the characters between two carets, so a click without a drag selects
/// nothing.
pub fn caret_at(chars: &[TextChar], x: f32, y: f32) -> Option<usize> {
    let index = char_at(chars, x, y)?;
    let rect = chars[index].rect?;
    Some(if x > (rect.left + rect.right) / 2. {
        index + 1
    } else {
        index
    })
}

/// The line around character `index`, from PDFium's line break before it to
/// the one after it, for a triple click.
pub fn line_at(chars: &[TextChar], index: usize) -> Range<usize> {
    let is_break = |char: &TextChar| matches!(char.ch, '\r' | '\n');
    let index = index.min(chars.len());
    let start = chars[..index]
        .iter()
        .rposition(is_break)
        .map_or(0, |at| at + 1);
    let end = chars[index..]
        .iter()
        .position(is_break)
        .map_or(chars.len(), |at| index + at);
    start..end
}

/// The word around character `index`: letters, digits, and the marks inside
/// words such as "don't" and "state-of-the-art". A space or other character
/// is a word of its own.
pub fn word_at(chars: &[TextChar], index: usize) -> Range<usize> {
    let in_word =
        |char: &TextChar| char.ch.is_alphanumeric() || matches!(char.ch, '\'' | '’' | '-');
    if !chars.get(index).is_some_and(in_word) {
        return index..(index + 1).min(chars.len());
    }
    let start = chars[..index]
        .iter()
        .rposition(|char| !in_word(char))
        .map_or(0, |at| at + 1);
    let end = chars[index..]
        .iter()
        .position(|char| !in_word(char))
        .map_or(chars.len(), |at| index + at);
    start..end
}

/// One rectangle per line of the characters in `range`, as the library
/// stores highlights: a character joins the line when its vertical middle is
/// inside the line and it does not start far to the left of the line's end
/// (the next column). Characters without boxes are skipped.
pub fn line_rects(chars: &[TextChar], range: Range<usize>) -> Vec<Rect> {
    let mut lines: Vec<Rect> = Vec::new();
    for rect in chars[clamp(range, chars.len())]
        .iter()
        .filter_map(|char| char.rect)
    {
        let middle = (rect.bottom + rect.top) / 2.;
        match lines.last_mut() {
            Some(line)
                if middle > line.bottom
                    && middle < line.top
                    && rect.left > line.left - (line.top - line.bottom) =>
            {
                line.left = line.left.min(rect.left);
                line.right = line.right.max(rect.right);
                line.bottom = line.bottom.min(rect.bottom);
                line.top = line.top.max(rect.top);
            }
            _ => lines.push(rect),
        }
    }
    lines
}

/// The text of `range` as the user copies it: PDFium's line breaks stay as
/// `\n`, without the `\r`. PDFium gives a hyphen that splits a word at a line
/// end as U+0002 and usually drops the break after it; that comes back as the
/// printed hyphen and a break, so no control character reaches the clipboard
/// or a highlight.
pub fn text_in(chars: &[TextChar], range: Range<usize>) -> String {
    let chars = &chars[clamp(range, chars.len())];
    let mut text = String::with_capacity(chars.len());
    for (index, char) in chars.iter().enumerate() {
        match char.ch {
            '\r' => {}
            '\u{2}' => {
                text.push('-');
                let next = chars.get(index + 1).map(|next| next.ch);
                if !matches!(next, Some('\r' | '\n') | None) {
                    text.push('\n');
                }
            }
            ch => text.push(ch),
        }
    }
    text
}

/// The DOIs and arXiv IDs printed on a page, each with the characters it
/// covers, as `paper_ids::find_identifiers` finds them in the page's text.
/// A line-end hyphen (U+0002) reads as the hyphen it is printed as.
pub fn identifiers(chars: &[TextChar]) -> Vec<(Range<usize>, Identifier)> {
    let mut text = String::with_capacity(chars.len());
    let mut starts = Vec::with_capacity(chars.len() + 1);
    for char in chars {
        starts.push(text.len());
        text.push(if char.ch == '\u{2}' { '-' } else { char.ch });
    }
    starts.push(text.len());
    let index = |byte: usize| starts.partition_point(|&start| start < byte);
    paper_ids::find_identifiers(&text)
        .into_iter()
        .map(|(bytes, identifier)| (index(bytes.start)..index(bytes.end), identifier))
        .collect()
}

/// Where `query` occurs in a page's text, as character ranges, for search.
/// Case does not count, a run of spaces and line breaks counts as one
/// space, and a word that a hyphen splits at a line end (PDFium's U+0002)
/// counts as whole, so "foundation" finds "founda-" and "tion" on two
/// lines. A letter typed without an accent finds it with any accent, and a
/// letter typed with one finds only that, so "nhan dang" finds "nhận dạng"
/// and "má" does not find "mà". Matches do not overlap.
pub fn find(chars: &[TextChar], query: &str) -> Vec<Range<usize>> {
    let needle = fold(query.trim().chars());
    let haystack = fold(chars.iter().map(|char| char.ch));
    let mut found = Vec::new();
    if needle.is_empty() {
        return found;
    }
    let mut at = 0;
    while at + needle.len() <= haystack.len() {
        let window = &haystack[at..at + needle.len()];
        if window.iter().zip(&needle).all(|(have, want)| {
            have.ch == want.ch && (want.accents == 0 || have.accents == want.accents)
        }) {
            found.push(window[0].start..window[needle.len() - 1].end);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// One letter or other character of a text, as [`find`] compares it.
struct Folded {
    ch: char,
    /// The accents on `ch`, one bit for each of U+0300 to U+036F, so the
    /// order a PDF stores them in does not count.
    accents: u128,
    /// The characters it came from: the letter and the combining marks
    /// after it.
    start: usize,
    end: usize,
}

/// The characters without case and with their accents apart, spaces
/// collapsed, and split hyphens joined, as [`find`] compares them.
fn fold(chars: impl Iterator<Item = char>) -> Vec<Folded> {
    let mut folded: Vec<Folded> = Vec::with_capacity(chars.size_hint().0);
    let mut joined = false;
    for (index, ch) in chars.enumerate() {
        let letter = |ch| Folded {
            ch,
            accents: 0,
            start: index,
            end: index + 1,
        };
        if ch == '\u{2}' {
            joined = true;
        } else if ch.is_whitespace() {
            // The line break after a split hyphen joins the word.
            if !joined && folded.last().is_none_or(|last| last.ch != ' ') {
                folded.push(letter(' '));
            }
        } else {
            joined = false;
            fold_char(ch, |part| match folded.last_mut() {
                Some(last) if is_accent(part) && last.ch.is_ascii_alphabetic() => {
                    last.accents |= 1 << (part as u32 - 0x300);
                    last.end = index + 1;
                }
                _ => folded.push(letter(part)),
            });
        }
    }
    folded
}

/// Gives `ch` to `emit` in lowercase, and an accented Latin letter as the
/// plain letter and then its accents as combining marks. The Vietnamese "đ"
/// is a letter of its own in Unicode; it comes as "d" and a stroke. Other
/// scripts stay whole: a mark on their letters often makes another letter,
/// as in the Russian "й".
pub fn fold_char(ch: char, mut emit: impl FnMut(char)) {
    if ch.is_ascii() {
        emit(ch.to_ascii_lowercase());
        return;
    }
    for lower in ch.to_lowercase() {
        if lower == 'đ' {
            emit('d');
            emit('\u{335}');
        } else {
            let mut latin = None;
            decompose_canonical(lower, |part| match latin {
                None => {
                    latin = Some(part.is_ascii_alphabetic());
                    emit(if latin == Some(true) { part } else { lower });
                }
                Some(true) => emit(part),
                Some(false) => {}
            });
        }
    }
}

/// Whether `ch` is an accent that [`fold_char`] takes off a letter, or that
/// a text stores after one.
pub fn is_accent(ch: char) -> bool {
    matches!(ch, '\u{300}'..='\u{36f}')
}

fn clamp(range: Range<usize>, len: usize) -> Range<usize> {
    range.start.min(len)..range.end.min(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two lines of 10 pt text, 14 pt apart: "ab cd" from x 0 and "ef" from
    /// x 0, each letter 6 pt wide, with PDFium's generated space and line
    /// break between them (no boxes). A third "gh" stands at x 300 on the
    /// first line's height, as a second column does.
    fn page() -> Vec<TextChar> {
        let letter = |ch, left: f32, bottom: f32| TextChar {
            ch,
            rect: Some(Rect {
                left,
                bottom,
                right: left + 6.,
                top: bottom + 10.,
            }),
        };
        let generated = |ch| TextChar { ch, rect: None };
        vec![
            letter('a', 0., 100.),
            letter('b', 6., 100.),
            generated(' '),
            letter('c', 18., 100.),
            letter('d', 24., 100.),
            generated('\r'),
            generated('\n'),
            letter('e', 0., 86.),
            letter('f', 6., 86.),
            generated(' '),
            letter('g', 300., 100.),
            letter('h', 306., 100.),
        ]
    }

    #[test]
    fn finds_the_character_under_or_nearest_a_point() {
        let chars = page();
        assert_eq!(char_at(&chars, 20., 105.), Some(3), "inside c");
        // In the gap between "b" and "c", nearer b's right edge.
        assert_eq!(char_at(&chars, 13., 105.), Some(1));
        // Past the end of line two and 0.5 pt above it, under "c" of line
        // one (3.5 pt away). Dragging along the end of a line keeps that
        // line: f, which a plain distance would lose to c.
        assert_eq!(char_at(&chars, 20., 96.5), Some(8));
        assert_eq!(char_at(&chars, 3., 90.), Some(7), "inside e");
        assert_eq!(char_at(&[], 0., 0.), None);
    }

    #[test]
    fn puts_the_caret_on_the_nearer_side_of_a_character() {
        let chars = page();
        // "c" spans x 18 to 24: its left half puts the caret before it, its
        // right half after it.
        assert_eq!(caret_at(&chars, 20., 105.), Some(3));
        assert_eq!(caret_at(&chars, 22., 105.), Some(4));
        assert_eq!(line_at(&chars, 3), 0..5, "line one, without its break");
        assert_eq!(line_at(&chars, 8), 7..12, "the last line ends the page");
    }

    #[test]
    fn selects_whole_words() {
        let chars = page();
        assert_eq!(word_at(&chars, 1), 0..2);
        assert_eq!(word_at(&chars, 3), 3..5);
        assert_eq!(word_at(&chars, 2), 2..3, "a space is its own word");
        assert_eq!(word_at(&chars, 11), 10..12, "a word that ends the page");
    }

    #[test]
    fn merges_selected_characters_into_one_rect_per_line() {
        let chars = page();
        let rect = |left, bottom, right, top| Rect {
            left,
            bottom,
            right,
            top,
        };
        assert_eq!(
            line_rects(&chars, 1..9),
            [rect(6., 100., 30., 110.), rect(0., 86., 12., 96.)]
        );
        // A column ends at x 312 and the next starts at x 0 on the same
        // height: two rects, not one that spans the gap between columns.
        let columns = [chars[10], chars[11], chars[0], chars[1]];
        assert_eq!(
            line_rects(&columns, 0..4),
            [rect(300., 100., 312., 110.), rect(0., 100., 12., 110.)]
        );
        assert_eq!(line_rects(&chars, 2..3), []);
        assert_eq!(
            line_rects(&chars, 10..99).len(),
            1,
            "a range past the end is cut"
        );
    }

    #[test]
    fn copies_text_with_plain_line_breaks() {
        assert_eq!(text_in(&page(), 0..9), "ab cd\nef");
    }

    #[test]
    fn finds_printed_identifiers_by_character() {
        let chars: Vec<TextChar> = "Café doi:10.1002/anie.2019\u{2}\r\n12345."
            .chars()
            .map(|ch| TextChar { ch, rect: None })
            .collect();
        let found = identifiers(&chars);
        assert_eq!(found.len(), 1);
        let (range, identifier) = &found[0];
        // Counted in characters, though "é" is two bytes.
        assert_eq!(*range, 9..34);
        assert_eq!(identifier.to_string(), "10.1002/anie.2019-12345");
    }

    /// PDFium gives a hyphen that splits a word at a line end as U+0002 and
    /// drops the line break after it. Copies show the printed hyphen.
    #[test]
    fn copies_a_line_end_hyphen_as_printed() {
        let chars = |text: &str| -> Vec<TextChar> {
            text.chars().map(|ch| TextChar { ch, rect: None }).collect()
        };
        assert_eq!(text_in(&chars("founda\u{2}tion"), 0..11), "founda-\ntion");
        // A break that PDFium keeps is not doubled.
        assert_eq!(text_in(&chars("non\u{2}\r\nbank"), 0..10), "non-\nbank");
    }

    // The matches are a list of ranges, so one match is a list of one.
    #[allow(clippy::single_range_in_vec_init)]
    #[test]
    fn finds_text_across_case_line_breaks_and_split_words() {
        let chars = page();
        // "d ef" runs from line one's last letter over the \r\n into line two.
        assert_eq!(find(&chars, "B Cd"), [1..5]);
        assert_eq!(find(&chars, " d ef "), [4..9]);
        assert_eq!(find(&chars, "dEf"), []);
        assert_eq!(find(&chars, "  "), []);
        let chars = |text: &str| -> Vec<TextChar> {
            text.chars().map(|ch| TextChar { ch, rect: None }).collect()
        };
        assert_eq!(find(&chars("founda\u{2}tion"), "Foundation"), [0..11]);
        assert_eq!(find(&chars("non\u{2}\r\nbank"), "nonbank"), [0..10]);
        assert_eq!(find(&chars("aaaa"), "aa"), [0..2, 2..4], "no overlap");
    }

    #[allow(clippy::single_range_in_vec_init)]
    #[test]
    fn finds_accented_letters_by_plain_ones_however_they_are_stored() {
        let chars = |text: &str| -> Vec<TextChar> {
            text.chars().map(|ch| TextChar { ch, rect: None }).collect()
        };
        let whole = chars("Đường nhận dạng");
        assert_eq!(find(&whole, "nhan dang"), [6..15]);
        assert_eq!(find(&whole, "duong"), [0..5]);
        // "ậ" as "a" and two marks, in Unicode's order and in the other one.
        // The match ends after the marks of its last letter.
        for stored in ["nha\u{323}\u{302}", "nha\u{302}\u{323}", "nh\u{e2}\u{323}"] {
            let end = stored.chars().count();
            let text = chars(&format!("{stored}n"));
            assert_eq!(find(&text, "nha"), [0..end], "{stored:?}");
            assert_eq!(find(&text, "nhậ"), [0..end], "{stored:?}");
            assert_eq!(find(&text, "nhâ"), [], "{stored:?}");
        }
        // An accent that is typed counts, for "đ" too.
        assert_eq!(find(&chars("ma má mà"), "ma"), [0..2, 3..5, 6..8]);
        assert_eq!(find(&chars("ma má mà"), "má"), [3..5]);
        assert_eq!(find(&chars("da đa"), "đa"), [3..5]);
        // A mark makes another letter in other scripts.
        assert_eq!(find(&chars("мой"), "мои"), []);
        assert_eq!(find(&chars("각"), "가"), []);
        assert_eq!(find(&chars("が"), "か"), []);
    }
}
