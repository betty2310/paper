//! A page's text as a reader sees it: lines, and the blocks of lines that
//! are read together, each prose, code, or a table. PDFium gives the
//! characters in the order the PDF draws them and knows nothing of columns,
//! so a pointer in the gutter used to pick a character of the other column,
//! two listings side by side came out line by line, and every copy kept the
//! page's line breaks and hyphens.
//!
//! A [`Layout`] holds the characters in reading order, with a line break
//! after each line. It derefs to them, so [`crate::text`] works on it. The
//! reader asks it which caret is under the pointer, what a drag selects, and
//! for the text of a selection as a person would type it: paragraphs in one
//! line each, split words joined, code with its indentation, table cells
//! with tabs between them.
//!
//! The ideas are those of TextGlide (https://github.com/exezbcz/textglide,
//! MIT), which does this for PDF.js: pick the block first, then the line,
//! then the letter, and let the page's own words say whether a hyphen at a
//! line end belongs to the word. None of its code is here.

use std::collections::HashMap;
use std::ops::{Deref, Range};

use unicode_normalization::UnicodeNormalization;

use crate::{Rect, TextChar, formula};

/// The kind of font a character is set in, which says what a letter is in
/// a formula: an upright "d" is not the variable d, and a capital of TeX's
/// symbol font is calligraphic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Font {
    #[default]
    Roman,
    Bold,
    Italic,
    Sans,
    Typewriter,
    /// TeX's math italic, with the Greek letters.
    MathItalic,
    BoldMathItalic,
    /// TeX's symbols: operators, relations, arrows, and calligraphic
    /// capitals.
    Symbols,
    /// TeX's extension font: big brackets and operators that hang from
    /// their baseline.
    Extension,
    Blackboard,
    Script,
    Fraktur,
}

/// What PDFium knows of a character beside its box, which tells a raised
/// "2" from the line above and the stamp in the margin from the text.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Glyph {
    /// The font size in points, as the page shows it.
    pub size: f32,
    /// The y coordinate of the line the character stands on.
    pub baseline: f32,
    /// Turned text, such as the stamp arXiv prints up the left margin.
    pub sideways: bool,
    pub font: Font,
    /// The box of the glyph's ink, which says how far a big bracket hangs
    /// below its baseline.
    pub ink: Option<Rect>,
}

impl Glyph {
    /// A guess from the character's box, for characters that come without
    /// PDFium: its box reaches from the font's descent to its ascent.
    fn of(rect: Rect) -> Self {
        let height = rect.top - rect.bottom;
        Glyph {
            size: height / 0.9,
            baseline: rect.bottom + 0.24 * height,
            ..Glyph::default()
        }
    }
}

/// A wider gap than this on a line, in em, starts another cell: a column of
/// a table, a listing beside a listing, or the number of an equation. The
/// space between two words of a justified line stays well below it.
const CELL_GAP: f32 = 1.4;
/// Two listings side by side are at least this many letters apart. Code
/// that lines up its comments has fewer spaces before them.
const LISTING_GAP: f32 = 8.;
/// A line stands at most this many em below the line it follows in a
/// block.
const MAX_STEP: f32 = 2.6;
/// A step this much larger than the block's own is the space between two
/// paragraphs or around a heading.
const LOOSE_STEP: f32 = 1.3;
/// The first line of a paragraph is indented by about an em.
const INDENT: f32 = 0.95;

/// What a block of lines is, which decides how a copy joins them.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Prose,
    /// Letters of one width, `advance` points each, and lines `pitch`
    /// points apart.
    Code {
        advance: f32,
        pitch: f32,
    },
    /// Every line is a cell.
    Table,
    /// Turned text, in PDFium's order.
    Sideways,
}

/// What follows a line of prose in its block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The sentence goes on in the next line.
    Wrap,
    /// The line ends early: a step of an algorithm, an address, a heading.
    Break,
    Paragraph,
}

#[derive(Debug, Clone, PartialEq)]
struct Line {
    /// The line's characters in the layout, without the break after them.
    range: Range<usize>,
    block: usize,
    /// From the first to the last character, and from the descent to the
    /// ascent of the full size ones.
    rect: Rect,
    baseline: f32,
    size: f32,
    /// In a table, the cell's row and column.
    row: usize,
    column: usize,
    end: End,
}

#[derive(Debug, Clone, PartialEq)]
struct Block {
    lines: Range<usize>,
    rect: Rect,
    kind: Kind,
}

/// The text of one page in reading order. See the module's description.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    chars: Vec<TextChar>,
    lines: Vec<Line>,
    blocks: Vec<Block>,
    /// Where the turned text starts, which no drag from upright text
    /// reaches.
    upright: usize,
    /// How often each word stands on the page, for [`Layout::count`].
    words: HashMap<String, u32>,
    /// What PDFium knows of each of `chars`, and the lines drawn on the
    /// page, for [`Layout::latex`].
    glyphs: Vec<Glyph>,
    rules: Vec<Rect>,
}

impl Deref for Layout {
    type Target = [TextChar];

    fn deref(&self) -> &[TextChar] {
        &self.chars
    }
}

impl From<Vec<TextChar>> for Layout {
    /// The layout of characters that come without PDFium's sizes.
    fn from(chars: Vec<TextChar>) -> Self {
        let glyphs = chars
            .iter()
            .map(|char| char.rect.map_or(Glyph::default(), Glyph::of))
            .collect::<Vec<_>>();
        Layout::new(&chars, &glyphs)
    }
}

/// A run of characters on one line with no wide gap in it, while the layout
/// is built.
#[derive(Debug, Clone)]
struct Piece {
    chars: Vec<TextChar>,
    /// The glyph of each of `chars`.
    glyphs: Vec<Glyph>,
    baseline: f32,
    size: f32,
    left: f32,
    right: f32,
    /// The box of the last printed character.
    last: Rect,
    /// Stands right of the piece before it on the same line, across a wide
    /// gap.
    cell: bool,
    /// The descents and ascents of the full size characters.
    bottoms: Vec<f32>,
    tops: Vec<f32>,
    /// A cell of table `table.0`, in row `table.1` and column `table.2`.
    table: Option<(usize, usize, usize)>,
}

enum Relation {
    Same,
    Cell,
    New,
}

impl Piece {
    fn new(char: TextChar, rect: Rect, glyph: Glyph, cell: bool) -> Self {
        Piece {
            chars: vec![char],
            glyphs: vec![glyph],
            baseline: glyph.baseline,
            size: glyph.size,
            left: rect.left,
            right: rect.right,
            last: rect,
            cell,
            bottoms: vec![rect.bottom],
            tops: vec![rect.top],
            table: None,
        }
    }

    /// Where a character with `rect` stands to this piece.
    fn relation(&self, rect: Rect, glyph: Glyph) -> Relation {
        // The part of a line that its letters fill, without the room fonts
        // leave for accents and tall symbols.
        let band = |baseline: f32, size: f32| (baseline - 0.25 * size, baseline + 0.75 * size);
        let (bottom, top) = band(self.baseline, self.size);
        let (low, high) = band(glyph.baseline, glyph.size);
        let shared = top.min(high) - bottom.max(low);
        // A raised or lowered small character shares half of its height
        // with the line. A root sign stands higher than the letters and
        // still covers the line.
        let on_line = shared >= 0.5 * (top - bottom).min(high - low)
            || (glyph.size >= 0.85 * self.size
                && rect.top.min(top) - rect.bottom.max(bottom) >= 0.6 * (top - bottom));
        let em = self.size.max(glyph.size);
        if !on_line || rect.left - self.last.right < -1.2 * em {
            Relation::New
        } else if rect.left - self.right > CELL_GAP * em {
            Relation::Cell
        } else {
            Relation::Same
        }
    }

    fn push(&mut self, char: TextChar, rect: Rect, glyph: Glyph) {
        // A line that starts with a footnote's number takes the size of
        // its letters.
        if glyph.size > 1.15 * self.size {
            self.size = glyph.size;
            self.baseline = glyph.baseline;
            self.bottoms.clear();
            self.tops.clear();
        }
        if glyph.size >= 0.85 * self.size
            && (glyph.baseline - self.baseline).abs() < 0.25 * self.size
        {
            self.bottoms.push(rect.bottom);
            self.tops.push(rect.top);
        }
        self.chars.push(char);
        self.glyphs.push(glyph);
        self.left = self.left.min(rect.left);
        self.right = self.right.max(rect.right);
        self.last = rect;
    }

    /// Takes `other`, which stands right of it on the same line, with one
    /// space between them.
    fn join(&mut self, other: Piece) {
        self.chars.push(SPACE);
        self.chars.extend(other.chars);
        self.glyphs.push(Glyph::default());
        self.glyphs.extend(other.glyphs);
        self.left = self.left.min(other.left);
        self.right = self.right.max(other.right);
        self.last = other.last;
        self.bottoms.extend(other.bottoms);
        self.tops.extend(other.tops);
    }

    fn rect(&self) -> Rect {
        Rect {
            left: self.left,
            right: self.right,
            bottom: median(&self.bottoms).unwrap_or(self.baseline - 0.25 * self.size),
            top: median(&self.tops).unwrap_or(self.baseline + 0.75 * self.size),
        }
    }

    fn printed(&self) -> impl Iterator<Item = (char, Rect)> + '_ {
        self.chars
            .iter()
            .filter_map(|char| Some((char.ch, char.rect?)))
    }
}

const SPACE: TextChar = TextChar {
    ch: ' ',
    rect: None,
};
const BREAK: TextChar = TextChar {
    ch: '\n',
    rect: None,
};

fn median(values: &[f32]) -> Option<f32> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() / 2).copied()
}

/// The lines of a block while the layout is built: indices into the pieces.
#[derive(Debug, Clone)]
struct Stack {
    lines: Vec<usize>,
    left: f32,
    right: f32,
    /// The step from one line to the next, once it has two lines.
    pitch: Option<f32>,
    /// The letter width, when its lines are set in a fixed pitch font.
    fixed: Option<f32>,
    kind: Kind,
}

impl Layout {
    /// The layout of a page's `chars`, which come in PDFium's order with
    /// its spaces and line breaks, each with its `glyphs` entry.
    pub fn new(chars: &[TextChar], glyphs: &[Glyph]) -> Self {
        Self::with_rules(chars, glyphs, Vec::new())
    }

    /// [`Layout::new`] of a page with the thin horizontal lines `rules`
    /// drawn on it: the bars of its fractions and the roofs of its roots.
    pub fn with_rules(chars: &[TextChar], glyphs: &[Glyph], rules: Vec<Rect>) -> Self {
        let (mut pieces, sideways) = pieces(chars, glyphs);
        let widths = code_widths(&pieces);
        let tables = join_rows(&mut pieces, &widths);
        // The letter width of each piece that is set in a fixed pitch font.
        let fixed: Vec<Option<f32>> = pieces
            .iter()
            .map(|piece| code_advance(piece, &widths))
            .collect();
        let mut stacks = stack(&pieces, &fixed, tables);
        join_listings(&mut stacks, &pieces);
        for stack in &mut stacks {
            // Two lines in a typewriter font are as often two links in a
            // footnote as code.
            if let (Kind::Prose, Some(advance), true) =
                (stack.kind, stack.fixed, stack.lines.len() >= 3)
            {
                let pitch = stack.pitch.unwrap_or(1.2 * pieces[stack.lines[0]].size);
                stack.kind = Kind::Code { advance, pitch };
            }
        }

        let mut layout = Layout {
            rules,
            ..Layout::default()
        };
        for stack in &stacks {
            layout.add(stack, &pieces);
        }
        layout.upright = layout.chars.len();
        layout.add_sideways(sideways);
        layout.end_lines();
        layout.count_words();
        layout
    }

