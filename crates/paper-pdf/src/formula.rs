//! The LaTeX of a formula, rebuilt from what the page shows: each
//! character, the kind of font it is set in, its size and where it stands,
//! and the thin lines drawn between the characters. A PDF keeps none of a
//! formula's structure, so a raised "2" is a small "2" a little higher, a
//! fraction is two runs of characters with a line between them, and a tall
//! bracket is a pile of pieces.
//!
//! The work goes from the outside in. The formula is cut into rows that do
//! not overlap. In a row, each drawn line makes a fraction, a root, or a
//! line over or under what it spans; accents go onto their letters; and of
//! what is left, the full size characters on the baseline are the line,
//! and the others are raised or lowered on the character before them or,
//! for a sum or "max", above and below it. Each part is read the same way.
//!
//! Before that, the formula is made whole. The page's layout has the
//! numerator of a fraction, the limits of a sum, and often an exponent as
//! lines of their own, which a drag along the formula's line may not
//! reach. So the selected characters take what their structure ties to
//! them from the characters around: what is over and under a bar next to
//! them, what is under a roof, the accent on a letter, the index under an
//! exponent, and the limits of a sum.
//!
//! It reads what TeX sets. It gives nothing when it meets a symbol it does
//! not know or writes brackets that do not close, so that the caller can
//! copy the characters as before.

use unicode_normalization::UnicodeNormalization;

use crate::layout::{Font, Glyph};
use crate::{Rect, TextChar, tex};

/// The upright words that LaTeX has a command for.
const OPERATORS: [&str; 32] = [
    "Pr", "arccos", "arcsin", "arctan", "arg", "cos", "cosh", "cot", "coth", "csc", "deg", "det",
    "dim", "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log", "max",
    "min", "sec", "sin", "sinh", "sup", "tan", "tanh",
];
/// The upright words that take what is set under them, as a sum does.
const LIMIT_WORDS: [&str; 14] = [
    "Pr", "argmax", "argmin", "det", "essinf", "esssup", "gcd", "inf", "lim", "liminf", "limsup",
    "max", "min", "sup",
];
/// The operators that take what is set under and over them.
const BIG_OPERATORS: &str = "∑∏∐⋃⋂⨄⋀⋁⨆⨀⨁⨂";
/// The pieces a tall bracket is piled up from.
const PIECES: &str = "⎛⎜⎝⎞⎟⎠⎡⎢⎣⎤⎥⎦⎧⎨⎩⎪⎫⎬⎭";

/// What an item is to the items around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// One character.
    Atom,
    /// A character that sits over a letter.
    Accent,
    /// A root sign.
    Radical,
    /// A part that is already LaTeX.
    Group,
    /// An upright word that takes limits, such as "max".
    Word,
    Fraction,
}

/// A character of the formula, or a part of it that is already read. The y
/// coordinates grow down the page, so that `top` is less than `bottom`.
#[derive(Debug, Clone)]
struct Item {
    /// Tells the item from every other, also from a copy of it.
    id: usize,
    /// The LaTeX of a part that is read.
    tex: Option<String>,
    x0: f32,
    x1: f32,
    /// The baseline.
    y: f32,
    size: f32,
    top: f32,
    bottom: f32,
    kind: Kind,
    /// The character of an atom.
    ch: char,
    /// The letters of a [`Kind::Word`].
    word: String,
    font: Font,
    /// Selected, or found to belong to what is selected.
    picked: bool,
}

impl Item {
    fn middle_x(&self) -> f32 {
        (self.x0 + self.x1) / 2.
    }

    fn middle_y(&self) -> f32 {
        (self.top + self.bottom) / 2.
    }

    fn height(&self) -> f32 {
        self.bottom - self.top
    }

    fn is(&self, ch: char) -> bool {
        self.kind == Kind::Atom && self.tex.is_none() && self.ch == ch
    }

    /// A sum, or a word such as "max": what is set under it belongs to it.
    fn takes_limits(&self) -> bool {
        match self.kind {
            Kind::Atom => BIG_OPERATORS.contains(self.ch),
            Kind::Word => LIMIT_WORDS.contains(&self.word.as_str()),
            _ => false,
        }
    }
}

/// A thin horizontal line on the page, with y growing down.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rule {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Rule {
    fn y(&self) -> f32 {
        (self.y0 + self.y1) / 2.
    }

    /// Whether `other` lies over or under this line.
    fn spans(&self, other: &Rule) -> bool {
        let middle = (other.x0 + other.x1) / 2.;
        self.x0 - 1. <= middle && middle <= self.x1 + 1.
    }
}

/// An item on the line with what is raised and lowered on it. A line that
/// starts with a raised item has no item to hang it on.
#[derive(Debug, Default)]
struct Entry {
    item: Option<Item>,
    raised: Vec<Item>,
    lowered: Vec<Item>,
}

impl Entry {
    fn of(item: Item) -> Self {
        Entry {
            item: Some(item),
            ..Entry::default()
        }
    }

    fn holds(&self, id: usize) -> bool {
        self.item.as_ref().is_some_and(|item| item.id == id)
    }

    /// The scripts that `level` (-1 raised, 1 lowered) goes to.
    fn scripts(&mut self, level: i32) -> &mut Vec<Item> {
        if level < 0 {
            &mut self.raised
        } else {
            &mut self.lowered
        }
    }
}

/// The LaTeX of the formula that `chars` are. `around` are the characters
/// near them and `rules` the lines drawn near them: the formula takes
/// those that belong to it, such as the bar and the denominator of a
/// fraction on the selected line. A `displayed` formula stands on lines of
/// its own and loses the number of the equation. `None` when there is no
/// formula or the result cannot be trusted.
pub(crate) fn latex(
    chars: &[(TextChar, Glyph)],
    around: &[(TextChar, Glyph)],
    rules: &[Rect],
    displayed: bool,
) -> Option<String> {
    let mut reader = Reader { ids: 0 };
    let mut items = reader.items(chars, true);
    items.extend(reader.items(around, false));
    let rules: Vec<Rule> = rules
        .iter()
        .map(|rule| Rule {
            x0: rule.left,
            y0: -rule.top,
            x1: rule.right,
            y1: -rule.bottom,
        })
        .collect();
    let (items, rules) = complete(reader.words(merge_pieces(items)), rules);
    let items = if displayed {
        without_number(items)
    } else {
        items
    };
    if items.is_empty() {
        return None;
    }
    let lines: Vec<String> = rows(items, &rules)
        .into_iter()
        .map(|(items, rules)| reader.line(items, rules, 0).0)
        .collect();
    let tex = tidy(&lines.join(" \\\\ "));
    is_sound(&tex).then_some(tex)
}

/// Whether `word` is the name of an operator, which a formula sets in
/// upright letters as text is: "sin", "log", "max".
pub(crate) fn is_operator(word: &str) -> bool {
    OPERATORS.contains(&word) || LIMIT_WORDS.contains(&word)
}

/// Whether `text`, without spaces, is the number of an equation: "(12)",
/// "(3.4a)", or "[5]".
pub(crate) fn is_number(text: &str) -> bool {
    let inner = text
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .or_else(|| {
            text.strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
        });
    inner.is_some_and(|inner| {
        (1..=6).contains(&inner.chars().count())
            && inner.starts_with(|ch: char| ch.is_ascii_alphanumeric())
            && inner
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '.')
    })
}

/// Takes the numbers of the equation off: on each line, the full size
/// characters at the right end that spell a number, half an em from
/// what is to their left on that line and on the lines next to it. A
/// number may stand between two lines of the equation.
fn without_number(items: Vec<Item>) -> Vec<Item> {
    let size = size_of(&items);
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for (at, item) in items.iter().enumerate() {
        match lines
            .iter_mut()
            .find(|line| (items[line[0]].y - item.y).abs() < 0.2 * size)
        {
            Some(line) => line.push(at),
            None => lines.push(vec![at]),
        }
    }
    let mut tails: Vec<Vec<usize>> = Vec::new();
    for line in &mut lines {
        line.sort_by(|&a, &b| items[a].x0.total_cmp(&items[b].x0));
        // Where the last wide gap of the line is.
        let mut edge = f32::NEG_INFINITY;
        let mut cut = 0;
        for (at, &item) in line.iter().enumerate() {
            if at > 0 && items[item].x0 - edge > 0.45 * size {
                cut = at;
            }
            edge = edge.max(items[item].x1);
        }
        let tail = &line[cut..];
        let text: String = tail.iter().map(|&item| items[item].ch).collect();
        if is_number(&text) && tail.iter().all(|&item| items[item].size >= 0.92 * size) {
            tails.push(tail.to_vec());
        }
    }
    let numbered = |at: usize| tails.iter().any(|tail| tail.contains(&at));
    let mut numbers: Vec<usize> = Vec::new();
    for tail in &tails {
        let first = &items[tail[0]];
        let alone = items.iter().enumerate().all(|(at, item)| {
            numbered(at)
                || (item.y - first.y).abs() > 1.5 * size
                || first.x0 - item.x1 > 0.45 * size
        });
        if alone {
            numbers.extend(tail.iter().map(|&item| items[item].id));
        }
    }
    if numbers.len() == items.len() {
        return items;
    }
    items
        .into_iter()
        .filter(|item| !numbers.contains(&item.id))
        .collect()
}