    /// Adds a block with the lines of `stack`.
    fn add(&mut self, stack: &Stack, pieces: &[Piece]) {
        let block = self.blocks.len();
        let first = self.lines.len();
        let mut bounds: Option<Rect> = None;
        for (at, &index) in stack.lines.iter().enumerate() {
            let piece = &pieces[index];
            let start = self.chars.len();
            match stack.kind {
                Kind::Code { advance, .. } => {
                    self.chars.extend(spaced(piece, stack.left, advance));
                    // The spaces of a listing leave its glyphs behind, and
                    // code is no formula.
                    self.glyphs.resize(self.chars.len(), Glyph::default());
                }
                _ => {
                    self.chars.extend(&piece.chars);
                    self.glyphs.extend(&piece.glyphs);
                }
            }
            let rect = piece.rect();
            let (_, row, column) = piece.table.unwrap_or_default();
            self.lines.push(Line {
                range: start..self.chars.len(),
                block,
                rect,
                baseline: piece.baseline,
                size: piece.size,
                row,
                column,
                end: End::Break,
            });
            // The cells of a row read as words of one line.
            let same_row = stack.lines.get(at + 1).is_some_and(|&next| {
                piece.table.is_some() && pieces[next].table.map(|cell| cell.1) == Some(row)
            });
            self.chars.push(if same_row { SPACE } else { BREAK });
            self.glyphs.push(Glyph::default());
            bounds = Some(bounds.map_or(rect, |bounds| union(bounds, rect)));
        }
        if let Some(rect) = bounds {
            self.blocks.push(Block {
                lines: first..self.lines.len(),
                rect,
                kind: stack.kind,
            });
        }
    }

    /// Adds the turned text as one block, with PDFium's line breaks.
    fn add_sideways(&mut self, sideways: Vec<TextChar>) {
        let block = self.blocks.len();
        let first = self.lines.len();
        let mut bounds: Option<Rect> = None;
        for line in sideways.split(|char| char.rect.is_none() && matches!(char.ch, '\r' | '\n')) {
            let Some(rect) = line.iter().filter_map(|char| char.rect).reduce(union) else {
                continue;
            };
            let start = self.chars.len();
            self.chars.extend(line);
            self.lines.push(Line {
                range: start..self.chars.len(),
                block,
                rect,
                baseline: rect.bottom,
                size: rect.top - rect.bottom,
                row: 0,
                column: 0,
                end: End::Break,
            });
            self.chars.push(BREAK);
            bounds = Some(bounds.map_or(rect, |bounds| union(bounds, rect)));
        }
        if let Some(rect) = bounds {
            self.blocks.push(Block {
                lines: first..self.lines.len(),
                rect,
                kind: Kind::Sideways,
            });
        }
        self.glyphs.resize(self.chars.len(), Glyph::default());
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.min(b.left),
        bottom: a.bottom.min(b.bottom),
        right: a.right.max(b.right),
        top: a.top.max(b.top),
    }
}

/// Cuts the characters into pieces: runs on one line without a wide gap.
/// The second list is the turned text, as PDFium gives it.
fn pieces(chars: &[TextChar], glyphs: &[Glyph]) -> (Vec<Piece>, Vec<TextChar>) {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut sideways = Vec::new();
    // What PDFium put between the last printed character and this one.
    let (mut space, mut broke, mut turned) = (false, false, false);
    for (char, glyph) in chars.iter().zip(glyphs) {
        let Some(rect) = char.rect else {
            match char.ch {
                _ if turned => sideways.push(*char),
                ' ' | '\u{a0}' => space = true,
                '\r' | '\n' => broke = true,
                // An accent without a width stays with its letter.
                _ => {
                    if let Some(piece) = pieces.last_mut() {
                        piece.chars.push(*char);
                        piece.glyphs.push(*glyph);
                    }
                }
            }
            continue;
        };
        turned = glyph.sideways;
        if turned {
            sideways.push(*char);
            continue;
        }
        let relation = pieces
            .last()
            .map_or(Relation::New, |piece| piece.relation(rect, *glyph));
        match (relation, pieces.last_mut()) {
            (Relation::Same, Some(piece)) => {
                // PDFium breaks the line at a raised or lowered character
                // and so has no space there; the gap tells.
                let gap = rect.left - piece.right;
                if space || (broke && gap > 0.15 * piece.size) {
                    piece.chars.push(SPACE);
                    piece.glyphs.push(Glyph::default());
                }
                piece.push(*char, rect, *glyph);
            }
            (relation, _) => {
                pieces.push(Piece::new(
                    *char,
                    rect,
                    *glyph,
                    matches!(relation, Relation::Cell),
                ));
            }
        }
        (space, broke) = (false, false);
    }
    (pieces, sideways)
}

/// The steps from each letter of a piece to the letter after it, with the
/// letter. In a fixed pitch font they are all the same. A character's box
/// is no measure: PDFium gives it a tenth of a point wider or narrower.
fn steps(piece: &Piece) -> Vec<(char, f32)> {
    let mut steps = Vec::new();
    let mut before: Option<(char, f32)> = None;
    for char in &piece.chars {
        match char.rect {
            Some(rect) => {
                if let Some((ch, left)) = before
                    && rect.left > left
                {
                    steps.push((ch, rect.left - left));
                }
                before = Some((char.ch, rect.left));
            }
            // A space that PDFium made up is a gap of any width.
            None if char.ch == ' ' => before = None,
            None => {}
        }
    }
    steps
}

/// How far a step may be from a fixed pitch font's letter width.
fn is_step(step: f32, advance: f32) -> bool {
    (step - advance).abs() < 0.03 * advance
}

/// The letter widths of the page's fixed pitch fonts: those of pieces in
/// which a narrow letter takes as much room as a wide one. PDFium's own
/// flag for such fonts is not set for the fonts LaTeX sets code in.
fn code_widths(pieces: &[Piece]) -> Vec<f32> {
    let mut widths: Vec<f32> = Vec::new();
    for piece in pieces {
        let steps = steps(piece);
        let Some(width) = median(&steps.iter().map(|step| step.1).collect::<Vec<_>>()) else {
            continue;
        };
        let narrow = |ch: char| "il.,:;'|!()[]".contains(ch);
        let same = |step: &&(char, f32)| is_step(step.1, width);
        if steps.len() >= 3
            && steps.iter().filter(same).count() * 10 >= steps.len() * 9
            && steps.iter().filter(same).any(|step| narrow(step.0))
            && steps
                .iter()
                .filter(same)
                .any(|step| step.0.is_alphanumeric() && !narrow(step.0))
            && !widths.iter().any(|&known| is_step(known, width))
        {
            widths.push(width);
        }
    }
    widths
}

/// The letter width of `piece` when it is set in one of the page's fixed
/// pitch fonts, whose letter `widths` are known.
fn code_advance(piece: &Piece, widths: &[f32]) -> Option<f32> {
    if widths.is_empty() {
        return None;
    }
    let steps: Vec<f32> = steps(piece).into_iter().map(|step| step.1).collect();
    let Some(step) = median(&steps) else {
        // One character, such as a closing brace: its box has to do.
        let (_, rect) = piece.printed().next()?;
        let width = rect.right - rect.left;
        return widths
            .iter()
            .copied()
            .find(|&known| (width - known).abs() < 0.08 * known);
    };
    let advance = widths.iter().copied().find(|&known| is_step(step, known))?;
    let same = steps.iter().filter(|&&step| is_step(step, advance)).count();
    (same * 10 >= steps.len() * 9).then_some(advance)
}

/// The characters of a line of code with its spaces counted from the gaps:
/// the indentation from `left`, the block's left edge, and every space
/// between two words. PDFium gives one space for any gap.
fn spaced(piece: &Piece, left: f32, advance: f32) -> Vec<TextChar> {
    let count = |gap: f32| (gap / advance).round().max(0.) as usize;
    let mut chars = vec![SPACE; count(piece.left - left)];
    let mut before: Option<f32> = None;
    for char in &piece.chars {
        match char.rect {
            Some(rect) => {
                if let Some(before) = before {
                    let between = count(rect.left - before).saturating_sub(1);
                    chars.extend(std::iter::repeat_n(SPACE, between));
                }
                before = Some(rect.left);
                chars.push(*char);
            }
            None if char.ch == ' ' => {}
            None => chars.push(*char),
        }
    }
    chars
}

/// Decides what the cells of each line are. The rows of a table stay cells
/// and get their row and column; the result is the number of tables. Two
/// listings side by side stay apart, to be read one after the other. Any
/// other cells are one line again, as an equation and its number are.
fn join_rows(pieces: &mut Vec<Piece>, widths: &[f32]) -> usize {
    // The rows, as ranges of pieces.
    let mut rows: Vec<Range<usize>> = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        match rows.last_mut() {
            Some(row) if piece.cell => row.end = index + 1,
            _ => rows.push(index..index + 1),
        }
    }
    // A table is at least two rows of cells that follow each other down the
    // page, one of them with three cells or more. Two cells in a row are
    // also an equation and its number.
    let mut tables = 0;
    let mut joined = vec![false; pieces.len()];
    let mut at = 0;
    while at < rows.len() {
        let mut end = at;
        while end < rows.len()
            && rows[end].len() >= 2
            && (end == at || {
                let (above, here) = (&pieces[rows[end - 1].start], &pieces[rows[end].start]);
                let step = above.baseline - here.baseline;
                step > 0. && step < 3. * above.size.max(here.size)
            })
        {
            end += 1;
        }
        let run = &rows[at..end.max(at + 1)];
        let most = run.iter().map(|row| row.len()).max().unwrap_or(0);
        // The columns are where the rows with the most cells have them; a
        // heading over two columns does not join them.
        let mut columns: Vec<(f32, f32)> = Vec::new();
        if run.len() >= 2 && most >= 3 {
            let mut spans: Vec<(f32, f32)> = run
                .iter()
                .filter(|row| row.len() == most)
                .flat_map(|row| {
                    pieces[row.clone()]
                        .iter()
                        .map(|cell| (cell.left, cell.right))
                })
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (left, right) in spans {
                match columns.last_mut() {
                    Some(last) if left <= last.1 => last.1 = last.1.max(right),
                    _ => columns.push((left, right)),
                }
            }
        }
        // Those rows have their cells under each other. Lines of a few
        // words spread wide do not.
        if columns.len() == most {
            for (number, row) in run.iter().enumerate() {
                let mut last: Option<usize> = None;
                for index in row.clone() {
                    let cell = &pieces[index];
                    let middle = (cell.left + cell.right) / 2.;
                    let column = columns
                        .iter()
                        .position(|&(left, right)| cell.left < right && cell.right > left)
                        .or_else(|| {
                            // Between two columns: the nearer one.
                            (0..columns.len()).min_by(|&a, &b| {
                                let far = |column: usize| {
                                    (middle - (columns[column].0 + columns[column].1) / 2.).abs()
                                };
                                far(a).total_cmp(&far(b))
                            })
                        })
                        .unwrap_or(0);
                    if last.is_some_and(|taken| taken >= column) {
                        // Two pieces in one column are one cell.
                        joined[index] = true;
                    } else {
                        pieces[index].table = Some((tables, number, column));
                        last = Some(column);
                    }
                }
            }
            tables += 1;
            at = end;
            continue;
        }
        for row in run {
            if row.len() < 2 {
                continue;
            }
            let cells = &pieces[row.clone()];
            let listings = cells.windows(2).all(|pair| {
                let advance = code_advance(&pair[0], widths);
                advance.is_some()
                    && advance == code_advance(&pair[1], widths)
                    && pair[1].left - pair[0].right >= LISTING_GAP * advance.unwrap_or(0.)
            });
            if !listings {
                joined[row.start + 1..row.end].fill(true);
            }
        }
        at = end.max(at + 1);
    }
    // Join from the end, so that indices stay true.
    for index in (1..pieces.len()).rev() {
        if joined[index] {
            let piece = pieces.remove(index);
            pieces[index - 1].join(piece);
        }
    }
    tables
}