/// A tall bracket made of pieces is one bracket, and a repeated middle
/// piece is nothing.
fn merge_pieces(items: Vec<Item>) -> Vec<Item> {
    let is_bar = |ch: char| matches!(ch, '|' | '‖');
    let mut out: Vec<Item> = Vec::new();
    let mut tall: Vec<usize> = Vec::new();
    for item in items {
        if item.font != Font::Extension || !(PIECES.contains(item.ch) || is_bar(item.ch)) {
            out.push(item);
            continue;
        }
        let before = tall.iter().copied().find(|&at| {
            let piece = &out[at];
            (piece.x0 - item.x0).abs() < 0.3 * item.size
                && item.top - piece.bottom < 0.5 * item.size
                && piece.top - item.bottom < 0.5 * item.size
                && is_bar(item.ch) == is_bar(piece.ch)
        });
        match before {
            Some(at) => {
                let piece = &mut out[at];
                piece.top = piece.top.min(item.top);
                piece.bottom = piece.bottom.max(item.bottom);
                piece.picked |= item.picked;
                if piece.ch == '⎪' && "⎧⎨⎩⎫⎬⎭".contains(item.ch) {
                    piece.ch = item.ch;
                }
            }
            None => {
                tall.push(out.len());
                out.push(item);
            }
        }
    }
    out
}

/// The whole formula: the picked items, with those of the others that the
/// formula's structure ties to them, and the lines that are drawn in it.
/// A drag along a line selects that line, and the page has the numerator
/// and the denominator of its fractions, the limits of its sums, and often
/// a root sign as lines of their own.
fn complete(items: Vec<Item>, mut rules: Vec<Rule>) -> (Vec<Item>, Vec<Rule>) {
    let (mut picked, mut others): (Vec<Item>, Vec<Item>) =
        items.into_iter().partition(|item| item.picked);
    let mut drawn = Vec::new();
    let mut grew = true;
    while std::mem::take(&mut grew) {
        let left = picked
            .iter()
            .map(|item| item.x0)
            .fold(f32::INFINITY, f32::min);
        let right = picked
            .iter()
            .map(|item| item.x1)
            .fold(f32::NEG_INFINITY, f32::max);
        let mut at = 0;
        while at < rules.len() {
            let rule = rules[at];
            let y = rule.y();
            let over =
                |item: &Item| rule.x0 - 1. <= item.middle_x() && item.middle_x() <= rule.x1 + 1.;
            // The bar of a fraction is on the line of what stands next to
            // it. A roof or a line over something is right above it and
            // no wider than the selection, as the line of a table is not.
            let is_beside = |item: &Item| {
                !over(item)
                    && item.top <= y
                    && y <= item.bottom
                    && (item.x0 - rule.x1).max(rule.x0 - item.x1) < item.size
            };
            let beside = picked.iter().any(is_beside);
            let above = picked.iter().any(|item| {
                over(item) && item.middle_y() < y && y - item.bottom < 0.75 * item.size
            });
            let below = picked
                .iter()
                .any(|item| over(item) && item.middle_y() >= y && item.top - y < 0.75 * item.size);
            let within = rule.x0 >= left - 2. && rule.x1 <= right + 2.;
            // A line with something else on its other side is that
            // thing's: the roof of a root on the next line of text, or the
            // bar of a fraction whose other half is not picked.
            let taken = others.iter().any(|item| {
                over(item)
                    && if above {
                        item.middle_y() >= y && item.top - y < 0.75 * item.size
                    } else {
                        item.middle_y() < y && y - item.bottom < 0.75 * item.size
                    }
            });
            let line = (above != below) && within && !taken;
            // The roof of a root has the root sign at its left end. It
            // belongs to what is under it, and nothing over it does.
            let is_sign = |item: &Item| {
                item.kind == Kind::Radical
                    && (item.x1 - rule.x0).abs() < 0.35 * item.size + 1.5
                    && item.top - 0.4 * item.size <= y
                    && y <= item.bottom
            };
            let roof = picked.iter().chain(&others).any(is_sign);
            let wanted = if roof {
                below || picked.iter().any(is_sign)
            } else {
                beside || (above && below) || line
            };
            if !wanted {
                at += 1;
                continue;
            }
            rules.remove(at);
            drawn.push(rule);
            grew = true;
            let mut pulled: Vec<usize> = Vec::new();
            // The size of the picked characters at the line. A small
            // fraction in a line of text has the letters of the lines
            // above and below right over and under it, and they are
            // larger.
            let size = picked
                .iter()
                .filter(|item| over(item) || is_beside(item) || is_sign(item))
                .map(|item| item.size)
                .fold(0., f32::max);
            let fits = |item: &Item| over(item) && item.size <= 1.15 * size;
            if roof {
                let under: Vec<Item> = others
                    .iter()
                    .filter(|item| fits(item) && item.middle_y() >= y)
                    .cloned()
                    .collect();
                pulled.extend(
                    beside_rule(under, y, size, false)
                        .into_iter()
                        .map(|item| item.id),
                );
            } else if beside || (above && below) {
                let (over_it, under_it): (Vec<Item>, Vec<Item>) = others
                    .iter()
                    .filter(|item| fits(item))
                    .cloned()
                    .partition(|item| item.middle_y() < y);
                let parts = beside_rule(over_it, y, size, true)
                    .into_iter()
                    .chain(beside_rule(under_it, y, size, false));
                pulled.extend(parts.map(|item| item.id));
            }
            pulled.extend(
                others
                    .iter()
                    .filter(|item| is_sign(item))
                    .map(|item| item.id),
            );
            let (more, rest) = others
                .into_iter()
                .partition(|item| pulled.contains(&item.id));
            picked.extend::<Vec<Item>>(more);
            others = rest;
        }
        // An accent on a picked letter: it may have no width, and then no
        // drag reaches it.
        let accents: Vec<usize> = others
            .iter()
            .filter(|mark| {
                mark.kind == Kind::Accent
                    && picked.iter().any(|item| {
                        let shared = overlap(mark.x0, mark.x1, item.x0, item.x1);
                        item.kind != Kind::Accent
                            && shared > 0.3 * (mark.x1 - mark.x0).min(item.x1 - item.x0)
                            && (item.y - mark.y).abs() < 0.5 * mark.size
                            && item.size >= 0.9 * mark.size
                    })
            })
            .map(|mark| mark.id)
            .collect();
        if !accents.is_empty() {
            let (more, rest) = others
                .into_iter()
                .partition(|item| accents.contains(&item.id));
            picked.extend::<Vec<Item>>(more);
            others = rest;
            grew = true;
        }
        // The index and the exponent of a picked letter stand over each
        // other, and a drag that ends on one of them leaves the other,
        // which the reading order has before or after it.
        let mut scripts: Vec<usize> = Vec::new();
        let mut more = true;
        while std::mem::take(&mut more) {
            for item in &others {
                let hangs_on = |host: &Item| {
                    let gap = item.x0 - host.x1;
                    item.size < 0.92 * host.size
                        && -0.15 * host.size < gap
                        && gap < 0.25 * host.size
                        // It reaches into the height of its letter,
                        // as the index of the line above does not.
                        && item.top < host.bottom - 0.2 * item.height()
                        && item.bottom > host.top + 0.2 * item.height()
                };
                let follows = |other: &Item| {
                    let gap = item.x0 - other.x1;
                    scripts.contains(&other.id)
                        && item.size < 1.1 * other.size
                        && (other.y - item.y).abs() < 0.3 * other.size
                        && -0.15 * other.size < gap
                        && gap < 0.3 * other.size
                };
                if !scripts.contains(&item.id)
                    && !matches!(item.kind, Kind::Accent | Kind::Radical)
                    && (picked.iter().any(hangs_on) || others.iter().any(follows))
                {
                    scripts.push(item.id);
                    more = true;
                }
            }
        }
        if !scripts.is_empty() {
            let (more, rest) = others
                .into_iter()
                .partition(|item| scripts.contains(&item.id));
            picked.extend::<Vec<Item>>(more);
            others = rest;
            grew = true;
        }
        // What is set under and over a sum or "max", with the rest of its
        // run: the limits may be wider than the sum.
        let mut limits: Vec<usize> = Vec::new();
        // The index of a letter on the next line of text hangs on that
        // letter, which is right before it.
        let hangs = |item: &Item| {
            others.iter().any(|other| {
                let gap = item.x0 - other.x1;
                other.size > 1.08 * item.size
                    && -0.1 * other.size < gap
                    && gap < 0.3 * other.size
                    && other.top < item.bottom
                    && item.top < other.bottom
            })
        };
        for host in picked.iter().filter(|item| item.takes_limits()) {
            for item in &others {
                let centred = host.x0 - 0.2 * host.size <= item.middle_x()
                    && item.middle_x() <= host.x1 + 0.2 * host.size;
                let near = |gap: f32| -0.5 * host.size < gap && gap < 0.9 * host.size;
                if item.size < 0.92 * host.size
                    && centred
                    && !hangs(item)
                    && (near(item.top - host.bottom) || near(host.top - item.bottom))
                {
                    limits.push(item.id);
                }
            }
        }
        let mut more = true;
        while std::mem::take(&mut more) {
            for item in &others {
                let joins = |other: &Item| {
                    limits.contains(&other.id)
                        && (other.y - item.y).abs() < 0.3 * item.size
                        && (item.x0 - other.x1).max(other.x0 - item.x1) < 0.6 * item.size
                };
                if !limits.contains(&item.id)
                    && item.size < 0.92 * size_of(&picked)
                    && others.iter().any(joins)
                {
                    limits.push(item.id);
                    more = true;
                }
            }
        }
        if !limits.is_empty() {
            let (more, rest) = others
                .into_iter()
                .partition(|item| limits.contains(&item.id));
            picked.extend::<Vec<Item>>(more);
            others = rest;
            grew = true;
        }
    }
    (picked, drawn)
}

/// The size of the largest of `items`.
fn size_of(items: &[Item]) -> f32 {
    items.iter().map(|item| item.size).fold(0., f32::max)
}

/// The bands of the formula that do not overlap, top to bottom, each with
/// the lines drawn in it: the rows of an aligned equation. A fraction is
/// one band because of its bar, and a sum because of what is set under it.
fn rows(items: Vec<Item>, rules: &[Rule]) -> Vec<(Vec<Item>, Vec<Rule>)> {
    enum Thing {
        Item(Item),
        Rule(Rule),
        /// Only keeps a sum and its limits together.
        Tie,
    }
    let size = items.iter().map(|item| item.size).fold(0., f32::max);
    let mut ties = Vec::new();
    for host in items.iter().filter(|item| item.takes_limits()) {
        for item in &items {
            let beside = host.x0 - 0.2 * host.size <= item.middle_x()
                && item.middle_x() <= host.x1 + 0.2 * host.size;
            if item.id == host.id || item.size >= 0.92 * host.size || !beside {
                continue;
            }
            let near = |gap: f32| -0.5 * host.size < gap && gap < 0.9 * host.size;
            if near(item.top - host.bottom) || near(host.top - item.bottom) {
                ties.push((
                    host.top.min(item.top),
                    host.bottom.max(item.bottom),
                    Thing::Tie,
                ));
            }
        }
    }
    let mut spans: Vec<(f32, f32, Thing)> = items
        .into_iter()
        .map(|item| (item.top, item.bottom, Thing::Item(item)))
        .collect();
    spans.extend(rules.iter().map(|rule| {
        (
            rule.y0 - 0.55 * size,
            rule.y1 + 0.35 * size,
            Thing::Rule(*rule),
        )
    }));
    spans.extend(ties);
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut bands: Vec<(f32, Vec<Thing>)> = Vec::new();
    for (top, bottom, thing) in spans {
        match bands.last_mut() {
            Some((end, things)) if top < *end - 0.02 => {
                *end = end.max(bottom);
                things.push(thing);
            }
            _ => bands.push((bottom, vec![thing])),
        }
    }
    let mut out: Vec<(Vec<Item>, Vec<Rule>)> = Vec::new();
    for (_, things) in bands {
        let (mut items, mut rules) = (Vec::new(), Vec::new());
        for thing in things {
            match thing {
                Thing::Item(item) => items.push(item),
                Thing::Rule(rule) => rules.push(rule),
                Thing::Tie => {}
            }
        }
        if !items.is_empty() {
            out.push((items, rules));
        } else if let Some((_, before)) = out.last_mut() {
            before.extend(rules);
        }
    }
    out
}

/// The size and the baseline of the line that `items` stand on: those of
/// the leftmost of the largest characters.
fn main_line(items: &[Item]) -> (f32, f32) {
    let mut on: Vec<&Item> = items
        .iter()
        .filter(|item| {
            item.font != Font::Extension && !matches!(item.kind, Kind::Accent | Kind::Radical)
        })
        .collect();
    if on.is_empty() {
        on = items.iter().collect();
    }
    let size = on.iter().map(|item| item.size).fold(0., f32::max);
    let first = on
        .iter()
        .filter(|item| item.size >= 0.92 * size)
        .min_by(|a, b| a.x0.total_cmp(&b.x0));
    (size, first.map_or(0., |item| item.y))
}

/// The items next to a fraction's bar at `y` on one side, as far as they
/// follow each other without a gap.
fn beside_rule(mut items: Vec<Item>, y: f32, size: f32, above: bool) -> Vec<Item> {
    if above {
        items.sort_by(|a, b| b.bottom.total_cmp(&a.bottom));
    } else {
        items.sort_by(|a, b| a.top.total_cmp(&b.top));
    }
    let mut out: Vec<Item> = Vec::new();
    let mut edge = y;
    for item in items {
        let gap = if above {
            edge - item.bottom
        } else {
            item.top - edge
        };
        if gap > if out.is_empty() { 0.75 } else { 0.3 } * size {
            break;
        }
        edge = if above {
            edge.min(item.top)
        } else {
            edge.max(item.bottom)
        };
        out.push(item);
    }
    out
}

fn overlap(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    a1.min(b1) - a0.max(b0)
}

fn has(items: &[Item], item: &Item) -> bool {
    items.iter().any(|other| other.id == item.id)
}

/// Where an item stands to the line of `size` on `base`: 0 on it, -1
/// raised, 1 lowered, and -2 or 2 for a full size item far from it, which
/// is a row of its own.
fn level(item: &Item, size: f32, base: f32) -> i32 {
    let side = |at: f32, want: f32| if at < want { -1 } else { 1 };
    // A fraction's bar and a tall bracket's middle are on the axis, a
    // quarter of an em above the baseline.
    let axis = base - 0.25 * size;
    if item.kind == Kind::Fraction {
        let bar = item.y - 0.25 * item.size;
        if (bar - axis).abs() < 0.22 * size {
            0
        } else {
            side(bar, axis)
        }
    } else if item.font == Font::Extension && item.kind != Kind::Group {
        let middle = item.middle_y();
        if (middle - axis).abs() < 0.45 * size + 0.25 * item.height() {
            0
        } else {
            side(middle, axis)
        }
    } else if item.size >= 0.92 * size {
        let off = (item.y - base).abs();
        if off < 0.18 * size {
            0
        } else {
            side(item.y, base) * if off < 0.6 * size { 1 } else { 2 }
        }
    } else if item.y < base - 0.12 * size {
        -1
    } else if item.y > base + 0.07 * size {
        1
    } else {
        0
    }
}

/// The left and right edge of the run of raised or lowered items that
/// `item` is part of.
fn run_of(item: &Item, items: &[Item], levels: &[i32], level: i32) -> (f32, f32) {
    let mut run: Vec<&Item> = items
        .iter()
        .zip(levels)
        .filter(|(other, at)| **at == level && (other.y - item.y).abs() < 0.3 * item.size)
        .map(|(other, _)| other)
        .collect();
    run.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let Some(at) = run.iter().position(|other| other.id == item.id) else {
        return (item.x0, item.x1);
    };
    let (mut low, mut high) = (at, at);
    while low > 0 && run[low].x0 - run[low - 1].x1 < 0.6 * item.size {
        low -= 1;
    }
    while high + 1 < run.len() && run[high + 1].x0 - run[high].x1 < 0.6 * item.size {
        high += 1;
    }
    (run[low].x0, run[high].x1)
}

/// Reads the items of a formula. It only counts them, so that each item
/// and each part made of items can be told from the others.
struct Reader {
    ids: usize,
}

impl Reader {
    fn id(&mut self) -> usize {
        self.ids += 1;
        self.ids
    }

    /// An item for each printed character.
    fn items(&mut self, chars: &[(TextChar, Glyph)], picked: bool) -> Vec<Item> {
        let mut out = Vec::new();
        for (char, glyph) in chars {
            let ink = glyph.ink.filter(|ink| ink.top > ink.bottom);
            // An accent may have no width, and so no box.
            let Some((x0, mut x1)) = char
                .rect
                .map(|rect| (rect.left, rect.right))
                .or(ink.map(|ink| (ink.left, ink.right)))
            else {
                continue;
            };
            if glyph.sideways || glyph.size <= 0. {
                continue;
            }
            let (size, y) = (glyph.size, -glyph.baseline);
            let (mut ch, mut font) = tex::styled(char.ch).unwrap_or((char.ch, glyph.font));
            if PIECES.contains(ch) {
                font = Font::Extension;
            }
            // Any other form of a letter or digit, such as a raised "2"
            // that is a character of its own, is the plain one.
            if !ch.is_ascii() && ch.is_alphanumeric() && symbol(ch).is_none() && greek(ch).is_none()
            {
                let mut plain = std::iter::once(ch).nfkc();
                if let (Some(one), None) = (plain.next(), plain.next()) {
                    ch = one;
                }
            }
            let radical =
                matches!(ch, '√' | '⎷') && matches!(font, Font::Extension | Font::Symbols);
            // A glyph of the extension font hangs from its baseline, and
            // only its ink says how far. Letters take the room of a line.
            let (top, bottom) = match ink {
                Some(ink) if radical => (-ink.top, -ink.bottom),
                Some(ink) if font == Font::Extension => {
                    (-ink.top, (-ink.bottom).max(y + 0.3 * size))
                }
                None if radical => (y - 0.05 * size, y + size),
                None if font == Font::Extension => (y - 0.05 * size, y + 0.3 * size),
                _ => (y - 0.72 * size, y + 0.22 * size),
            };
            if font == Font::Extension && x1 - x0 < 0.2 * size {
                x1 = x0 + 0.6 * size;
            }
            let kind = if radical {
                Kind::Radical
            } else if accent(ch).is_some()
                && !matches!(
                    font,
                    Font::Sans | Font::Typewriter | Font::Blackboard | Font::Script | Font::Fraktur
                )
            {
                Kind::Accent
            } else {
                Kind::Atom
            };
            out.push(Item {
                id: self.id(),
                tex: None,
                x0,
                x1,
                y,
                size,
                top,
                bottom,
                kind,
                ch,
                word: String::new(),
                font,
                picked,
            });
        }
        out
    }