/// Stacks the pieces into blocks: a piece joins the block whose last line
/// stands right above it at the block's own step, both code (`fixed`) or
/// both not. The cells of a table are one block.
fn stack(pieces: &[Piece], fixed: &[Option<f32>], tables: usize) -> Vec<Stack> {
    let mut stacks: Vec<Stack> = Vec::new();
    let mut of_table: Vec<Option<usize>> = vec![None; tables];
    for (index, piece) in pieces.iter().enumerate() {
        if let Some((table, ..)) = piece.table {
            match of_table[table] {
                Some(at) => {
                    let stack = &mut stacks[at];
                    stack.lines.push(index);
                    stack.left = stack.left.min(piece.left);
                    stack.right = stack.right.max(piece.right);
                }
                None => {
                    of_table[table] = Some(stacks.len());
                    stacks.push(Stack {
                        lines: vec![index],
                        left: piece.left,
                        right: piece.right,
                        pitch: None,
                        fixed: None,
                        kind: Kind::Table,
                    });
                }
            }
            continue;
        }
        // For a stack that `piece` stands under: the step from its last
        // line, and how much of their widths the two share.
        let under = |stack: &Stack| -> Option<(f32, f32)> {
            let above = *stack.lines.last()?;
            let last = &pieces[above];
            let em = last.size.max(piece.size);
            let step = last.baseline - piece.baseline;
            let shared = stack.right.min(piece.right) - stack.left.max(piece.left);
            let narrower = (stack.right - stack.left).min(piece.right - piece.left);
            // A line of code can be short and far indented: it only has
            // to be nearer than a listing beside this one.
            let beside = match fixed[index] {
                Some(advance) => shared > -LISTING_GAP * advance,
                None => shared >= 0.5 * narrower,
            };
            (stack.kind == Kind::Prose
                && step > 0.5 * em
                && step <= MAX_STEP * em
                && last.size.min(piece.size) >= 0.8 * em
                && fixed[above].is_some() == fixed[index].is_some()
                && beside)
                .then_some((step, shared))
        };
        // Two listings side by side come line by line, so the last few
        // blocks are all open. The one that shares the most width takes
        // the piece, and of two that share as much, the later one.
        let found = stacks
            .iter()
            .enumerate()
            .rev()
            .take(6)
            .filter_map(|(at, stack)| Some((at, under(stack)?)))
            .reduce(|best, next| if next.1.1 > best.1.1 { next } else { best })
            .map(|(at, (step, _))| (at, step));
        let alone = |index: usize| Stack {
            lines: vec![index],
            left: pieces[index].left,
            right: pieces[index].right,
            pitch: None,
            fixed: fixed[index],
            kind: Kind::Prose,
        };
        match found {
            Some((at, step)) => {
                let stack = &mut stacks[at];
                match stack.pitch {
                    Some(pitch) if step > LOOSE_STEP * pitch => stacks.push(alone(index)),
                    // A heading and the first line under it are further
                    // apart than that line and the next: the heading is a
                    // block of its own.
                    Some(pitch) if step * LOOSE_STEP < pitch && stack.lines.len() == 2 => {
                        let first = stack.lines.pop().expect("two lines");
                        let head = &pieces[stack.lines[0]];
                        (stack.left, stack.right, stack.pitch) = (head.left, head.right, None);
                        let mut body = alone(first);
                        body.lines.push(index);
                        body.left = body.left.min(piece.left);
                        body.right = body.right.max(piece.right);
                        body.pitch = Some(step);
                        stacks.push(body);
                    }
                    Some(pitch) if step * LOOSE_STEP < pitch => stacks.push(alone(index)),
                    pitch => {
                        stack.lines.push(index);
                        stack.left = stack.left.min(piece.left);
                        stack.right = stack.right.max(piece.right);
                        stack.pitch = Some(pitch.map_or(step, |pitch| pitch.min(step)));
                    }
                }
            }
            None => stacks.push(alone(index)),
        }
    }
    stacks
}

/// Makes one block of a listing that blank lines cut into several, so that
/// its indentation counts from one left edge.
fn join_listings(stacks: &mut Vec<Stack>, pieces: &[Piece]) {
    let mut at = 0;
    while at < stacks.len() {
        let Some(advance) = stacks[at].fixed else {
            at += 1;
            continue;
        };
        let top = pieces[stacks[at].lines[0]].baseline;
        let above = (0..at).rev().find(|&before| {
            let stack = &stacks[before];
            let last = &pieces[*stack.lines.last().expect("a line")];
            let pitch = stack.pitch.or(stacks[at].pitch).unwrap_or(1.2 * last.size);
            let step = last.baseline - top;
            // Indented by whole letters from the same left edge.
            let indent = (stacks[at].left - stack.left) / advance;
            stack.fixed.is_some_and(|other| is_step(other, advance))
                && step > 0.
                && step <= 3.6 * pitch
                && (indent - indent.round()).abs() < 0.2
                && stack.right.min(stacks[at].right) - stack.left.max(stacks[at].left)
                    > -LISTING_GAP * advance
        });
        match above {
            Some(before) => {
                let below = stacks.remove(at);
                let stack = &mut stacks[before];
                stack.pitch = stack.pitch.or(below.pitch);
                stack.lines.extend(below.lines);
                stack.left = stack.left.min(below.left);
                stack.right = stack.right.max(below.right);
            }
            None => at += 1,
        }
    }
}

/// Whether `text` ends a sentence, behind any closing quotes and brackets.
fn ends_sentence(text: &str) -> bool {
    text.trim_end()
        .trim_end_matches(['"', '\'', '\u{201d}', '\u{2019}', ')', ']'])
        .ends_with(['.', '!', '?', ':'])
}

impl Layout {
    fn string(&self, range: Range<usize>) -> String {
        self.chars[range].iter().map(|char| char.ch).collect()
    }

    /// Whether line `a` ends before the right edge `right` of its block
    /// though the first word of line `b` had room after it: the line was
    /// ended on purpose.
    fn ends_early(&self, a: &Line, b: &Line, right: f32) -> bool {
        let word = self.chars[b.range.clone()]
            .iter()
            .take_while(|char| !char.ch.is_whitespace())
            .filter_map(|char| char.rect)
            .reduce(union)
            .map_or(0., |word| word.right - word.left);
        right - a.rect.right > 0.25 * a.size + word
    }

    /// Whether a word goes on in the next line: PDFium marks the hyphen
    /// that splits it with U+0002.
    fn splits_word(&self, line: &Line) -> bool {
        self.chars[line.range.clone()]
            .iter()
            .rev()
            .find(|char| !char.ch.is_whitespace())
            .is_some_and(|char| char.ch == '\u{2}')
    }

    /// Whether the line ends in the number of an equation, as "(12)" or
    /// "(3a)" set apart at the right margin: the text under it starts anew.
    fn ends_numbered(&self, line: &Line) -> bool {
        let mut printed = self.chars[line.range.clone()]
            .iter()
            .rev()
            .filter_map(|char| char.rect.map(|rect| (char.ch, rect)))
            .skip_while(|(ch, _)| ch.is_whitespace())
            .peekable();
        if printed.next().map(|(ch, _)| ch) != Some(')') {
            return false;
        }
        let (mut length, mut digit) = (0, false);
        while let Some((ch, _)) = printed.next_if(|(ch, _)| ch.is_alphanumeric() || *ch == '.') {
            length += 1;
            digit |= ch.is_ascii_digit();
        }
        let Some(('(', open)) = printed.next() else {
            return false;
        };
        digit
            && length <= 4
            && printed
                .find(|(ch, _)| !ch.is_whitespace())
                .is_none_or(|(_, before)| open.left - before.right > line.size)
    }