    /// A part that is read: `tex`, in the room of `parts`, on a line of
    /// `size` at `y`.
    fn group<'a>(
        &mut self,
        tex: String,
        parts: impl IntoIterator<Item = &'a Item>,
        y: f32,
        size: f32,
    ) -> Item {
        let mut group = Item {
            id: self.id(),
            tex: Some(tex),
            x0: f32::INFINITY,
            x1: f32::NEG_INFINITY,
            y,
            size,
            top: f32::INFINITY,
            bottom: f32::NEG_INFINITY,
            kind: Kind::Group,
            ch: '\0',
            word: String::new(),
            font: Font::Roman,
            picked: false,
        };
        for part in parts {
            group.picked |= part.picked;
            group.x0 = group.x0.min(part.x0);
            group.x1 = group.x1.max(part.x1);
            group.top = group.top.min(part.top);
            group.bottom = group.bottom.max(part.bottom);
        }
        group
    }

    /// Joins upright letters that touch into the words LaTeX has commands
    /// for, so that "max" and "lim" can take what is set under them.
    fn words(&mut self, mut items: Vec<Item>) -> Vec<Item> {
        items.sort_by(|a, b| {
            a.y.round()
                .total_cmp(&b.y.round())
                .then(a.x0.total_cmp(&b.x0))
        });
        let letter = |item: &Item| {
            item.kind == Kind::Atom && item.font == Font::Roman && item.ch.is_ascii_alphabetic()
        };
        let mut out = Vec::new();
        let mut at = 0;
        while at < items.len() {
            let first = &items[at];
            let mut end = at;
            while letter(first)
                && items.get(end + 1).is_some_and(|next| {
                    let gap = next.x0 - items[end].x1;
                    letter(next)
                        && (next.y - first.y).abs() < 0.5
                        && (next.size - first.size).abs() < 0.3
                        && -0.5 < gap
                        && gap < 0.12 * first.size
                })
            {
                end += 1;
            }
            let word: String = items[at..=end].iter().map(|item| item.ch).collect();
            let (operator, limits) = (
                OPERATORS.contains(&word.as_str()),
                LIMIT_WORDS.contains(&word.as_str()),
            );
            if end > at && (operator || limits) {
                let tex = if operator {
                    format!("\\{word}")
                } else {
                    format!("\\operatorname*{{{word}}}")
                };
                let mut new = self.group(tex, &items[at..=end], first.y, first.size);
                new.kind = Kind::Word;
                new.word = word;
                out.push(new);
            } else {
                out.extend(items[at..=end].iter().cloned());
            }
            at = end + 1;
        }
        out
    }

    /// The LaTeX of `items`, which are one line with whatever is stacked on
    /// it, and the size and baseline of that line. `rules` are the lines
    /// drawn among them, and `depth` counts how deep in the formula this
    /// part is.
    fn line(
        &mut self,
        mut items: Vec<Item>,
        mut rules: Vec<Rule>,
        depth: usize,
    ) -> (String, f32, f32) {
        if items.is_empty() {
            return (String::new(), 10., 0.);
        }
        if depth > 12 {
            items.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            let (size, base) = main_line(&items);
            let tex: Vec<String> = items.iter().map(tex_of).collect();
            return (tex.join(" "), size, base);
        }
        // The drawn lines, widest first: the bar of a fraction, the roof of
        // a root, or a line over or under something.
        rules.sort_by(|a, b| (a.x0 - a.x1).total_cmp(&(b.x0 - b.x1)));
        while !rules.is_empty() {
            let rule = rules.remove(0);
            let y = rule.y();
            let inside: Vec<Item> = items
                .iter()
                .filter(|item| rule.x0 - 1. <= item.middle_x() && item.middle_x() <= rule.x1 + 1.)
                .cloned()
                .collect();
            let radical = items
                .iter()
                .find(|item| {
                    item.kind == Kind::Radical
                        && (item.x1 - rule.x0).abs() < 0.35 * item.size + 1.5
                        && item.top - 0.4 * item.size <= y
                        && y <= item.bottom
                })
                .cloned();
            if let Some(radical) = radical {
                let under: Vec<Item> = inside
                    .into_iter()
                    .filter(|item| {
                        item.id != radical.id
                            && item.y > y
                            && item.top < radical.bottom.max(y + 1.2 * radical.size) + 1.
                    })
                    .collect();
                let (inner, rest) = rules
                    .into_iter()
                    .partition(|other| rule.spans(other) && other.y0 > y);
                rules = rest;
                let (tex, size, base) = if under.is_empty() {
                    (String::new(), radical.size, radical.y)
                } else {
                    self.line(under.clone(), inner, depth + 1)
                };
                let new = self.group(
                    format!("\\sqrt{{{tex}}}"),
                    under.iter().chain([&radical]),
                    base,
                    size,
                );
                items.retain(|item| item.id != radical.id && !has(&under, item));
                items.push(new);
                continue;
            }
            let size = inside.iter().map(|item| item.size).fold(0., f32::max);
            let (above, below): (Vec<Item>, Vec<Item>) =
                inside.into_iter().partition(|item| item.middle_y() < y);
            let above = beside_rule(above, y, size, true);
            let below = beside_rule(below, y, size, false);
            let (mut over, mut under) = (Vec::new(), Vec::new());
            for other in rules.iter().filter(|other| rule.spans(other)) {
                if other.y0 < y {
                    over.push(*other);
                } else if other.y0 > y {
                    under.push(*other);
                }
            }
            let new = if !above.is_empty() && !below.is_empty() {
                rules.retain(|other| !over.contains(other) && !under.contains(other));
                let tex = format!(
                    "\\frac{{{}}}{{{}}}",
                    self.line(above.clone(), over, depth + 1).0,
                    self.line(below.clone(), under, depth + 1).0
                );
                // A fraction stands on the line whose axis its bar is on.
                let mut new = self.group(tex, above.iter().chain(&below), y + 0.25 * size, size);
                new.kind = Kind::Fraction;
                new
            } else if !below.is_empty() {
                rules.retain(|other| !under.contains(other));
                let (tex, size, base) = self.line(below.clone(), under, depth + 1);
                self.group(format!("\\overline{{{tex}}}"), &below, base, size)
            } else if !above.is_empty() {
                rules.retain(|other| !over.contains(other));
                let (tex, size, base) = self.line(above.clone(), over, depth + 1);
                self.group(format!("\\underline{{{tex}}}"), &above, base, size)
            } else {
                continue;
            };
            items.retain(|item| !has(&above, item) && !has(&below, item));
            items.push(new);
        }
        // An accent sits on what it overlaps.
        let accents: Vec<Item> = items
            .iter()
            .filter(|item| item.kind == Kind::Accent)
            .cloned()
            .collect();
        for mark in accents {
            let hosts: Vec<Item> = items
                .iter()
                .filter(|item| {
                    let shared = overlap(mark.x0, mark.x1, item.x0, item.x1);
                    item.kind != Kind::Accent
                        && shared > 0.3 * (mark.x1 - mark.x0).min(item.x1 - item.x0)
                        && item.top < mark.bottom + 0.6 * mark.size
                        && item.y >= mark.y - 0.1 * mark.size
                        && item.size >= 0.9 * mark.size
                })
                .cloned()
                .collect();
            let Some(mut name) = accent(mark.ch).filter(|_| !hosts.is_empty()) else {
                // On nothing, it is a character like any other.
                if let Some(item) = items.iter_mut().find(|item| item.id == mark.id) {
                    item.kind = Kind::Atom;
                }
                continue;
            };
            if mark.font == Font::Extension || hosts.len() > 1 {
                name = match name {
                    "hat" => "widehat",
                    "tilde" => "widetilde",
                    "bar" => "overline",
                    name => name,
                };
            }
            let (tex, size, base) = self.line(hosts.clone(), Vec::new(), depth + 1);
            let new = self.group(format!("\\{name}{{{tex}}}"), &hosts, base, size);
            items.retain(|item| item.id != mark.id && !has(&hosts, item));
            items.push(new);
        }
        // A slash printed over a relation negates it.
        let slashes: Vec<Item> = items.iter().filter(|item| item.is('/')).cloned().collect();
        for slash in slashes {
            let host = items
                .iter()
                .find(|item| {
                    item.id != slash.id
                        && item.kind == Kind::Atom
                        && item.tex.is_none()
                        && overlap(slash.x0, slash.x1, item.x0, item.x1)
                            > 0.6 * (slash.x1 - slash.x0)
                        && (item.y - slash.y).abs() < 0.2 * item.size
                })
                .cloned();
            let Some(host) = host.filter(|_| has(&items, &slash)) else {
                continue;
            };
            let tex = match host.ch {
                '∈' => "\\notin".to_string(),
                '=' => "\\neq".to_string(),
                '≡' => "\\not\\equiv".to_string(),
                '⊂' => "\\not\\subset".to_string(),
                '⊆' => "\\nsubseteq".to_string(),
                _ => format!("\\not {}", tex_of(&host)),
            };
            let new = self.group(tex, [&host], host.y, host.size);
            items.retain(|item| item.id != slash.id && item.id != host.id);
            items.push(new);
        }

        items.sort_by(|a, b| a.x0.total_cmp(&b.x0).then(a.y.total_cmp(&b.y)));
        let (size, base) = main_line(&items);
        let mut levels: Vec<i32> = Vec::with_capacity(items.len());
        for (at, item) in items.iter().enumerate() {
            // The level of the nearest raised or lowered item before this
            // one that `fits`.
            let like = |fits: &dyn Fn(&Item) -> bool| {
                items[..at]
                    .iter()
                    .zip(&levels)
                    .filter(|(other, level)| **level != 0 && fits(other))
                    .map(|(other, level)| ((other.y - item.y).abs(), *level))
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                    .map(|(_, level)| level)
            };
            let mut at_level = level(item, size, base);
            if item.size < 0.62 * size
                && item.font != Font::Extension
                && item.kind != Kind::Fraction
            {
                // The script of a script goes where the script beside it
                // went.
                let script = like(&|other| {
                    0.62 * size <= other.size
                        && other.size < 0.92 * size
                        && item.x0 - other.x1 < size
                });
                at_level = script.unwrap_or(at_level);
            }
            if at_level == 0
                && item.size < 0.92 * size
                && item.font != Font::Extension
                && matches!(item.kind, Kind::Atom | Kind::Word)
            {
                // A small character is never on the line.
                let script = like(&|other| {
                    let gap = item.x0 - other.x1;
                    other.size < 0.92 * size && -0.5 * size < gap && gap < 0.5 * size
                });
                at_level = script.unwrap_or(if item.y < base { -1 } else { 1 });
            }
            levels.push(at_level);
        }
        // Full size items far above and below the line are rows of their
        // own: a matrix, or cases.
        let far = items
            .iter()
            .zip(&levels)
            .any(|(item, level)| level.abs() == 2 && item.font != Font::Extension);
        if far && depth < 6 {
            let top = items
                .iter()
                .map(|item| item.top)
                .fold(f32::INFINITY, f32::min);
            let bottom = items
                .iter()
                .map(|item| item.bottom)
                .fold(f32::NEG_INFINITY, f32::max);
            let tex = self.stacked(items, size, depth);
            return (tex, size, (top + bottom) / 2. + 0.25 * size);
        }
        for level in &mut levels {
            *level = (*level).clamp(-1, 1);
        }
        // Walk the line. What is raised or lowered hangs on the item
        // before it, or on the sum or "max" it is set over or under.
        let hosts: Vec<&Item> = items
            .iter()
            .zip(&levels)
            .filter(|(item, level)| **level == 0 && item.takes_limits())
            .map(|(item, _)| item)
            .collect();
        let mut out: Vec<Entry> = Vec::new();
        // Limits that come before their sum, which is further right.
        let mut early: Vec<(&Item, &Item)> = Vec::new();
        for (item, &at_level) in items.iter().zip(&levels) {
            if at_level == 0 {
                out.push(Entry::of(item.clone()));
                continue;
            }
            let (low, high) = run_of(item, &items, &levels, at_level);
            let host = hosts.iter().find(|host| {
                let over = host.x0 - 0.1 * size <= item.middle_x()
                    && item.middle_x() <= host.x1 + 0.1 * size;
                let centred = high > host.x0
                    && low < host.x1
                    && ((low + high) / 2. - host.middle_x()).abs()
                        < 0.3 * (host.x1 - host.x0) + 0.25 * size;
                over || centred
            });
            if let Some(host) = host {
                match out.iter_mut().find(|entry| entry.holds(host.id)) {
                    Some(entry) => entry.scripts(at_level).push(item.clone()),
                    None => early.push((host, item)),
                }
            } else if let Some(entry) = out.last_mut() {
                entry.scripts(at_level).push(item.clone());
            } else {
                let mut entry = Entry::default();
                entry.scripts(at_level).push(item.clone());
                out.push(entry);
            }
        }
        for (host, item) in early {
            if let Some(entry) = out.iter_mut().find(|entry| entry.holds(host.id)) {
                entry
                    .scripts(if item.y < host.y { -1 } else { 1 })
                    .push(item.clone());
            }
        }
        (self.write(out, size, depth), size, base)
    }
}

impl Reader {
    /// The LaTeX of `items` when some of them are rows over each other: a
    /// matrix or cases between tall brackets, or the lines of a display.
    /// What stands before and after the brackets is written around them.
    fn stacked(&mut self, mut items: Vec<Item>, size: f32, depth: usize) -> String {
        items.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let closing = |item: &Item| match tex_of(item).as_str() {
            "(" => Some(")"),
            "[" => Some("]"),
            "\\{" => Some("\\}"),
            "\\langle" => Some("\\rangle"),
            "\\lfloor" => Some("\\rfloor"),
            "\\lceil" => Some("\\rceil"),
            _ => None,
        };
        let tall: Vec<&Item> = items
            .iter()
            .filter(|item| {
                item.font == Font::Extension
                    && item.kind == Kind::Atom
                    && item.height() > 1.7 * size
            })
            .collect();
        let left = tall.iter().find(|item| closing(item).is_some()).copied();
        let right = left.and_then(|left| {
            tall.iter()
                .find(|item| {
                    item.x0 > left.x0
                        && Some(tex_of(item).as_str()) == closing(left)
                        && (item.height() - left.height()).abs() < 0.5 * size
                })
                .copied()
        });
        let (left, right) = (left.cloned(), right.cloned());
        let is =
            |side: &Option<Item>, item: &Item| side.as_ref().is_some_and(|side| side.id == item.id);
        let (mut before, mut inner, mut after) = (Vec::new(), Vec::new(), Vec::new());
        match &left {
            Some(open) => {
                let from = open.x1;
                let to = right.as_ref().map_or(f32::INFINITY, |close| close.x0);
                for item in &items {
                    let x = item.middle_x();
                    if is(&left, item) || is(&right, item) {
                    } else if x < from - 0.01 {
                        before.push(item.clone());
                    } else if x <= to {
                        inner.push(item.clone());
                    } else {
                        after.push(item.clone());
                    }
                }
            }
            None => inner = items.clone(),
        }
        // The rows, top to bottom: each item goes to the row its middle is
        // in, or that it shares half its height with.
        let mut rows: Vec<(f32, f32, Vec<Item>)> = Vec::new();
        inner.sort_by(|a, b| a.middle_y().total_cmp(&b.middle_y()));
        for item in inner {
            let middle = item.middle_y();
            let row = rows.iter_mut().find(|(top, bottom, _)| {
                (*top - 0.02 < middle && middle < *bottom + 0.02)
                    || overlap(*top, *bottom, item.top, item.bottom)
                        > 0.5 * (*bottom - *top).min(item.height())
            });
            match row {
                Some((top, bottom, row)) => {
                    *top = top.min(item.top);
                    *bottom = bottom.max(item.bottom);
                    row.push(item);
                }
                None => rows.push((item.top, item.bottom, vec![item])),
            }
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        if rows.len() < 2 {
            let entries = items.into_iter().map(Entry::of).collect();
            return self.write(entries, size, depth);
        }
        // A gap of more than an em in a row is between two cells.
        let mut lines = Vec::new();
        for (_, _, mut row) in rows {
            row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            let mut cells: Vec<Vec<Item>> = Vec::new();
            let mut edge = f32::NEG_INFINITY;
            for item in row {
                match cells.last_mut() {
                    Some(cell) if item.x0 - edge <= size => cell.push(item.clone()),
                    _ => {
                        cells.push(vec![item.clone()]);
                        edge = f32::NEG_INFINITY;
                    }
                }
                edge = edge.max(item.x1);
            }
            let cells: Vec<String> = cells
                .into_iter()
                .map(|cell| self.line(cell, Vec::new(), depth + 1).0)
                .collect();
            lines.push(cells.join(" & "));
        }
        let body = lines.join(" \\\\ ");
        let open = left.as_ref().map(tex_of);
        let tex = match (open.as_deref(), &right) {
            (Some("\\{"), None) => format!("\\begin{{cases}} {body} \\end{{cases}}"),
            (Some("("), Some(_)) if lines.len() == 2 && !body.contains('&') => {
                format!("\\binom{{{}}}{{{}}}", lines[0], lines[1])
            }
            (Some("("), Some(_)) => format!("\\begin{{pmatrix}} {body} \\end{{pmatrix}}"),
            (Some("["), Some(_)) => format!("\\begin{{bmatrix}} {body} \\end{{bmatrix}}"),
            // The lines of a display, one under the other.
            (None, _) if depth == 0 => {
                let lines: Vec<String> = lines
                    .iter()
                    .map(|line| line.replace(" & ", " \\quad "))
                    .collect();
                return lines.join(" \\\\ ");
            }
            (None, _) => format!("\\begin{{matrix}} {body} \\end{{matrix}}"),
            (Some(open), _) => {
                let close = right.as_ref().map_or(".".to_string(), tex_of);
                format!("\\left{open} \\begin{{matrix}} {body} \\end{{matrix}} \\right{close}")
            }
        };
        let mut parts = Vec::new();
        if !before.is_empty() {
            parts.push(self.line(before, Vec::new(), depth + 1).0);
        }
        parts.push(tex);
        if !after.is_empty() {
            parts.push(self.line(after, Vec::new(), depth + 1).0);
        }
        parts.join(" ")
    }

    /// Writes a line: each entry with what is lowered and raised on it.
    fn write(&mut self, entries: Vec<Entry>, size: f32, depth: usize) -> String {
        let upright = |item: &Item| {
            item.tex.is_none()
                && item.ch.is_ascii_alphabetic()
                && matches!(
                    item.font,
                    Font::Roman | Font::Bold | Font::Italic | Font::Sans | Font::Typewriter
                )
        };
        let mut out: Vec<String> = Vec::new();
        // The right end of what is written.
        let mut edge: Option<f32> = None;
        let mut at = 0;
        while at < entries.len() {
            let first = entries[at].item.as_ref();
            let mut tex = match first {
                None => "{}".to_string(),
                Some(item) => tex_of(item),
            };
            if let Some(item) = first.filter(|item| upright(item)) {
                // Upright letters that touch are a word: the name of an
                // operator, or text. Only the last carries scripts.
                let start = at;
                while entries[at].raised.is_empty()
                    && entries[at].lowered.is_empty()
                    && entries.get(at + 1).is_some_and(|next| {
                        let (Some(last), Some(next)) = (&entries[at].item, &next.item) else {
                            return false;
                        };
                        upright(next) && next.font == item.font && next.x0 - last.x1 < 0.12 * size
                    })
                {
                    at += 1;
                }
                let word: String = entries[start..=at]
                    .iter()
                    .filter_map(|entry| Some(entry.item.as_ref()?.ch))
                    .collect();
                tex = match item.font {
                    Font::Roman if OPERATORS.contains(&word.as_str()) => format!("\\{word}"),
                    Font::Roman if LIMIT_WORDS.contains(&word.as_str()) || word.len() <= 3 => {
                        if word.len() == 1 {
                            word
                        } else {
                            format!("\\mathrm{{{word}}}")
                        }
                    }
                    Font::Roman => format!("\\text{{{word}}}"),
                    // A variable in the text's own italic.
                    Font::Italic if word.len() == 1 => word,
                    Font::Italic => format!("\\mathit{{{word}}}"),
                    Font::Bold => format!("\\mathbf{{{word}}}"),
                    Font::Sans => format!("\\mathsf{{{word}}}"),
                    _ => format!("\\mathtt{{{word}}}"),
                };
            }
            if let (Some(edge), Some(item)) = (edge, first)
                && item.x0 - edge > size
            {
                out.push("\\quad".to_string());
            }
            // Two things stacked between small brackets: a binomial.
            let closes = entries
                .get(at + 1)
                .is_some_and(|next| next.item.as_ref().is_some_and(|item| item.is(')')));
            let entry = &entries[at];
            if tex == "(" && closes && !entry.raised.is_empty() && !entry.lowered.is_empty() {
                tex = format!(
                    "\\binom{{{}}}{{{}}}",
                    self.line(entry.raised.clone(), Vec::new(), depth + 1).0,
                    self.line(entry.lowered.clone(), Vec::new(), depth + 1).0
                );
                edge = entry.raised.iter().chain(&entry.lowered).fold(edge, wider);
                at += 1;
            }
            let entry = &entries[at];
            if !entry.lowered.is_empty() {
                let lowered = self.line(entry.lowered.clone(), Vec::new(), depth + 1).0;
                tex += &format!("_{{{lowered}}}");
            }
            if !entry.raised.is_empty() {
                let raised = self.line(entry.raised.clone(), Vec::new(), depth + 1).0;
                // Only primes: written as on a keyboard.
                if raised.replace("\\prime", "").trim().is_empty() {
                    tex += &"'".repeat(raised.matches("\\prime").count());
                } else {
                    tex += &format!("^{{{raised}}}");
                }
            }
            out.push(tex);
            edge = entry
                .item
                .iter()
                .chain(&entry.raised)
                .chain(&entry.lowered)
                .fold(edge, wider);
            at += 1;
        }
        out.join(" ")
    }
}

/// The right end of what is written once `item` is.
fn wider(edge: Option<f32>, item: &Item) -> Option<f32> {
    Some(edge.map_or(item.x1, |edge| edge.max(item.x1)))
}

/// The LaTeX of one item: what it was read as, or its character.
fn tex_of(item: &Item) -> String {
    if let Some(tex) = &item.tex {
        return tex.clone();
    }
    let (ch, font) = (item.ch, item.font);
    if let Some(name) = greek(ch) {
        return match font {
            Font::BoldMathItalic | Font::Bold => format!("\\boldsymbol{{\\{name}}}"),
            _ => format!("\\{name}"),
        };
    }
    if let Some(symbol) = symbol(ch) {
        return symbol.to_string();
    }
    let style = match font {
        // The capital letters of TeX's symbol font.
        Font::Symbols if ch.is_ascii_alphabetic() => "mathcal",
        Font::Blackboard if ch.is_ascii_alphanumeric() => "mathbb",
        Font::Script if ch.is_ascii_alphabetic() => "mathscr",
        Font::Fraktur if ch.is_ascii_alphabetic() => "mathfrak",
        Font::BoldMathItalic if ch.is_ascii_alphabetic() => "boldsymbol",
        Font::Bold if ch.is_ascii_digit() => "mathbf",
        _ => "",
    };
    if !style.is_empty() {
        return format!("\\{style}{{{ch}}}");
    }
    match ch {
        '⎛' | '⎜' | '⎝' => "(".to_string(),
        '⎞' | '⎟' | '⎠' => ")".to_string(),
        '⎡' | '⎢' | '⎣' => "[".to_string(),
        '⎤' | '⎥' | '⎦' => "]".to_string(),
        '⎧' | '⎨' | '⎩' | '⎪' => "\\{".to_string(),
        '⎫' | '⎬' | '⎭' => "\\}".to_string(),
        // A glyph that the PDF does not name.
        ch if ch.is_control() || ch == '\u{fffd}' => "?".to_string(),
        ch => ch.to_string(),
    }
}

/// Writes what several characters print as the one command for it.
fn tidy(tex: &str) -> String {
    let mut tex = tex
        .replace("\\not =", "\\neq")
        .replace(". . .", "\\ldots")
        .replace("\\cdot \\cdot \\cdot", "\\cdots");
    // An arrow that is drawn out with minus signs.
    while let Some(at) = tex.find("- \\to") {
        let start = tex[..at].trim_end_matches("- ").len();
        tex.replace_range(start..at + "- \\to".len(), "\\longrightarrow");
    }
    tex
}

/// Whether `tex` can be trusted. It cannot when a glyph has no name, a
/// lower case letter comes from a symbol font (a symbol this module has no
/// table for), a script hangs on nothing, the rows have no brackets around
/// them, the brackets do not close, or an accent is left over.
fn is_sound(tex: &str) -> bool {
    let count = |what: &str| tex.matches(what).count();
    let unknown = tex.contains('?')
        || !tex.is_ascii()
        || tex.contains('`')
        || tex.match_indices("\\mathcal{").any(|(at, start)| {
            tex[at + start.len()..]
                .starts_with(|ch: char| ch.is_ascii_lowercase() || ch.is_ascii_digit())
        });
    let hanging = tex.replace("\\{}", "").contains("{}");
    let open = count("(") != count(")")
        || count("[") != count("]")
        || (count("\\{") != count("\\}") && !tex.contains("\\begin{cases}"));
    !(unknown || hanging || open || tex.contains("\\begin{matrix}"))
}

/// The name of a Greek letter's command.
fn greek(ch: char) -> Option<&'static str> {
    Some(match ch {
        'α' => "alpha",
        'β' => "beta",
        'γ' => "gamma",
        'δ' => "delta",
        'ϵ' => "epsilon",
        'ε' => "varepsilon",
        'ζ' => "zeta",
        'η' => "eta",
        'θ' => "theta",
        'ϑ' => "vartheta",
        'ι' => "iota",
        'κ' => "kappa",
        'λ' => "lambda",
        'μ' | 'µ' => "mu",
        'ν' => "nu",
        'ξ' => "xi",
        'π' => "pi",
        'ϖ' => "varpi",
        'ρ' => "rho",
        'ϱ' => "varrho",
        'σ' => "sigma",
        'ς' => "varsigma",
        'τ' => "tau",
        'υ' => "upsilon",
        'ϕ' => "phi",
        'φ' => "varphi",
        'χ' => "chi",
        'ψ' => "psi",
        'ω' => "omega",
        'Γ' => "Gamma",
        'Δ' | '∆' => "Delta",
        'Θ' => "Theta",
        'Λ' => "Lambda",
        'Ξ' => "Xi",
        'Π' => "Pi",
        'Σ' => "Sigma",
        'Υ' => "Upsilon",
        'Φ' => "Phi",
        'Ψ' => "Psi",
        'Ω' => "Omega",
        _ => return None,
    })
}