    /// Where the lines of a block of prose end together: the edge that at
    /// least two of them, and half of those before the last, reach within a
    /// point and a half. A list of short lines and text that is not
    /// justified have none.
    fn full_edge(&self, block: &Block) -> Option<f32> {
        let lines = &self.lines[block.lines.clone()];
        let together = |edge: f32| {
            lines
                .iter()
                .filter(|line| (line.rect.right - edge).abs() <= 1.5)
                .count()
        };
        lines
            .iter()
            .map(|line| (together(line.rect.right), line.rect.right))
            .filter(|&(count, _)| count >= 2 && 2 * count >= lines.len() - 1)
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, edge)| edge)
    }

    /// The right margin of a block of prose: the nearest edge at or past
    /// its widest line where the lines of a block that starts at its left
    /// edge end together. A hyphen or a full stop may hang a little past
    /// that edge. A list of short lines between paragraphs has the margin
    /// of the paragraphs, and a caption across two columns does not move
    /// the margin of the column under it. With no such edge, the margin is
    /// the block's own right edge.
    fn margin(&self, block: &Block) -> f32 {
        let em = self.lines[block.lines.start].size;
        self.blocks
            .iter()
            .filter(|other| {
                other.kind == Kind::Prose && (other.rect.left - block.rect.left).abs() <= em
            })
            .filter_map(|other| self.full_edge(other))
            .filter(|&edge| edge >= block.rect.right - 0.3 * em)
            .min_by(f32::total_cmp)
            .map_or(block.rect.right, |edge| edge.max(block.rect.right))
    }

    /// Decides what follows each line of prose within its block.
    fn end_lines(&mut self) {
        let mut ends = Vec::new();
        for block in self.blocks.iter().filter(|block| block.kind == Kind::Prose) {
            let margin = self.margin(block);
            for at in block.lines.start..block.lines.end.saturating_sub(1) {
                let (a, b) = (&self.lines[at], &self.lines[at + 1]);
                let indented = b.rect.left - block.rect.left >= INDENT * b.size
                    && a.rect.left - block.rect.left < 0.5 * a.size;
                let end = if self.splits_word(a) {
                    End::Wrap
                } else if self.ends_numbered(a)
                    || (indented && ends_sentence(&self.string(a.range.clone())))
                {
                    End::Paragraph
                } else if self.ends_early(a, b, margin) {
                    End::Break
                } else {
                    End::Wrap
                };
                ends.push((at, end));
            }
        }
        for (at, end) in ends {
            self.lines[at].end = end;
        }
    }

    /// What stands between line `a` of this layout, the last of its block
    /// in a selection, and line `b` of `next`, the first of another block
    /// there, on this page or the next: a sentence that goes on in the next
    /// column or on the next page is not cut.
    fn between(&self, a: usize, next: &Layout, b: usize) -> End {
        let (a, b) = (&self.lines[a], &next.lines[b]);
        let (from, to) = (&self.blocks[a.block], &next.blocks[b.block]);
        if from.kind != Kind::Prose || to.kind != Kind::Prose {
            return End::Paragraph;
        }
        // A footnote under a column is not the rest of the column's last
        // sentence, and neither is the text under a numbered equation.
        if a.size.min(b.size) < 0.9 * a.size.max(b.size) || self.ends_numbered(a) {
            return End::Paragraph;
        }
        if self.splits_word(a) {
            return End::Wrap;
        }
        // A block of one line is as wide as its line. It is full only
        // against the block right under it.
        let under = std::ptr::eq(self, next)
            && a.baseline > b.baseline
            && a.baseline - b.baseline <= MAX_STEP * a.size.max(b.size)
            && from.rect.right.min(to.rect.right) > from.rect.left.max(to.rect.left);
        let right = match (from.lines.len(), under) {
            (1, false) => return End::Paragraph,
            (_, true) => self.margin(from).max(to.rect.right),
            (_, false) => self.margin(from),
        };
        let goes_on = !self.ends_early(a, b, right)
            && !ends_sentence(&self.string(a.range.clone()))
            && b.rect.left - to.rect.left < INDENT * b.size;
        if goes_on { End::Wrap } else { End::Paragraph }
    }

    /// Counts the page's words, for the hyphens at line ends: each word in
    /// lower case, each pair with a hyphen between ("high-level"), and each
    /// half of a pair ("high-", "-level"). A word that a line end splits is
    /// left out.
    fn count_words(&mut self) {
        let mut words: HashMap<String, u32> = HashMap::new();
        let mut split = false;
        for line in &self.lines[..self.upright_lines()] {
            let text = self.string(line.range.clone()).to_lowercase();
            let splits = self.splits_word(line);
            let found: Vec<&str> = text
                .split(|ch: char| !ch.is_alphabetic() && ch != '-' && ch != '\u{2010}')
                .filter(|word| !word.is_empty())
                .collect();
            let whole = usize::from(split)..found.len().saturating_sub(usize::from(splits));
            for word in found.get(whole).unwrap_or_default() {
                let halves: Vec<&str> = word
                    .split(['-', '\u{2010}'])
                    .filter(|half| !half.is_empty())
                    .collect();
                if let [word] = halves[..] {
                    *words.entry(word.to_string()).or_default() += 1;
                }
                for pair in halves.windows(2) {
                    for key in [
                        format!("{}-{}", pair[0], pair[1]),
                        format!("{}-", pair[0]),
                        format!("-{}", pair[1]),
                    ] {
                        *words.entry(key).or_default() += 1;
                    }
                }
            }
            split = splits;
        }
        self.words = words;
    }

    /// How often `word` stands on the page: a word in lower case, two words
    /// with a hyphen between them ("high-level"), or one half of such a
    /// pair ("high-", "-level").
    pub fn count(&self, word: &str) -> u32 {
        self.words.get(word).copied().unwrap_or(0)
    }

    /// The number of lines of upright text; the turned lines follow.
    fn upright_lines(&self) -> usize {
        self.lines
            .partition_point(|line| line.range.start < self.upright)
    }

    /// Where the page's text ends for a selection that runs on to the next
    /// page or over the whole document: before the turned text, when that
    /// is the smaller part of the page, as a stamp in the margin is.
    pub fn text_end(&self) -> usize {
        if self.upright * 2 >= self.chars.len() {
            self.upright
        } else {
            self.chars.len()
        }
    }

    /// The line that holds caret `index`. A caret can stand after a line's
    /// last character.
    fn line_of(&self, index: usize) -> Option<usize> {
        let at = self.lines.partition_point(|line| line.range.end < index);
        self.lines
            .get(at)
            .is_some_and(|line| line.range.start <= index)
            .then_some(at)
    }

    /// The line around character `index`, for a triple click.
    pub fn line_at(&self, index: usize) -> Range<usize> {
        self.line_of(index)
            .map_or(index..index, |line| self.lines[line].range.clone())
    }

    /// The line a pointer at `(x, y)` (PDF user space) means. On a line it
    /// is that line. Beside the text it is the nearest line of the nearest
    /// block. During a drag, `from` is the caret the drag is at: the pointer
    /// then stays in that caret's column until it is inside another block,
    /// so the gutter and the margins select to the end of the line beside
    /// them, not text of the next column, and turned text in the margin is
    /// out of reach.
    fn line_near(&self, x: f32, y: f32, from: Option<usize>) -> Option<usize> {
        let upright = self.upright_lines();
        let held = from.and_then(|index| self.line_of(index));
        let inside =
            |rect: &Rect| x >= rect.left && x <= rect.right && y >= rect.bottom && y <= rect.top;
        let beside = |rect: &Rect| (rect.left - x).max(x - rect.right).max(0.);
        let above = |rect: &Rect| (rect.bottom - y).max(y - rect.top).max(0.);
        let nearest = |lines: &mut dyn Iterator<Item = usize>| {
            lines.min_by(|&a, &b| {
                let (a, b) = (&self.lines[a].rect, &self.lines[b].rect);
                (above(a), beside(a))
                    .partial_cmp(&(above(b), beside(b)))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        };
        if held.is_some_and(|line| line >= upright) {
            return nearest(&mut (upright..self.lines.len()));
        }
        // Tight lines overlap: the one whose middle is nearest.
        let on = |lines: Range<usize>| {
            lines
                .filter(|&line| inside(&self.lines[line].rect))
                .min_by(|&a, &b| {
                    let middle = |line: usize| {
                        let rect = &self.lines[line].rect;
                        (y - (rect.bottom + rect.top) / 2.).abs()
                    };
                    middle(a).total_cmp(&middle(b))
                })
        };
        if let Some(line) = on(0..upright) {
            return Some(line);
        }
        if held.is_none()
            && let Some(line) = on(upright..self.lines.len())
        {
            return Some(line);
        }
        let blocks = || {
            self.blocks
                .iter()
                .enumerate()
                .filter(|(_, block)| block.kind != Kind::Sideways)
        };
        let within = blocks().find(|(_, block)| inside(&block.rect));
        let lines: Vec<usize> = match (held, within) {
            (_, Some((_, block))) => block.lines.clone().collect(),
            (Some(line), None) => {
                let column = self.blocks[self.lines[line].block].rect;
                blocks()
                    .filter(|(_, block)| {
                        let shared =
                            column.right.min(block.rect.right) - column.left.max(block.rect.left);
                        let narrower =
                            (column.right - column.left).min(block.rect.right - block.rect.left);
                        shared >= 0.5 * narrower
                    })
                    .flat_map(|(_, block)| block.lines.clone())
                    .collect()
            }
            // A click between two columns is nearer the text above or below
            // it than the text beside it.
            (None, None) => blocks()
                .min_by(|(_, a), (_, b)| {
                    let far = |block: &Block| 3.2 * beside(&block.rect) + above(&block.rect);
                    far(a).total_cmp(&far(b))
                })
                .map(|(_, block)| block.lines.clone().collect())
                .unwrap_or_default(),
        };
        nearest(&mut lines.into_iter())
    }

    /// The printed character of `line` nearest `(x, y)`.
    fn char_near(&self, line: usize, x: f32, y: f32) -> Option<(usize, Rect)> {
        let line = &self.lines[line];
        if self.blocks[line.block].kind == Kind::Sideways {
            let at =
                line.range.start + crate::text::char_at(&self.chars[line.range.clone()], x, y)?;
            return Some((at, self.chars[at].rect?));
        }
        line.range
            .clone()
            .filter_map(|at| Some((at, self.chars[at].rect?)))
            .min_by(|(_, a), (_, b)| {
                let far = |rect: &Rect| {
                    (
                        (rect.left - x).max(x - rect.right).max(0.),
                        (rect.bottom - y).max(y - rect.top).max(0.),
                    )
                };
                far(a)
                    .partial_cmp(&far(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    /// The character a click at `(x, y)` (PDF user space) means, for a
    /// double or triple click. `None` when the page has no text.
    pub fn char_at(&self, x: f32, y: f32) -> Option<usize> {
        let line = self.line_near(x, y, None)?;
        Some(self.char_near(line, x, y)?.0)
    }

    /// The caret position for `(x, y)`: the boundary before the character
    /// the pointer means, or after it when the pointer is past its middle.
    /// `from` is the caret a drag is at; see [`Layout::line_near`].
    pub fn caret_at(&self, x: f32, y: f32, from: Option<usize>) -> Option<usize> {
        let line = self.line_near(x, y, from)?;
        let (at, rect) = self.char_near(line, x, y)?;
        Some(if x > (rect.left + rect.right) / 2. {
            at + 1
        } else {
            at
        })
    }

    /// What a drag from caret `anchor` to caret `focus` selects: the
    /// characters between them in reading order. In a table, a drag down
    /// one column selects that column's cells, not the rows between.
    #[allow(clippy::single_range_in_vec_init)]
    pub fn select(&self, anchor: usize, focus: usize) -> Vec<Range<usize>> {
        let (start, end) = (anchor.min(focus), anchor.max(focus));
        if let (Some(first), Some(last)) = (self.line_of(start), self.line_of(end)) {
            let (a, b) = (&self.lines[first], &self.lines[last]);
            if a.block == b.block
                && self.blocks[a.block].kind == Kind::Table
                && a.column == b.column
                && a.row != b.row
            {
                return self.lines[first..=last]
                    .iter()
                    .filter(|line| line.column == a.column)
                    .map(|line| line.range.clone())
                    .collect();
            }
        }
        if start < end {
            vec![start..end]
        } else {
            Vec::new()
        }
    }

    /// The lines that `ranges` touch, each with the part of it they hold.
    fn parts(&self, ranges: &[Range<usize>]) -> Vec<(usize, Range<usize>)> {
        let mut parts = Vec::new();
        for range in ranges {
            let first = self
                .lines
                .partition_point(|line| line.range.end <= range.start);
            for (at, line) in self.lines.iter().enumerate().skip(first) {
                if line.range.start >= range.end {
                    break;
                }
                let part = range.start.max(line.range.start)..range.end.min(line.range.end);
                if !part.is_empty() {
                    parts.push((at, part));
                }
            }
        }
        parts
    }

    /// The rectangles of a selection, to paint it: one for each line, as
    /// high as the line's letters. Where one is right under another, each
    /// reaches to the middle between them, so the selection has neither
    /// stripes of paper nor bands where two rectangles overlap. The pieces
    /// of a displayed formula, which stand at many heights and are each a
    /// block of their own, are one rectangle around all of them.
    pub fn rects(&self, ranges: &[Range<usize>]) -> Vec<Rect> {
        struct Row {
            /// Its first line, and the line that was added last.
            lines: (usize, usize),
            rect: Rect,
            /// The blocks of its lines: more than one in a formula.
            blocks: Vec<usize>,
            size: f32,
        }
        // How far back the pieces of one formula are.
        const PIECES: usize = 16;
        let mut rows: Vec<Row> = Vec::new();
        for (at, part) in self.parts(ranges) {
            let line = &self.lines[at];
            let block = &self.blocks[line.block];
            let Some(extent) = self.chars[part]
                .iter()
                .filter_map(|char| char.rect)
                .reduce(union)
            else {
                continue;
            };
            let rect = match block.kind {
                Kind::Sideways => extent,
                _ => Rect {
                    left: extent.left,
                    right: extent.right,
                    ..line.rect
                },
            };
            // A piece of a formula stands beside the row at its height, as
            // a fraction does after "=", or it is small and right over or
            // under the row, as the limits of a sum are. Two columns have
            // more than an em between them, and their blocks have many
            // lines. The two lines of a block are pieces only when they are
            // nearer than lines of text are, as a denominator is under the
            // line of its fraction.
            let is_piece = |row: &Row| {
                let short = |block: usize| self.blocks[block].lines.len() <= 2;
                let em = line.size.max(row.size);
                let nearer = at > block.lines.start
                    && (self.lines[at - 1].baseline - line.baseline).abs() < 0.8 * em;
                let shared = row.rect.top.min(rect.top) - row.rect.bottom.max(rect.bottom);
                let gap = (rect.left - row.rect.right).max(row.rect.left - rect.right);
                let small = line.size.min(row.size) < 0.8 * em;
                block.kind == Kind::Prose
                    && (nearer || !row.blocks.contains(&line.block))
                    && row
                        .blocks
                        .iter()
                        .all(|&other| self.blocks[other].kind == Kind::Prose)
                    && ((shared > 0.15 * em
                        && gap <= em
                        && (short(line.block) || row.blocks.iter().all(|&other| short(other))))
                        // The last line of a paragraph is as near over a
                        // limit as the sum sign is under it, and its block
                        // is long.
                        || (small
                            && gap < 0.
                            && shared > -0.5 * em
                            && short(line.block)
                            && row.blocks.iter().all(|&other| short(other))))
            };
            let from = rows.len().saturating_sub(PIECES);
            let mut pieces = (from..rows.len()).filter(|&row| is_piece(&rows[row]));
            let Some(first) = pieces.next() else {
                rows.push(Row {
                    lines: (at, at),
                    rect,
                    blocks: vec![line.block],
                    size: line.size,
                });
                continue;
            };
            // The piece may stand between two rows that it makes one.
            let rest: Vec<usize> = pieces.collect();
            for &other in rest.iter().rev() {
                let other = rows.remove(other);
                rows[first].rect = union(rows[first].rect, other.rect);
                rows[first].blocks.extend(other.blocks);
                rows[first].size = rows[first].size.max(other.size);
            }
            let row = &mut rows[first];
            row.lines.1 = at;
            row.rect = union(row.rect, rect);
            row.blocks.push(line.block);
            row.size = row.size.max(line.size);
        }
        // Rows that still lie on each other are pieces of one formula too:
        // the big brackets of a binomial come line by line. Two lines of
        // text set close share less than half their height.
        let lies_on = |a: &Row, b: &Row| {
            let prose = |row: &Row| {
                row.blocks
                    .iter()
                    .all(|&block| self.blocks[block].kind == Kind::Prose)
            };
            let both = prose(a) && prose(b);
            let (a, b) = (a.rect, b.rect);
            let shared = a.top.min(b.top) - a.bottom.max(b.bottom);
            both && a.left < b.right
                && b.left < a.right
                && shared >= 0.5 * (a.top - a.bottom).min(b.top - b.bottom)
        };
        let mut at = 1;
        while at < rows.len() {
            let from = at.saturating_sub(PIECES);
            match (from..at).find(|&other| lies_on(&rows[other], &rows[at])) {
                Some(other) => {
                    let row = rows.remove(at);
                    rows[other].lines.1 = row.lines.1;
                    rows[other].rect = union(rows[other].rect, row.rect);
                    rows[other].blocks.extend(row.blocks);
                    // The row grew: it may lie on others now.
                    at = other.max(1);
                }
                None => at += 1,
            }
        }
        for at in 1..rows.len() {
            let (above, below) = rows.split_at_mut(at);
            let (a, b) = (&mut above[at - 1], &mut below[0]);
            let (upper, lower) = (&self.lines[a.lines.1], &self.lines[b.lines.0]);
            let upright =
                |block: usize| !matches!(self.blocks[block].kind, Kind::Table | Kind::Sideways);
            let follows =
                b.lines.0 == a.lines.1 + 1 && upper.block == lower.block && upright(upper.block);
            let (a, b) = (&mut a.rect, &mut b.rect);
            let height = (a.top - a.bottom).min(b.top - b.bottom);
            // Two lines of one block meet, and so do two rows of any
            // blocks that would overlap.
            let stacked = follows && (a.bottom - b.top).abs() < 0.8 * height;
            let overlap = upright(upper.block)
                && upright(lower.block)
                && a.top > b.top
                && a.bottom < b.top
                && b.top - a.bottom < 0.8 * height
                && a.left < b.right
                && b.left < a.right;
            if stacked || overlap {
                let middle = (a.bottom + b.top) / 2.;
                (a.bottom, b.top) = (middle, middle);
            }
        }
        rows.into_iter().map(|row| row.rect).collect()
    }

    /// The characters of `range` as text. A split word's hyphen stays
    /// U+0002 until the lines are joined. TeX sets an accent before its
    /// letter or after it; Unicode wants it after.
    fn plain(&self, range: Range<usize>) -> String {
        let is_accent = |ch: char| matches!(ch, '\u{302}' | '\u{303}' | '\u{338}' | '\u{20d7}');
        let chars = &self.chars[range];
        let mut text = String::with_capacity(chars.len());
        let mut waiting: Option<char> = None;
        for (at, char) in chars.iter().enumerate() {
            let over = |other: Option<&TextChar>| {
                let (Some(accent), Some(letter)) = (char.rect, other.and_then(|other| other.rect))
                else {
                    return false;
                };
                let middle = (accent.left + accent.right) / 2.;
                middle >= letter.left && middle <= letter.right
            };
            if is_accent(char.ch)
                && over(chars.get(at + 1))
                && !over(at.checked_sub(1).and_then(|before| chars.get(before)))
            {
                waiting = Some(char.ch);
                continue;
            }
            text.push(char.ch);
            text.extend(waiting.take());
        }
        text
    }

    /// The text of the lines `run` of one block.
    fn run_text(
        &self,
        block: &Block,
        run: &[(usize, Range<usize>)],
        count: &dyn Fn(&str) -> u32,
    ) -> String {
        let mut text = String::new();
        match block.kind {
            Kind::Prose | Kind::Sideways => {
                for (at, (_, part)) in run.iter().enumerate() {
                    let next = self.plain(part.clone());
                    match at
                        .checked_sub(1)
                        .map(|before| self.lines[run[before].0].end)
                    {
                        None => text = next,
                        Some(End::Wrap) => join(&mut text, &next, count),
                        Some(end) => {
                            close(&mut text);
                            text.push_str(if end == End::Break { "\n" } else { "\n\n" });
                            text.push_str(next.trim_start());
                        }
                    }
                }
            }
            Kind::Code { pitch, .. } => {
                let mut lines: Vec<(usize, String)> = Vec::new();
                for (at, (line, part)) in run.iter().enumerate() {
                    let line = &self.lines[*line];
                    // A drag that starts at a line's first letter keeps the
                    // line's indentation, so the lines stay in step.
                    let lead = &self.chars[line.range.start..part.start];
                    let mut text = if lead.iter().all(|char| *char == SPACE) {
                        " ".repeat(lead.len())
                    } else {
                        String::new()
                    };
                    text.push_str(&self.plain(part.clone()));
                    // A blank line of the listing is a wider step.
                    let blank = at.checked_sub(1).map_or(0, |before| {
                        let step = self.lines[run[before].0].baseline - line.baseline;
                        ((step / pitch).round() as usize).saturating_sub(1)
                    });
                    lines.push((blank, text.trim_end().to_string()));
                }
                let indent = lines
                    .iter()
                    .filter(|(_, line)| !line.is_empty())
                    .map(|(_, line)| line.len() - line.trim_start().len())
                    .min()
                    .unwrap_or(0);
                for (at, (blank, line)) in lines.iter().enumerate() {
                    if at > 0 {
                        text.push_str(&"\n".repeat(blank + 1));
                    }
                    text.push_str(line.get(indent..).unwrap_or(""));
                }
            }
            Kind::Table => {
                let cell = |at: usize| &self.lines[run[at].0];
                let first = (0..run.len()).map(|at| cell(at).column).min().unwrap_or(0);
                for (at, (_, part)) in run.iter().enumerate() {
                    let here = cell(at);
                    match at.checked_sub(1).map(cell) {
                        Some(before) if before.row == here.row => {
                            text.push_str(&"\t".repeat((here.column - before.column).max(1)));
                        }
                        before => {
                            if before.is_some() {
                                text.push('\n');
                            }
                            text.push_str(&"\t".repeat(here.column - first));
                        }
                    }
                    text.push_str(self.plain(part.clone()).trim());
                }
            }
        }
        text
    }

    /// The text of `ranges` as a person would type it, with this page's own
    /// words deciding its hyphens. See [`text`].
    pub fn text(&self, ranges: &[Range<usize>]) -> String {
        text(&[(self, ranges)], &|word| self.count(word))
    }

    /// How many of the characters at `indexes` are letters of words of
    /// text: two or more upright letters in a row that are not the name of
    /// an operator, as "sin" and "max" are, or three or more in the text's
    /// italic, where two may be a product of variables.
    fn word_letters(&self, indexes: &[usize]) -> usize {
        let letter = |at: usize| {
            let text = matches!(
                self.glyphs[at].font,
                Font::Roman | Font::Bold | Font::Italic | Font::Sans | Font::Typewriter
            );
            text && self.chars[at].ch.is_alphabetic()
        };
        let is_word = |word: &[usize]| {
            let text: String = word.iter().map(|&at| self.chars[at].ch).collect();
            let least = match self.glyphs[word[0]].font {
                Font::Italic => 3,
                _ => 2,
            };
            word.len() >= least && !formula::is_operator(&text)
        };
        indexes
            .chunk_by(|&a, &b| {
                a + 1 == b && letter(a) && letter(b) && self.glyphs[a].font == self.glyphs[b].font
            })
            .filter(|word| letter(word[0]) && is_word(word))
            .map(|word| word.len())
            .sum()
    }

    /// The LaTeX of the formula that `ranges` select, between "$$" when the
    /// formula stands on lines of its own and between "$" when it is part
    /// of a line. `None` when the characters cannot be read as a formula
    /// with confidence; see [`crate::formula`].
    ///
    /// The numerator of a fraction and the limits of a sum are lines of
    /// their own, before or after the line they belong to. A drag along
    /// that line may not reach them, and it may reach the lines that the
    /// reading order has between them and the line. So the formula is what
    /// the selection holds on the rows the drag starts and ends on, and
    /// what the formula's structure ties to that from around it.
    pub fn latex(&self, ranges: &[Range<usize>]) -> Option<String> {
        let printed = |at: usize| self.chars[at].rect.is_some();
        let parts: Vec<(usize, Range<usize>)> = self
            .parts(ranges)
            .into_iter()
            .filter(|(_, part)| part.end <= self.upright && part.clone().any(printed))
            .collect();
        let (first, last) = (parts.first()?, parts.last()?);
        let first_size = self.lines[first.0].size.max(self.lines[last.0].size);
        // The rows the selection paints where it starts and where it ends:
        // a row holds the pieces of a formula that the drag reached.
        let rows = self.rects(ranges);
        let row_of = |(line, part): &(usize, Range<usize>)| {
            let rect = self.lines[*line].rect;
            let char = part.clone().find_map(|at| self.chars[at].rect)?;
            let (x, y) = ((char.left + char.right) / 2., (rect.bottom + rect.top) / 2.);
            let row = rows
                .iter()
                .find(|row| x >= row.left && x <= row.right && y >= row.bottom && y <= row.top);
            Some(row.map_or(rect, |row| union(*row, rect)))
        };
        let (top, bottom) = (row_of(first)?, row_of(last)?);
        let (mut low, mut high) = (top.bottom.min(bottom.bottom), top.top.max(bottom.top));
        // A raised exponent is a line of its own that reaches out of the
        // row it lies on. A line of text has room between it and the row.
        let mut grew = true;
        while std::mem::take(&mut grew) {
            for (line, _) in &parts {
                let line = &self.lines[*line];
                let rect = line.rect;
                let touches = rect.bottom < high + 0.15 * line.size
                    && rect.top > low - 0.15 * line.size
                    && line.size < 0.85 * first_size;
                if touches && (rect.bottom < low || rect.top > high) {
                    (low, high) = (low.min(rect.bottom), high.max(rect.top));
                    grew = true;
                }
            }
        }
        let on_rows = |line: &Line, low: f32, high: f32| {
            let shared = line.rect.top.min(high) - line.rect.bottom.max(low);
            shared >= 0.5 * (line.rect.top - line.rect.bottom)
        };
        let mut picked = vec![false; self.upright];
        for (line, part) in &parts {
            if on_rows(&self.lines[*line], low, high) {
                picked[part.clone()].fill(true);
            }
        }
        // On lines of its own: nothing else is printed on them but the
        // number of the equation, or a little more of the formula when the
        // drag ends short of its end. A line of text has words on it, and
        // a drag over less than most of the lines means that part of them.
        // The pieces count together: the bracket and the letter after a
        // fraction are a line of two characters, and a drag that ends
        // between them holds half of it. A word that the drag starts or
        // ends in, as "softmax" is, is not a word of a sentence.
        let (mut held, mut rest) = (0, Vec::new());
        for (line, part) in &parts {
            if !on_rows(&self.lines[*line], low, high) {
                continue;
            }
            let joins = |a: usize, b: usize| {
                self.chars[a].ch.is_alphabetic()
                    && self.chars[b].ch.is_alphabetic()
                    && self.glyphs[a].font == self.glyphs[b].font
            };
            let cut = |at: usize| {
                if at < part.start {
                    (at..part.start).all(|at| joins(at, at + 1))
                } else {
                    (part.end..=at).all(|at| joins(at - 1, at))
                }
            };
            let outside: Vec<usize> = self.lines[*line]
                .range
                .clone()
                .filter(|&at| !part.contains(&at) && printed(at))
                .collect();
            let text: String = outside.iter().map(|&at| self.chars[at].ch).collect();
            held += part.clone().filter(|&at| printed(at)).count();
            if !formula::is_number(&text) {
                held += outside.iter().filter(|&&at| cut(at)).count();
                rest.extend(outside.into_iter().filter(|&at| !cut(at)));
            }
        }
        let displayed = self.word_letters(&rest) == 0 && 2 * held >= 3 * rest.len();
        // Nearly all words: a sentence, not a formula. A formula may name
        // its functions in words, as "softmax" is. A sentence stays one
        // when the formula at its end comes to it from its row.
        let words = |picked: &[bool]| {
            let held: Vec<usize> = (0..self.upright)
                .filter(|&at| picked[at] && printed(at))
                .collect();
            5 * self.word_letters(&held) > 4 * held.len()
        };
        if words(&picked) {
            return None;
        }
        let extent = |picked: &[bool]| {
            (0..self.upright)
                .filter(|&at| picked[at])
                .filter_map(|at| self.chars[at].rect)
                .reduce(union)
        };
        if displayed {
            // A displayed formula is all that is printed on its rows,
            // wherever the reading order has its pieces: a drag that ends
            // between two of them selects only the first. A piece is on
            // the rows and at most a wide space from the others. The
            // lines of a paragraph in the next column are not pieces.
            let em = self.lines[first.0].size.max(self.lines[last.0].size);
            let seeds: Vec<usize> = parts.iter().map(|(line, _)| *line).collect();
            let mut whole = vec![false; self.lines.len()];
            let mut grew = true;
            while std::mem::take(&mut grew) {
                let ends = extent(&picked)?;
                // An integral sign is taller than its line, and its
                // limits are beside its ends.
                (low, high) = (low.min(ends.bottom), high.max(ends.top));
                for (at, line) in self.lines[..self.upright_lines()].iter().enumerate() {
                    let rect = line.rect;
                    let shared = rect.top.min(high) - rect.bottom.max(low);
                    let gap = (rect.left - ends.right).max(ends.left - rect.right);
                    let seed = seeds.contains(&at) && on_rows(line, low, high);
                    let block = &self.blocks[line.block];
                    // A line of a paragraph starts where the paragraph
                    // does. A piece that the layout took into the
                    // paragraph before it starts further in.
                    let paragraph = block.lines.len() > 2
                        && block.rect.right - block.rect.left > 8. * em
                        && rect.left - block.rect.left < 2. * em;
                    let piece = !paragraph
                        && gap < 1.1 * em
                        && (shared >= 0.5 * (rect.top - rect.bottom) || shared > 0.1 * line.size);
                    if !whole[at] && (seed || piece) {
                        whole[at] = true;
                        picked[line.range.clone()].fill(true);
                        (low, high) = (low.min(rect.bottom), high.max(rect.top));
                        grew = true;
                    }
                }
            }
        }
        if displayed && words(&picked) {
            return None;
        }
        let pair = |at: usize| (self.chars[at], self.glyphs[at]);
        let chars: Vec<(TextChar, Glyph)> = (0..self.upright)
            .filter(|&at| picked[at])
            .map(pair)
            .collect();
        let bounds = extent(&picked)?;
        // The room around the selection that the rest of its formula is
        // in: a nested fraction is a few lines high.
        let em = chars.iter().map(|(_, glyph)| glyph.size).fold(0., f32::max);
        let room = Rect {
            left: bounds.left - em,
            bottom: bounds.bottom - 4. * em,
            right: bounds.right + em,
            top: bounds.top + 4. * em,
        };
        let inside = |rect: Rect| {
            let (x, y) = ((rect.left + rect.right) / 2., (rect.bottom + rect.top) / 2.);
            x >= room.left && x <= room.right && y >= room.bottom && y <= room.top
        };
        let around: Vec<(TextChar, Glyph)> = (0..self.upright)
            .filter(|&at| !picked[at])
            // An accent may have no width, and so no box.
            .filter(|&at| {
                self.chars[at]
                    .rect
                    .or(self.glyphs[at].ink)
                    .is_some_and(inside)
            })
            .map(pair)
            .collect();
        let rules: Vec<Rect> = self
            .rules
            .iter()
            .copied()
            .filter(|rule| inside(*rule))
            .collect();
        let tex = formula::latex(&chars, &around, &rules, displayed)?;
        Some(if displayed {
            format!("$${tex}$$")
        } else {
            format!("${tex}$")
        })
    }
}

/// The text of the selected `ranges` of some pages, in their order, as a
/// person would type it. The lines of a paragraph are one line, with a
/// blank line between paragraphs; a word that a line end splits is whole
/// again, and a sentence goes on over a column or page break. Lines that
/// end early stay lines. Code keeps its indentation and blank lines. The
/// cells of a table row have tabs between them. `count` says how often a
/// word stands in the document (see [`Layout::count`]), which decides
/// whether a hyphen at a line end belongs to the word, as in "high-level".
pub fn text(parts: &[(&Layout, &[Range<usize>])], count: &dyn Fn(&str) -> u32) -> String {
    let mut text = String::new();
    let mut last: Option<(&Layout, usize)> = None;
    // The room that the last line and the pieces of a formula beside it
    // take on the page.
    let mut row: Option<Rect> = None;
    for &(layout, ranges) in parts {
        let lines = layout.parts(ranges);
        let mut at = 0;
        while at < lines.len() {
            let block = &layout.blocks[layout.lines[lines[at].0].block];
            let run = lines[at..]
                .iter()
                .take_while(|(line, _)| block.lines.contains(line))
                .count();
            let run = &lines[at..at + run];
            let next = layout.run_text(block, run, count);
            let (first, end) = (&layout.lines[run[0].0], &layout.lines[run[run.len() - 1].0]);
            let piece = last
                .zip(row)
                .filter(|((before, line), row)| {
                    std::ptr::eq(*before, layout)
                        && block.kind == Kind::Prose
                        && before.blocks[before.lines[*line].block].kind == Kind::Prose
                        && is_beside(*row, block.rect, first.size)
                })
                .map(|(_, row)| union(row, block.rect));
            match last.map(|(before, line)| before.between(line, layout, run[0].0)) {
                None => text = next,
                Some(_) if piece.is_some() => join(&mut text, &next, count),
                Some(End::Wrap) => join(&mut text, &next, count),
                Some(_) => {
                    close(&mut text);
                    text.push_str("\n\n");
                    text.push_str(&next);
                }
            }
            row = Some(piece.unwrap_or(end.rect));
            last = Some((layout, run[run.len() - 1].0));
            at += run.len();
        }
    }
    close(&mut text);
    // A hyphen that splits a word anywhere else is a hyphen.
    let text = text.replace('\u{2}', "-");
    let mut whole = String::with_capacity(text.len());
    for ch in text.trim().chars() {
        match ch {
            '\u{fb00}' => whole.push_str("ff"),
            '\u{fb01}' => whole.push_str("fi"),
            '\u{fb02}' => whole.push_str("fl"),
            '\u{fb03}' => whole.push_str("ffi"),
            '\u{fb04}' => whole.push_str("ffl"),
            ch => whole.push(ch),
        }
    }
    whole.nfc().collect()
}

/// Whether a block with the box `piece` is a piece of the formula in `row`:
/// what stands right of it at its height, as a fraction does after "=", or
/// one small line close over or under it, as the limits of a sum are. PDFium
/// gives these one after the other, and each is a block of its own. `em` is
/// the font size.
fn is_beside(row: Rect, piece: Rect, em: f32) -> bool {
    let apart = (row.bottom - piece.top).max(piece.bottom - row.top);
    let height = piece.top - piece.bottom;
    let right_of = piece.left >= row.right - 0.5 * em
        && piece.left - row.right <= 3. * em
        && apart < 0.
        && height <= 3.2 * em;
    let limit = piece.left >= row.left - em
        && piece.right <= row.right + em
        && piece.right - piece.left <= 6. * em
        && apart < 0.6 * em
        && height <= 1.5 * em;
    right_of || limit
}

/// Ends `text` where its line ends: without spaces, and with the hyphen of
/// a split word as a hyphen.
fn close(text: &mut String) {
    text.truncate(text.trim_end().len());
    if text.ends_with('\u{2}') {
        text.pop();
        text.push('-');
    }
}

/// Adds the line `next` to the paragraph `text`: after a space, or straight
/// after a word that the line end split, with or without its hyphen.
fn join(text: &mut String, next: &str, count: &dyn Fn(&str) -> u32) {
    let next = next.trim_start();
    text.truncate(text.trim_end().len());
    if text.ends_with('\u{2}') {
        text.pop();
        let first: String = {
            let letters = text
                .chars()
                .rev()
                .take_while(|ch| ch.is_alphabetic())
                .count();
            let start = text
                .char_indices()
                .rev()
                .nth(letters.wrapping_sub(1))
                .map_or(text.len(), |(at, _)| at);
            if letters == 0 {
                String::new()
            } else {
                text[start..].to_string()
            }
        };
        let second: String = next.chars().take_while(|ch| ch.is_alphabetic()).collect();
        let whole = next.chars().next().is_some_and(char::is_lowercase)
            && !first.is_empty()
            && !keeps_hyphen(&first, &second, count);
        if !whole {
            text.push('-');
        }
    } else if !text.is_empty() && !next.is_empty() {
        text.push(' ');
    }
    text.push_str(next);
}

/// Whether the hyphen between `first` at a line's end and `second` at the
/// next line's start belongs to the word, as in "high-" and "level", or
/// only splits it, as in "learn-" and "ing". The document says, where it
/// has the word elsewhere; else the halves do.
fn keeps_hyphen(first: &str, second: &str, count: &dyn Fn(&str) -> u32) -> bool {
    /// Halves that make a pair with nearly any word.
    const FIRST: [&str; 18] = [
        "non", "self", "well", "ill", "quasi", "single", "double", "one", "two", "three", "four",
        "five", "six", "eight", "nine", "first", "second", "third",
    ];
    const SECOND: [&str; 22] = [
        "based",
        "order",
        "dimensional",
        "dependent",
        "independent",
        "specific",
        "defined",
        "driven",
        "aware",
        "related",
        "valued",
        "oriented",
        "invariant",
        "level",
        "term",
        "range",
        "scale",
        "free",
        "friendly",
        "grained",
        "tuning",
        "tuned",
    ];
    /// Words that start a longer word more often than a pair.
    const PREFIX: [&str; 4] = ["under", "over", "after", "with"];
    let (a, b) = (first.to_lowercase(), second.to_lowercase());
    let (solid, pair) = (count(&format!("{a}{b}")), count(&format!("{a}-{b}")));
    if solid > 0 || pair > 0 {
        return pair > solid;
    }
    // "DNA-" and "3D-" are not the start of a longer word.
    if !first.chars().next_back().is_some_and(char::is_lowercase) {
        return true;
    }
    let letters = |word: &str| word.chars().count();
    if (FIRST.contains(&a.as_str()) && letters(&b) >= 4)
        || (SECOND.contains(&b.as_str()) && letters(&a) >= 3)
    {
        return true;
    }
    // Both halves are words of the document. Short ones are that by
    // chance, as in "data-" and "base", unless one is known as a half.
    let half = count(&format!("{a}-")) > 0 || count(&format!("-{b}")) > 0;
    letters(&a) >= 3
        && letters(&b) >= 4
        && !PREFIX.contains(&a.as_str())
        && letters(&a) + letters(&b) >= if half { 9 } else { 13 }
        && count(&a) + count(&format!("{a}-")) > 0
        && count(&b) + count(&format!("-{b}")) > 0
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    /// A page as PDFium gives it: letters with boxes, a space without a box
    /// between two words, and a line break without boxes after each line.
    #[derive(Default)]
    struct Page {
        chars: Vec<TextChar>,
        glyphs: Vec<Glyph>,
    }

    /// How wide the letters of a test page are, in em.
    #[derive(Clone, Copy)]
    enum Font {
        /// Half an em, and a quarter for "i", "l", ".", and ",".
        Roman,
        /// Half an em for every letter and for a space.
        Typewriter,
    }

    impl Page {
        fn glyph(&mut self, ch: char, left: f32, width: f32, glyph: Glyph) {
            self.chars.push(TextChar {
                ch,
                rect: Some(Rect {
                    left,
                    right: left + width,
                    bottom: glyph.baseline - 0.2 * glyph.size,
                    top: glyph.baseline + 0.7 * glyph.size,
                }),
            });
            self.glyphs.push(glyph);
        }

        fn made_up(&mut self, text: &str) {
            for ch in text.chars() {
                self.chars.push(TextChar { ch, rect: None });
                self.glyphs.push(Glyph::default());
            }
        }

        /// Sets `text` from `left` on `baseline` and gives where it ends.
        /// The line goes on until [`Page::end`].
        fn set(&mut self, left: f32, baseline: f32, size: f32, font: Font, text: &str) -> f32 {
            let glyph = Glyph {
                size,
                baseline,
                ..Glyph::default()
            };
            let mut at = left;
            let mut space = false;
            for ch in text.chars() {
                let width = match (font, ch) {
                    (Font::Roman, 'i' | 'l' | '.' | ',' | ' ') => 0.25 * size,
                    _ => 0.5 * size,
                };
                if ch == ' ' {
                    space = true;
                } else {
                    if std::mem::take(&mut space) {
                        self.made_up(" ");
                    }
                    self.glyph(ch, at, width, glyph);
                }
                at += width;
            }
            at
        }

        fn end(&mut self) {
            self.made_up("\r\n");
        }

        /// A line of 10 pt text.
        fn line(mut self, left: f32, baseline: f32, text: &str) -> Self {
            self.set(left, baseline, 10., Font::Roman, text);
            self.end();
            self
        }

        /// A line of 10 pt text that fills the room from `left` to `right`,
        /// as a justified line does: the spaces take what is left over.
        fn full(mut self, left: f32, right: f32, baseline: f32, text: &str) -> Self {
            let words: Vec<&str> = text.split(' ').collect();
            let natural = |word: &str| {
                let narrow = word.chars().filter(|ch| "il.,".contains(*ch)).count();
                5. * (word.chars().count() - narrow) as f32 + 2.5 * narrow as f32
            };
            let letters: f32 = words.iter().map(|word| natural(word)).sum();
            let space = (right - left - letters) / (words.len() - 1) as f32;
            let mut at = left;
            for (index, word) in words.iter().enumerate() {
                if index > 0 {
                    self.made_up(" ");
                }
                at = self.set(at, baseline, 10., Font::Roman, word) + space;
            }
            self.end();
            self
        }

        fn layout(&self) -> Layout {
            Layout::new(&self.chars, &self.glyphs)
        }
    }

    /// The whole page as a copy gives it.
    fn copy(layout: &Layout) -> String {
        layout.text(&[0..layout.text_end()])
    }

    /// The index of the first character of `word` in the layout.
    fn find(layout: &Layout, word: &str) -> usize {
        crate::text::find(layout, word)[0].start
    }

    /// Two columns of three full lines each, the left from x 50 to 250 and
    /// the right from x 270 to 470, as LaTeX writes them: all of the left
    /// one first.
    fn two_columns() -> Layout {
        Page::default()
            .full(50., 250., 700., "alpha beta gamma delta epsilon zeta one")
            .full(50., 250., 688., "eta theta iota kappa lambda mu nu two")
            .full(50., 250., 676., "xi omicron pi rho sigma tau three")
            .full(270., 470., 700., "north east south west up down four")
            .full(270., 470., 688., "spring summer autumn winter day five")
            .full(270., 470., 676., "red green blue yellow black gray six")
            .layout()
    }

    #[test]
    fn a_drag_into_the_gutter_stays_in_its_column() {
        let layout = two_columns();
        let anchor = layout.caret_at(51., 703., None).expect("text");
        assert_eq!(anchor, find(&layout, "alpha"));
        // x 265 is 15 pt from the left column and 5 pt from the right one,
        // beside the last line.
        let focus = layout.caret_at(265., 679., Some(anchor)).expect("text");
        assert_eq!(
            layout.text(&layout.select(anchor, focus)),
            "alpha beta gamma delta epsilon zeta one eta theta iota kappa lambda mu nu two \
             xi omicron pi rho sigma tau three"
        );
        // The same point without a drag is a click on the nearest text.
        let click = layout.caret_at(265., 679., None).expect("text");
        assert_eq!(click, find(&layout, "red"));
        // The left margin selects from the start of the line beside it.
        let margin = layout.caret_at(20., 691., Some(focus)).expect("text");
        assert_eq!(margin, find(&layout, "eta theta"));
    }

    #[test]
    fn a_drag_onto_the_next_column_reaches_it() {
        let layout = two_columns();
        let anchor = layout.caret_at(51., 703., None).expect("text");
        // Inside the right column's second line, in the middle of "summer".
        let summer = find(&layout, "summer");
        let rect = layout[summer + 3].rect.expect("a letter");
        let focus = layout
            .caret_at(rect.left + 1., 691., Some(anchor))
            .expect("text");
        assert_eq!(focus, summer + 3);
        let text = layout.text(&layout.select(anchor, focus));
        assert!(text.starts_with("alpha beta"), "{text}");
        assert!(
            text.ends_with("three north east south west up down four spring sum"),
            "{text}"
        );
    }

    #[test]
    fn a_paragraph_copies_as_one_line_with_its_split_words_whole() {
        let layout = Page::default()
            .full(50., 250., 700., "We train very deep residual net\u{2}")
            .full(50., 250., 688., "works with a new kind of high\u{2}")
            .full(50., 250., 676., "level design that we find to be")
            .line(50., 664., "simple.")
            // The next paragraph starts with an indented line.
            .full(60., 250., 652., "Our networks are very easy to")
            .line(50., 640., "optimize.")
            .layout();
        // "networks" stands on the page, so "net-works" is one word. No
        // "highlevel" does, and "level" makes pairs: the hyphen stays.
        assert_eq!(
            copy(&layout),
            "We train very deep residual networks with a new kind of high-level design that \
             we find to be simple.\n\nOur networks are very easy to optimize."
        );
        // A triple click still selects the printed line.
        let line = layout.line_at(find(&layout, "works"));
        assert_eq!(layout.text(&[line]), "works with a new kind of high-");
    }

    #[test]
    fn lines_that_end_early_stay_lines() {
        // A list under a paragraph, in its column: the margin is where the
        // paragraph's lines end, so the longest item is short too.
        let layout = Page::default()
            .full(50., 250., 700., "The steps of the method are all of")
            .full(50., 250., 688., "these three, in just this order")
            .line(50., 676., "and no other.")
            .line(50., 652., "read the page")
            .line(50., 640., "find the lines and blocks")
            .line(50., 628., "copy")
            .layout();
        assert_eq!(
            copy(&layout),
            "The steps of the method are all of these three, in just this order and no \
             other.\n\n\
             read the page\nfind the lines and blocks\ncopy"
        );
    }

    #[test]
    fn a_wide_caption_and_a_hanging_hyphen_leave_the_column_its_margin() {
        // The caption starts at the column's left edge and ends far to the
        // right of it, and the hyphen of the paragraph's first line hangs
        // 2 pt past the column's margin.
        let layout = Page::default()
            .full(
                50.,
                500.,
                760.,
                "Figure 1. A caption that is as wide as the two columns of the page are together,",
            )
            .full(
                50.,
                500.,
                748.,
                "with three lines that end at its own right edge, far from the margin of the left",
            )
            .full(
                50.,
                500.,
                736.,
                "column, and one more line than the paragraph under it has at that margin, so",
            )
            .line(50., 724., "it is longer.")
            .full(50., 252., 700., "Counting in this way gives num\u{2}")
            .full(50., 250., 688., "bers that are far too large and")
            .full(50., 250., 676., "so we count in another way in")
            .line(50., 664., "this work.")
            .layout();
        let text = copy(&layout);
        assert!(
            text.ends_with(
                "it is longer.\n\nCounting in this way gives numbers that are far too large \
                 and so we count in another way in this work."
            ),
            "{text}"
        );
    }

    #[test]
    fn the_text_under_a_numbered_equation_starts_anew() {
        let mut page = Page::default()
            .full(50., 250., 700., "The sum of the two parts is then")
            .line(50., 688., "given as");
        page.set(120., 664., 10., Font::Roman, "a = b + c");
        page.made_up(" ");
        page.set(235., 664., 10., Font::Roman, "(1)");
        page.end();
        let layout = page
            .full(50., 250., 640., "where a is the sum, and b and c")
            .line(50., 628., "are its parts.")
            .layout();
        assert_eq!(
            copy(&layout),
            "The sum of the two parts is then given as\n\na = b + c (1)\n\n\
             where a is the sum, and b and c are its parts."
        );
    }

    #[test]
    fn two_listings_side_by_side_are_read_one_after_the_other() {
        // PDFium gives each printed line across both listings, with one
        // space for the gap. The left listing has a blank line.
        let mut page = Page::default();
        for (baseline, left, right) in [
            (700., "def one(a):", Some("def two(b):")),
            (688., "    if a:", Some("    return [b,")),
            (676., "        return 1", Some("            b]")),
            (652., "    return 0", None),
        ] {
            let indent = |text: &str| 5. * (text.len() - text.trim_start().len()) as f32;
            page.set(
                50. + indent(left),
                baseline,
                10.,
                Font::Typewriter,
                left.trim_start(),
            );
            if let Some(right) = right {
                page.made_up(" ");
                page.set(
                    300. + indent(right),
                    baseline,
                    10.,
                    Font::Typewriter,
                    right.trim_start(),
                );
            }
            page.end();
        }
        let layout = page.layout();
        assert_eq!(
            copy(&layout),
            "def one(a):\n    if a:\n        return 1\n\n    return 0\n\n\
             def two(b):\n    return [b,\n            b]"
        );
        // A drag down the left listing has none of the right one, and a
        // drag that starts inside it keeps the lines in step.
        let anchor = layout.caret_at(71., 691., None).expect("text");
        let focus = layout.caret_at(200., 655., Some(anchor)).expect("text");
        assert_eq!(
            layout.text(&layout.select(anchor, focus)),
            "if a:\n    return 1\n\nreturn 0"
        );
    }

    /// Three rows of a table with three columns; the second row has no
    /// first cell.
    fn table() -> Layout {
        let mut page = Page::default();
        for (baseline, cells) in [
            (700., [Some("System"), Some("Dev"), Some("Test")]),
            (688., [None, Some("392k"), Some("9k")]),
            (676., [Some("Our net"), Some("84.6"), Some("86.7")]),
        ] {
            for (cell, left) in cells.into_iter().zip([50., 150., 220.]) {
                if let Some(cell) = cell {
                    page.set(left, baseline, 10., Font::Roman, cell);
                    page.made_up(" ");
                }
            }
            page.end();
        }
        page.layout()
    }

    #[test]
    fn a_table_copies_with_a_tab_between_its_cells() {
        assert_eq!(
            copy(&table()),
            "System\tDev\tTest\n\t392k\t9k\nOur net\t84.6\t86.7"
        );
    }

    #[test]
    fn a_drag_down_a_column_selects_its_cells() {
        let layout = table();
        // From the middle of "Dev" to the middle of "84.6".
        let anchor = layout.caret_at(157., 703., None).expect("text");
        let focus = layout.caret_at(160., 679., Some(anchor)).expect("text");
        let column = layout.select(anchor, focus);
        assert_eq!(layout.text(&column), "Dev\n392k\n84.6");
        // A drag into another column selects the rows between, as text.
        let focus = layout.caret_at(232., 679., Some(anchor)).expect("text");
        assert_eq!(
            layout.text(&layout.select(anchor, focus)),
            "ev\tTest\n\t392k\t9k\nOur net\t84.6\t86."
        );
    }

    #[test]
    fn raised_and_lowered_characters_stay_on_their_line() {
        // "g", a raised "2" and a lowered "t" over each other, then the
        // rest of the line. PDFium breaks the line at each of them.
        let mut page = Page::default();
        let end = page.set(50., 700., 10., Font::Roman, "v = g");
        page.end();
        let small = |baseline: f32| Glyph {
            size: 7.,
            baseline,
            ..Glyph::default()
        };
        page.glyph('2', end, 3.5, small(703.6));
        page.end();
        page.glyph('t', end, 3.5, small(697.6));
        page.end();
        page.set(end + 7., 700., 10., Font::Roman, "(update)");
        page.end();
        let layout = page.line(50., 688., "w = h").layout();
        assert_eq!(layout.text(&[layout.line_at(0)]), "v = g2t (update)");
    }

    #[test]
    fn the_pieces_of_a_formula_are_one_line_and_one_rectangle() {
        // "x =", a fraction (two short lines over each other), and "+ 1".
        let layout = Page::default()
            .line(50., 700., "x =")
            .line(72., 706., "a b")
            .line(72., 694., "c d")
            .line(92., 700., "+ y")
            .layout();
        assert_eq!(copy(&layout), "x = a b c d + y");
        let rects = layout.rects(&[0..layout.len()]);
        assert_eq!(rects.len(), 1, "{rects:?}");
        assert_eq!((rects[0].left, rects[0].right), (50., 104.5));
        assert_eq!((rects[0].bottom, rects[0].top), (692., 713.));
    }

    #[test]
    fn a_fraction_whose_numerator_comes_first_is_one_rectangle() {
        // The numerator, then "x =" with the denominator in its block, a
        // small limit under the sum sign, and what follows the sum.
        let mut page = Page::default()
            .line(72., 706., "a b")
            .line(50., 700., "x =")
            .line(72., 694., "c d");
        page.set(128., 690., 7., Font::Roman, "n");
        page.end();
        let layout = page.line(132., 700., "y").line(92., 700., "+ sum").layout();
        let rects = layout.rects(&[0..layout.len()]);
        assert_eq!(rects.len(), 1, "{rects:?}");
        assert_eq!((rects[0].left, rects[0].right), (50., 137.));
        // A denominator in the block of its fraction's line, 7 pt under it.
        let layout = Page::default()
            .line(50., 700., "x = a b +")
            .line(70., 693., "c d")
            .layout();
        let rects = layout.rects(&[0..layout.len()]);
        assert_eq!(rects.len(), 1, "{rects:?}");
        assert_eq!((rects[0].bottom, rects[0].top), (691., 707.));
        // Two lines of a paragraph, 12 pt apart, stay two rectangles, and a
        // small limit 5 pt under them is not theirs.
        let mut page =
            Page::default()
                .line(50., 700., "one two three")
                .line(50., 688., "four five six");
        page.set(70., 676., 7., Font::Roman, "n");
        page.end();
        let layout = page.layout();
        assert_eq!(layout.rects(&[0..layout.len()]).len(), 3);
    }

    #[test]
    fn the_lines_of_a_selection_meet_without_a_gap_or_an_overlap() {
        // Boxes 9 pt high on lines 12 pt apart leave 3 pt of paper between
        // them; on lines 8 pt apart they overlap by 1 pt.
        for step in [12., 8.] {
            let layout = Page::default()
                .full(50., 250., 700., "alpha beta gamma delta epsilon zeta one")
                .full(
                    50.,
                    250.,
                    700. - step,
                    "eta theta iota kappa lambda mu nu two",
                )
                .full(
                    50.,
                    250.,
                    700. - 2. * step,
                    "xi omicron pi rho sigma tau three",
                )
                .layout();
            let rects = layout.rects(&[find(&layout, "gamma")..find(&layout, "sigma")]);
            assert_eq!(rects.len(), 3);
            assert_eq!(rects[0].bottom, rects[1].top, "step {step}");
            assert_eq!(rects[1].bottom, rects[2].top, "step {step}");
            // The first line from "gamma" on, the last up to "sigma".
            assert!((rects[0].right - 250.).abs() < 0.01);
            assert!(rects[0].left > 50. && rects[2].right < 250.);
            assert!((rects[1].left - 50.).abs() < 0.01 && (rects[1].right - 250.).abs() < 0.01);
        }
    }

    #[test]
    fn turned_text_in_the_margin_is_out_of_the_way() {
        // The stamp arXiv prints up the left margin: one letter over the
        // other at x 15 to 35, beside the text.
        let mut page = Page::default()
            .full(50., 250., 700., "alpha beta gamma delta epsilon zeta one")
            .full(50., 250., 688., "eta theta iota kappa lambda mu nu two");
        for (at, ch) in "arXiv".chars().enumerate() {
            page.chars.push(TextChar {
                ch,
                rect: Some(Rect {
                    left: 15.,
                    right: 35.,
                    bottom: 680. + 10. * at as f32,
                    top: 690. + 10. * at as f32,
                }),
            });
            page.glyphs.push(Glyph {
                size: 0.,
                baseline: 680.,
                sideways: true,
                ..Glyph::default()
            });
        }
        let layout = page.layout();
        assert_eq!(
            copy(&layout),
            "alpha beta gamma delta epsilon zeta one eta theta iota kappa lambda mu nu two"
        );
        // A drag that starts between the stamp and the text, nearer the
        // stamp, starts in the text.
        let anchor = layout.caret_at(40., 703., None).expect("text");
        assert_eq!(anchor, find(&layout, "alpha"));
        // And one that crosses the stamp does not select it.
        let focus = layout.caret_at(25., 691., Some(anchor)).expect("text");
        assert_eq!(focus, find(&layout, "eta theta"));
        // A click on the stamp itself still selects in it.
        let stamp = layout.char_at(25., 695.).expect("text");
        assert_eq!(layout[stamp].ch, 'r');
    }

    #[test]
    fn a_sentence_goes_on_over_the_page_break() {
        let first = Page::default()
            .full(50., 250., 700., "alpha beta gamma delta epsilon zeta one")
            .full(50., 250., 688., "eta theta iota kappa lambda mu nu two")
            .layout();
        let second = Page::default()
            .full(50., 250., 700., "xi omicron pi rho sigma tau three")
            .line(50., 688., "and four.")
            .layout();
        let all = |layout: &Layout| vec![0..layout.text_end()];
        let count = |_: &str| 0;
        assert_eq!(
            text(&[(&first, &all(&first)), (&second, &all(&second))], &count),
            "alpha beta gamma delta epsilon zeta one eta theta iota kappa lambda mu nu two \
             xi omicron pi rho sigma tau three and four."
        );
        // After a sentence's end, the next page starts a paragraph.
        assert_eq!(
            text(&[(&second, &all(&second)), (&first, &all(&first))], &count),
            "xi omicron pi rho sigma tau three and four.\n\n\
             alpha beta gamma delta epsilon zeta one eta theta iota kappa lambda mu nu two"
        );
    }

    #[test]
    fn the_document_decides_a_hyphen_at_a_line_end() {
        let none = |_: &str| 0;
        assert!(!keeps_hyphen("learn", "ing", &none));
        assert!(!keeps_hyphen("com", "prehensive", &none));
        assert!(keeps_hyphen("high", "level", &none), "a known second half");
        assert!(keeps_hyphen("non", "trivial", &none), "a known first half");
        assert!(keeps_hyphen("DNA", "based", &none));
        assert!(
            keeps_hyphen("3D", "printed", &none),
            "not the start of a word"
        );
        // The document has the word one way or the other.
        let solid = |word: &str| u32::from(word == "multilayer");
        assert!(!keeps_hyphen("multi", "layer", &solid));
        let pair = |word: &str| u32::from(word == "multi-layer");
        assert!(keeps_hyphen("multi", "layer", &pair));
        // Two long words of the document are a pair; two short ones are a
        // word by chance.
        let words = |word: &str| u32::from(["sequence", "aligned", "data", "base"].contains(&word));
        assert!(keeps_hyphen("sequence", "aligned", &words));
        assert!(!keeps_hyphen("data", "base", &words));
    }
}