/// What LaTeX writes for a symbol: a command, or other characters.
fn symbol(ch: char) -> Option<&'static str> {
    Some(match ch {
        '−' | '–' | '—' => "-",
        '·' | '⋅' => "\\cdot",
        '×' => "\\times",
        '∗' => "*",
        '÷' => "\\div",
        '⋄' => "\\diamond",
        '±' => "\\pm",
        '∓' => "\\mp",
        '⊕' => "\\oplus",
        '⊖' => "\\ominus",
        '⊗' => "\\otimes",
        '⊘' => "\\oslash",
        '⊙' => "\\odot",
        '◯' => "\\bigcirc",
        '∘' | '◦' | '˚' => "\\circ",
        '∙' | '•' => "\\bullet",
        '≍' => "\\asymp",
        '≡' => "\\equiv",
        '⊆' => "\\subseteq",
        '⊇' => "\\supseteq",
        '≤' => "\\leq",
        '≥' => "\\geq",
        '⪯' => "\\preceq",
        '⪰' => "\\succeq",
        '∼' => "\\sim",
        '≈' => "\\approx",
        '⊂' => "\\subset",
        '⊃' => "\\supset",
        '≪' => "\\ll",
        '≫' => "\\gg",
        '≺' => "\\prec",
        '≻' => "\\succ",
        '←' => "\\leftarrow",
        '→' => "\\to",
        '↑' => "\\uparrow",
        '↓' => "\\downarrow",
        '↔' => "\\leftrightarrow",
        '↗' => "\\nearrow",
        '↘' => "\\searrow",
        '≃' => "\\simeq",
        '⇐' => "\\Leftarrow",
        '⇒' => "\\Rightarrow",
        '⇑' => "\\Uparrow",
        '⇓' => "\\Downarrow",
        '⇔' => "\\Leftrightarrow",
        '∝' => "\\propto",
        '′' => "\\prime",
        '∞' => "\\infty",
        '∈' => "\\in",
        '∋' => "\\ni",
        '△' => "\\triangle",
        '▽' => "\\triangledown",
        '∀' => "\\forall",
        '∃' => "\\exists",
        '¬' => "\\neg",
        '∅' | 'ø' => "\\emptyset",
        'ℜ' => "\\Re",
        'ℑ' => "\\Im",
        '⊤' => "\\top",
        '⊥' | '⟂' => "\\perp",
        'ℵ' => "\\aleph",
        '∪' => "\\cup",
        '∩' => "\\cap",
        '⊎' => "\\uplus",
        '∧' => "\\wedge",
        '∨' => "\\vee",
        '⊢' => "\\vdash",
        '⊣' => "\\dashv",
        '⌊' => "\\lfloor",
        '⌋' => "\\rfloor",
        '⌈' => "\\lceil",
        '⌉' => "\\rceil",
        '{' => "\\{",
        '}' => "\\}",
        '⟨' | '〈' => "\\langle",
        '⟩' | '〉' => "\\rangle",
        '‖' | '∥' => "\\|",
        '↕' => "\\updownarrow",
        '\\' | '∖' => "\\setminus",
        '≀' => "\\wr",
        '∇' => "\\nabla",
        '∫' => "\\int",
        '⊔' => "\\sqcup",
        '⊓' => "\\sqcap",
        '⊑' => "\\sqsubseteq",
        '⊒' => "\\sqsupseteq",
        '†' => "\\dagger",
        '‡' => "\\ddagger",
        '∂' => "\\partial",
        'ℓ' => "\\ell",
        '℘' => "\\wp",
        'ı' => "\\imath",
        'ȷ' => "\\jmath",
        '⋆' => "\\star",
        '∑' => "\\sum",
        '∏' => "\\prod",
        '∐' => "\\coprod",
        '⋃' => "\\bigcup",
        '⋂' => "\\bigcap",
        '⨄' => "\\biguplus",
        '⋀' => "\\bigwedge",
        '⋁' => "\\bigvee",
        '⨆' => "\\bigsqcup",
        '∮' => "\\oint",
        '⨀' => "\\bigodot",
        '⨁' => "\\bigoplus",
        '⨂' => "\\bigotimes",
        '≠' => "\\neq",
        '≲' => "\\lesssim",
        '≳' => "\\gtrsim",
        '≜' => "\\triangleq",
        '≔' => ":=",
        '≐' => "\\doteq",
        '≅' => "\\cong",
        '∣' => "\\mid",
        '∤' => "\\nmid",
        '∦' => "\\nparallel",
        '⊊' => "\\subsetneq",
        '⊋' => "\\supsetneq",
        '∉' => "\\notin",
        '⊈' => "\\nsubseteq",
        '≰' => "\\nleq",
        '≱' => "\\ngeq",
        '…' => "\\dots",
        '⋯' => "\\cdots",
        '⋮' => "\\vdots",
        '⋱' => "\\ddots",
        'ℏ' | 'ħ' => "\\hbar",
        '□' => "\\square",
        '■' | '∎' => "\\blacksquare",
        '⇝' => "\\leadsto",
        '↦' => "\\mapsto",
        '⟶' => "\\longrightarrow",
        '⟵' => "\\longleftarrow",
        '⟹' => "\\Longrightarrow",
        '⟺' => "\\Longleftrightarrow",
        '↪' => "\\hookrightarrow",
        '⇀' => "\\rightharpoonup",
        '⊸' => "\\multimap",
        '⊨' => "\\models",
        '⊩' => "\\Vdash",
        '≼' => "\\preccurlyeq",
        '≽' => "\\succcurlyeq",
        '⩽' => "\\leqslant",
        '⩾' => "\\geqslant",
        '∴' => "\\therefore",
        '∵' => "\\because",
        '∢' => "\\sphericalangle",
        '∠' => "\\angle",
        '⌣' => "\\smile",
        '⌢' => "\\frown",
        '♭' => "\\flat",
        '♮' => "\\natural",
        '♯' => "\\sharp",
        '§' => "\\S",
        '¶' => "\\P",
        '%' => "\\%",
        '#' => "\\#",
        '&' => "\\&",
        '$' => "\\$",
        '_' => "\\_",
        '’' => "'",
        '‘' => "`",
        '”' => "''",
        '“' => "``",
        '∔' => "\\dotplus",
        '⊺' => "\\intercal",
        '⊛' => "\\circledast",
        '⊚' => "\\circledcirc",
        '⋉' => "\\ltimes",
        '⋊' => "\\rtimes",
        '↾' => "\\upharpoonright",
        '⇌' => "\\rightleftharpoons",
        '∬' => "\\iint",
        '∭' => "\\iiint",
        'ð' => "\\eth",
        '∁' => "\\complement",
        '∶' => ":",
        '⟦' => "\\llbracket",
        '⟧' => "\\rrbracket",
        '≢' => "\\not\\equiv",
        '≉' => "\\not\\approx",
        '≁' => "\\nsim",
        '≯' => "\\ngtr",
        '≮' => "\\nless",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬀ' => "ff",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        '\u{338}' => "\\not",
        '⊲' => "\\lhd",
        '⊳' => "\\rhd",
        '⋈' => "\\bowtie",
        '≬' => "\\between",
        '∽' => "\\backsim",
        '⊴' => "\\unlhd",
        '⊵' => "\\unrhd",
        '°' => "^{\\circ}",
        '∡' => "\\measuredangle",
        '⌜' => "\\ulcorner",
        '⌝' => "\\urcorner",
        _ => return None,
    })
}

/// The name of the command that sets this accent over a letter.
fn accent(ch: char) -> Option<&'static str> {
    Some(match ch {
        'ˆ' | '^' | '\u{302}' => "hat",
        '˜' | '~' | '\u{303}' => "tilde",
        '¯' | 'ˉ' | '\u{304}' => "bar",
        '˙' | '\u{307}' => "dot",
        '¨' | '\u{308}' => "ddot",
        '´' | '\u{301}' => "acute",
        '`' => "grave",
        'ˇ' => "check",
        '˘' => "breve",
        '\u{20d7}' => "vec",
        '˚' => "mathring",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::layout::{Font, Glyph, Layout};
    use crate::{Rect, TextChar};

    /// A page as PDFium gives it, set by hand: each character half an em
    /// wide and "i", "l", ".", and "," a quarter, a space without a box
    /// between two words, and a line break without boxes after each line.
    #[derive(Default)]
    struct Page {
        chars: Vec<TextChar>,
        glyphs: Vec<Glyph>,
        rules: Vec<Rect>,
    }

    impl Page {
        /// Sets `text` in `font` from `left` on `baseline`.
        fn set(&mut self, left: f32, baseline: f32, size: f32, font: Font, text: &str) {
            let mut at = left;
            for ch in text.chars() {
                let width = match ch {
                    'i' | 'l' | '.' | ',' | ' ' => 0.25 * size,
                    _ => 0.5 * size,
                };
                let rect = Rect {
                    left: at,
                    right: at + width,
                    bottom: baseline - 0.2 * size,
                    top: baseline + 0.7 * size,
                };
                self.chars.push(TextChar {
                    ch,
                    rect: (ch != ' ').then_some(rect),
                });
                self.glyphs.push(Glyph {
                    size,
                    baseline,
                    font,
                    ..Glyph::default()
                });
                at += width;
            }
        }

        fn end(&mut self) {
            for ch in "\r\n".chars() {
                self.chars.push(TextChar { ch, rect: None });
                self.glyphs.push(Glyph::default());
            }
        }

        /// Draws a thin line from `left` to `right` at height `y`.
        fn rule(&mut self, left: f32, right: f32, y: f32) {
            self.rules.push(Rect {
                left,
                right,
                bottom: y - 0.2,
                top: y + 0.2,
            });
        }

        /// What Copy as LaTeX gives after a drag between two points.
        fn drag(&self, from: (f32, f32), to: (f32, f32)) -> Option<String> {
            let layout = Layout::with_rules(&self.chars, &self.glyphs, self.rules.clone());
            let anchor = layout.caret_at(from.0, from.1, None)?;
            let focus = layout.caret_at(to.0, to.1, Some(anchor))?;
            layout.latex(&layout.select(anchor, focus))
        }
    }

    /// "where x_i^2 holds" on one line. The page has the exponent before
    /// the index, which stands under it.
    fn sentence() -> Page {
        let mut page = Page::default();
        page.set(100., 500., 10., Font::Roman, "where ");
        page.set(130., 500., 10., Font::MathItalic, "x");
        page.set(135., 503.6, 7., Font::Roman, "2");
        page.set(135., 498.5, 7., Font::MathItalic, "i");
        page.set(140., 500., 10., Font::Roman, " holds");
        page.end();
        page
    }

    #[test]
    fn an_index_and_an_exponent_in_a_sentence_hang_on_their_letter() {
        let tex = sentence().drag((131., 503.), (138., 499.));
        assert_eq!(tex.as_deref(), Some("$x_{i}^{2}$"));
    }

    #[test]
    fn a_drag_that_ends_on_the_exponent_takes_the_index_under_it_too() {
        let tex = sentence().drag((131., 503.), (138., 506.));
        assert_eq!(tex.as_deref(), Some("$x_{i}^{2}$"));
    }

    #[test]
    fn greek_letters_and_signs_have_their_names() {
        let mut page = Page::default();
        page.set(100., 500., 10., Font::Roman, "for ");
        page.set(120., 500., 10., Font::MathItalic, "α");
        page.set(127., 500., 10., Font::Symbols, "≤");
        page.set(134., 500., 10., Font::MathItalic, "β");
        page.set(139., 500., 10., Font::Roman, " only");
        page.end();
        let tex = page.drag((121., 503.), (138., 503.));
        assert_eq!(tex.as_deref(), Some("$\\alpha \\leq \\beta$"));
    }

    /// "y = (a + b) / c" as a fraction on lines of its own between two
    /// lines of text, with the number of the equation at the right margin.
    fn fraction() -> Page {
        let mut page = Page::default();
        page.set(100., 530., 10., Font::Roman, "The mean of the two is");
        page.end();
        page.set(200., 500., 10., Font::MathItalic, "y");
        page.set(208., 500., 10., Font::Roman, "=");
        page.end();
        page.set(220., 507., 10., Font::MathItalic, "a");
        page.set(227., 507., 10., Font::Roman, "+");
        page.set(234., 507., 10., Font::MathItalic, "b");
        page.end();
        page.rule(219., 240., 502.5);
        page.set(227., 493., 10., Font::MathItalic, "c");
        page.end();
        page.set(400., 500., 10., Font::Roman, "(12)");
        page.end();
        page.set(100., 470., 10., Font::Roman, "which the next section uses.");
        page.end();
        page
    }

    #[test]
    fn a_fraction_is_what_stands_over_and_under_its_bar() {
        let tex = fraction().drag((201., 503.), (231., 496.));
        assert_eq!(tex.as_deref(), Some("$$y = \\frac{a + b}{c}$$"));
    }

    #[test]
    fn a_small_fraction_in_a_sentence_leaves_the_lines_around_it() {
        // The letters of the lines above and below are right over and
        // under the fraction, nearer than a numerator is to its bar.
        let mut page = Page::default();
        page.set(
            100.,
            511.,
            10.,
            Font::Roman,
            "the scale that we choose here",
        );
        page.end();
        page.set(100., 500., 10., Font::Roman, "of ");
        page.set(121., 503.5, 7., Font::Roman, "1");
        page.rule(119., 127., 502.5);
        page.set(121., 496., 7., Font::MathItalic, "d");
        page.set(130., 500., 10., Font::Roman, " and the mean of them");
        page.end();
        page.set(100., 489., 10., Font::Roman, "are the same for the two");
        page.end();
        let tex = page.drag((122., 506.), (124., 498.));
        assert_eq!(tex.as_deref(), Some("$\\frac{1}{d}$"));
    }

    #[test]
    fn a_drag_along_the_line_of_a_displayed_formula_takes_all_of_it() {
        // The numerator and the denominator are lines of their own, which
        // a drag over "y =" does not reach.
        let tex = fraction().drag((201., 503.), (212., 503.));
        assert_eq!(tex.as_deref(), Some("$$y = \\frac{a + b}{c}$$"));
    }

    #[test]
    fn a_drag_that_starts_late_and_ends_early_takes_all_of_it() {
        // "softmax(a / c)V" on lines of its own. The bracket and the "V"
        // after the fraction are a line of two characters. The drag
        // starts in "softmax" and ends between the bracket and the "V".
        let mut page = Page::default();
        page.set(
            100.,
            530.,
            10.,
            Font::Roman,
            "The weights of the values are",
        );
        page.end();
        page.set(200., 500., 10., Font::Roman, "softmax(");
        page.end();
        page.set(244., 507., 10., Font::MathItalic, "a");
        page.end();
        page.rule(242., 252., 502.5);
        page.set(244., 493., 10., Font::MathItalic, "c");
        page.end();
        page.set(254., 500., 10., Font::Roman, ")");
        page.set(259., 500., 10., Font::MathItalic, "V");
        page.end();
        page.set(100., 470., 10., Font::Roman, "which the next section uses.");
        page.end();
        let tex = page.drag((211., 503.), (258., 503.));
        assert_eq!(
            tex.as_deref(),
            Some("$$\\text{softmax} ( \\frac{a}{c} ) V$$")
        );
    }

    #[test]
    fn the_number_of_the_equation_is_left_out() {
        let mut page = Page::default();
        page.set(200., 500., 10., Font::MathItalic, "E");
        page.set(208., 500., 10., Font::Roman, "=");
        page.set(216., 500., 10., Font::MathItalic, "mc");
        page.set(226., 503.6, 7., Font::Roman, "2");
        page.set(400., 500., 10., Font::Roman, "(12)");
        page.end();
        let tex = page.drag((201., 503.), (419., 503.));
        assert_eq!(tex.as_deref(), Some("$$E = m c^{2}$$"));
    }

    #[test]
    fn a_root_covers_what_is_under_its_roof() {
        let mut page = Page::default();
        page.set(100., 500., 10., Font::Roman, "so ");
        // TeX's root sign hangs from the height of its roof.
        page.set(115., 508., 10., Font::Symbols, "√");
        page.rule(120., 136., 508.);
        page.set(120., 500., 10., Font::MathItalic, "x");
        page.set(125., 500., 10., Font::Roman, "+");
        page.set(130., 500., 10., Font::Roman, "1");
        page.set(136., 500., 10., Font::Roman, " is real");
        page.end();
        let tex = page.drag((121., 503.), (134., 503.));
        assert_eq!(tex.as_deref(), Some("$\\sqrt{x + 1}$"));
    }

    fn sum() -> Page {
        let mut page = Page::default();
        page.set(100., 530., 10., Font::Roman, "The total is");
        page.end();
        page.set(200., 510., 10., Font::Extension, "∑");
        // The sign hangs below its baseline, and PDFium gives its ink.
        let ink = Rect {
            left: 200.,
            right: 210.,
            bottom: 492.,
            top: 510.,
        };
        page.chars.last_mut().unwrap().rect = Some(ink);
        page.glyphs.last_mut().unwrap().ink = Some(ink);
        page.set(212., 500., 10., Font::MathItalic, "a");
        page.set(217., 498.5, 7., Font::MathItalic, "i");
        page.end();
        page.set(203., 513., 7., Font::MathItalic, "n");
        page.end();
        page.set(199.5, 484., 7., Font::MathItalic, "i");
        page.set(203., 484., 7., Font::Roman, "=");
        page.set(206.5, 484., 7., Font::Roman, "1");
        page.end();
        page.set(100., 460., 10., Font::Roman, "which is finite.");
        page.end();
        page
    }

    #[test]
    fn the_limits_of_a_sum_come_with_it() {
        let page = sum();
        let tex = page.drag((213., 503.), (219., 500.));
        assert_eq!(tex.as_deref(), Some("$$\\sum_{i = 1}^{n} a_{i}$$"));
    }

    #[test]
    fn a_part_of_a_line_of_formulas_is_that_part() {
        // A row of a table of formulas: no words, and less than most of
        // the line is selected.
        let mut page = Page::default();
        page.set(100., 500., 10., Font::MathItalic, "a");
        page.set(106., 500., 10., Font::Roman, "+");
        page.set(112., 500., 10., Font::MathItalic, "b");
        page.set(140., 500., 10., Font::MathItalic, "c");
        page.set(146., 500., 10., Font::Roman, "+");
        page.set(152., 500., 10., Font::MathItalic, "d");
        page.set(180., 500., 10., Font::MathItalic, "e");
        page.set(186., 500., 10., Font::Roman, "+");
        page.set(192., 500., 10., Font::MathItalic, "f");
        page.end();
        let tex = page.drag((101., 503.), (116., 503.));
        assert_eq!(tex.as_deref(), Some("$a + b$"));
    }

    /// "with f(x) as before" on one line.
    fn call() -> Page {
        let mut page = Page::default();
        page.set(100., 500., 10., Font::Roman, "with ");
        page.set(125., 500., 10., Font::MathItalic, "f");
        page.set(130., 500., 10., Font::Roman, "(");
        page.set(135., 500., 10., Font::MathItalic, "x");
        page.set(140., 500., 10., Font::Roman, ") as before");
        page.end();
        page
    }

    #[test]
    fn a_bracket_that_does_not_close_is_not_trusted() {
        assert_eq!(call().drag((126., 503.), (139., 503.)), None);
        let whole = call().drag((126., 503.), (144., 503.));
        assert_eq!(whole.as_deref(), Some("$f ( x )$"));
    }

    #[test]
    fn a_sentence_is_no_formula() {
        // "The mean of the two is", the line over the fraction.
        assert_eq!(fraction().drag((101., 533.), (190., 533.)), None);
    }

    #[test]
    fn a_glyph_without_a_name_is_not_trusted() {
        let mut page = Page::default();
        page.set(100., 500., 10., Font::Roman, "with ");
        page.set(125., 500., 10., Font::MathItalic, "x");
        page.set(132., 500., 10., Font::Symbols, "\u{fffd}");
        page.set(139., 500., 10., Font::MathItalic, "y");
        page.set(144., 500., 10., Font::Roman, " as before");
        page.end();
        assert_eq!(page.drag((126., 503.), (143., 503.)), None);
    }

    #[test]
    fn a_click_selects_no_formula() {
        assert_eq!(fraction().drag((201., 503.), (201., 503.)), None);
    }
}
