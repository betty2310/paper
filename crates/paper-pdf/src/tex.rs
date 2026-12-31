//! The symbols of TeX's math fonts. A PDF made by LaTeX often says nothing
//! about what the glyphs of Computer Modern's symbol, math italic, and
//! extension fonts mean, and PDFium then gives the glyph's code in the font
//! as if it were Unicode: "∑" reads as "X", a big bracket as U+0014, and a
//! minus as U+0000. The fonts' code tables are fixed (Knuth, The TeXbook,
//! appendix F), so the code tells the symbol.

use unicode_normalization::UnicodeNormalization;

use crate::layout::Font;

/// The kind of the font called `name`, as PDFium names it. TeX's fonts say
/// it in their names. For any other font, `fixed`, `bold`, and `italic`
/// are what the PDF says of it.
pub(crate) fn font(name: &str, fixed: bool, bold: bool, italic: bool) -> Font {
    let name = name
        .split_once('+')
        .map_or(name, |(_, name)| name)
        .to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    if starts(&[
        "cmex",
        "lmmathextension",
        "txex",
        "ntxex",
        "pxex",
        "tex-mathx",
        "esint",
        "mtex",
    ]) {
        Font::Extension
    } else if starts(&[
        "cmsy",
        "cmbsy",
        "lmmathsymbols",
        "txsy",
        "ntxsy",
        "pxsy",
        "mtsy",
        "tex-matha",
        "tex-mathb",
        "msam",
    ]) {
        Font::Symbols
    } else if starts(&["cmmib"]) {
        Font::BoldMathItalic
    } else if starts(&[
        "cmmi",
        "lmmathitalic",
        "txmi",
        "ntxmi",
        "pxmi",
        "mtmi",
        "rtxmi",
    ]) && !starts(&["txmia", "ntxmia"])
        || name.contains("mathmi")
    {
        Font::MathItalic
    } else if starts(&["msbm", "bbm", "bbold", "dsrom", "txmia", "ntxmia"]) {
        Font::Blackboard
    } else if starts(&["rsfs", "eusm", "mtms", "boondox"]) {
        Font::Script
    } else if starts(&["eufm", "eufb"]) {
        Font::Fraktur
    } else if starts(&["cmb"]) {
        Font::Bold
    } else if starts(&["cmti", "cmsl"]) {
        Font::Italic
    } else if starts(&["cmss"]) {
        Font::Sans
    } else if starts(&["cmtt"]) {
        Font::Typewriter
    } else if starts(&["cmr", "cmcsc"]) || name.contains("mathrm") {
        Font::Roman
    } else if fixed {
        Font::Typewriter
    } else if bold {
        Font::Bold
    } else if italic {
        Font::Italic
    } else {
        Font::Roman
    }
}

/// The plain letter or digit that `ch` is a styled form of, and its style:
/// Unicode has the alphabets of mathematics as characters of their own,
/// most of them from U+1D400 on, and newer fonts use these.
pub(crate) fn styled(ch: char) -> Option<(char, Font)> {
    use Font::*;
    // The alphabets in Unicode's order. Its script is what TeX calls
    // calligraphic, which is how the symbol font's capitals are written.
    const LETTERS: [Font; 13] = [
        Bold,
        MathItalic,
        BoldMathItalic,
        Symbols,
        Symbols,
        Fraktur,
        Blackboard,
        Fraktur,
        Sans,
        Sans,
        Sans,
        Sans,
        Typewriter,
    ];
    const GREEK: [Font; 5] = [Bold, MathItalic, BoldMathItalic, Sans, Sans];
    const DIGITS: [Font; 5] = [Bold, Blackboard, Sans, Sans, Typewriter];
    let font = match ch {
        // The letters that Unicode had before it had the alphabets.
        'ℂ' | 'ℍ' | 'ℕ' | 'ℙ' | 'ℚ' | 'ℝ' | 'ℤ' => Blackboard,
        'ℬ' | 'ℰ' | 'ℱ' | 'ℋ' | 'ℐ' | 'ℒ' | 'ℳ' | 'ℛ' | 'ℊ' | 'ℯ' | 'ℴ' => {
            Symbols
        }
        'ℭ' | 'ℌ' | 'ℑ' | 'ℜ' | 'ℨ' => Fraktur,
        'ℎ' => MathItalic,
        '\u{1d400}'..='\u{1d6a3}' => LETTERS[(ch as usize - 0x1d400) / 52],
        '\u{1d6a4}' | '\u{1d6a5}' => MathItalic,
        '\u{1d6a8}'..='\u{1d7c9}' => GREEK[(ch as usize - 0x1d6a8) / 58],
        '\u{1d7ce}'..='\u{1d7ff}' => DIGITS[(ch as usize - 0x1d7ce) / 10],
        _ => return None,
    };
    let mut plain = std::iter::once(ch).nfkc();
    match (plain.next(), plain.next()) {
        (Some(plain), None) => Some((plain, font)),
        _ => None,
    }
}

/// The code table of a TeX math font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codes {
    /// Math italic (cmmi, cmmib): Greek letters below the Latin ones.
    Italic,
    /// Symbols (cmsy, cmbsy): operators, relations, and arrows.
    Symbols,
    /// Extension (cmex): big brackets and operators, and nothing else.
    Extension,
}

/// The table of the font called `name`, as PDFium names it, with or without
/// the six letters of a subset ("ABCDEF+CMEX10"). Latin Modern has the same
/// tables under other names.
pub(crate) fn codes(name: &str) -> Option<Codes> {
    let name = name.split_once('+').map_or(name, |(_, name)| name);
    let starts = |prefixes: &[&str]| {
        prefixes.iter().any(|prefix| {
            name.get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        })
    };
    if starts(&["CMEX", "LMMathExtension"]) {
        Some(Codes::Extension)
    } else if starts(&["CMSY", "CMBSY", "LMMathSymbols"]) {
        Some(Codes::Symbols)
    } else if starts(&["CMMI", "LMMathItalic"]) {
        Some(Codes::Italic)
    } else {
        None
    }
}

/// Codes 0 to 127 of each table. A space stands for a code that is left as
/// PDFium gives it: a letter or digit that is the same in Unicode, or a
/// character PDFium also gives for a glyph it does know ("{" for the brace
/// of the symbol font, whose code is "f").
const ITALIC: &str = concat!(
    "ΓΔΘΛΞΠΣΥΦΨΩαβγδϵ",
    "ζηθικλμνξπρστυϕχ",
    "ψωεϑϖϱςφ↼↽⇀⇁    ",
    "          .,</>⋆",
    "∂               ",
    "           ♭♮♯⌣⌢",
    "ℓ               ",
    "           ıȷ℘\u{20d7}⁀",
);
const SYMBOLS: &str = concat!(
    "−·×∗÷⋄±∓⊕⊖⊗⊘⊙◯∘∙",
    "≍≡⊆⊇≤≥⪯⪰∼≈⊂⊃≪≫≺≻",
    "←→↑↓↔↗↘≃⇐⇒⇑⇓⇔↖↙∝",
    "′∞∈∋△▽\u{338}|∀∃¬∅ℜℑ⊤⊥",
    "ℵ               ",
    "           ∪ ⊎∧∨",
    "⊢⊣⌊⌋⌈⌉{}⟨⟩|‖↕⇕\\≀",
    "√⨿∇∫⊔⊓⊑⊒§†‡   ♡♠",
);
const EXTENSION: &str = concat!(
    "()[]⌊⌋⌈⌉{}⟨⟩|‖/\\",
    "()()[]⌊⌋⌈⌉{}⟨⟩/\\",
    "()[]⌊⌋⌈⌉{}⟨⟩/\\/\\",
    "⎛⎞⎡⎤⎣⎦⎢⎥⎧⎫⎩⎭⎨⎬⎪|",
    "⎝⎠⎜⎟⟨⟩⨆⨆∮∮⨀⨀⨁⨁⨂⨂",
    "∑∏∫⋃⋂⨄⋀⋁∑∏∫⋃⋂⨄⋀⋁",
    "∐∐\u{302}\u{302}\u{302}\u{303}\u{303}\u{303}[]⌊⌋⌈⌉{}",
    "√√√√√⎷⎷‖↑↓    ⇑⇓",
);

/// What Adobe's glyph list gives the pieces of a tall bracket: codes in
/// Unicode's private use area, which no other program can show.
fn bracket_piece(ch: char) -> Option<char> {
    Some(match ch {
        '\u{f8eb}' => '⎛',
        '\u{f8ec}' => '⎜',
        '\u{f8ed}' => '⎝',
        '\u{f8ee}' => '⎡',
        '\u{f8ef}' => '⎢',
        '\u{f8f0}' => '⎣',
        '\u{f8f1}' => '⎧',
        '\u{f8f2}' => '⎨',
        '\u{f8f3}' => '⎩',
        '\u{f8f4}' => '⎪',
        '\u{f8f6}' => '⎞',
        '\u{f8f7}' => '⎟',
        '\u{f8f8}' => '⎠',
        '\u{f8f9}' => '⎤',
        '\u{f8fa}' => '⎥',
        '\u{f8fb}' => '⎦',
        '\u{f8fc}' => '⎫',
        '\u{f8fd}' => '⎬',
        '\u{f8fe}' => '⎭',
        _ => return None,
    })
}

/// Whether the extension fonts of a page give codes, not Unicode: one of
/// their characters is a letter, a digit, or a control code, which the font
/// has no glyph for. A PDF that does say what its glyphs mean gives "(" for
/// a big parenthesis, which is also the code of a big brace, so the two
/// cannot be told apart one character at a time.
pub(crate) fn extension_gives_codes(chars: impl IntoIterator<Item = char>) -> bool {
    chars
        .into_iter()
        .any(|ch| ch.is_ascii_alphanumeric() || ch.is_ascii_control())
}

/// The symbol that `ch` stands for in a font with `codes`. `raw_extension`
/// is [`extension_gives_codes`] of the page.
pub(crate) fn symbol(codes: Codes, ch: char, raw_extension: bool) -> char {
    if let Some(piece) = bracket_piece(ch) {
        return piece;
    }
    let table = match codes {
        Codes::Italic => ITALIC,
        Codes::Symbols => SYMBOLS,
        Codes::Extension if raw_extension => EXTENSION,
        Codes::Extension => return ch,
    };
    if !ch.is_ascii() {
        return ch;
    }
    match table.chars().nth(ch as usize) {
        Some(' ') | None => ch,
        Some(symbol) => symbol,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_has_one_symbol_for_each_code() {
        for table in [ITALIC, SYMBOLS, EXTENSION] {
            assert_eq!(table.chars().count(), 128);
        }
    }

    #[test]
    fn knows_the_kind_of_a_font() {
        assert_eq!(font("ABCDEF+CMMI10", false, false, true), Font::MathItalic);
        assert_eq!(font("CMMIB10", false, true, true), Font::BoldMathItalic);
        assert_eq!(font("CMSY7", false, false, false), Font::Symbols);
        assert_eq!(font("CMEX10", false, false, false), Font::Extension);
        assert_eq!(font("MSBM10", false, false, false), Font::Blackboard);
        assert_eq!(font("CMBX12", false, false, false), Font::Bold);
        assert_eq!(font("CMR10", false, false, false), Font::Roman);
        // Not TeX's: the PDF says what it is.
        assert_eq!(font("Courier", true, true, false), Font::Typewriter);
        assert_eq!(font("Times-Bold", false, true, false), Font::Bold);
        assert_eq!(font("Times-Italic", false, false, true), Font::Italic);
    }

    #[test]
    fn reads_the_letters_of_unicodes_math_alphabets() {
        assert_eq!(styled('𝛼'), Some(('α', Font::MathItalic)));
        assert_eq!(styled('𝑥'), Some(('x', Font::MathItalic)));
        assert_eq!(styled('𝐱'), Some(('x', Font::Bold)));
        assert_eq!(styled('𝒩'), Some(('N', Font::Symbols)));
        assert_eq!(styled('ℝ'), Some(('R', Font::Blackboard)));
        assert_eq!(styled('𝟙'), Some(('1', Font::Blackboard)));
        assert_eq!(styled('𝚤'), Some(('ı', Font::MathItalic)));
        assert_eq!(styled('x'), None);
        assert_eq!(styled('∑'), None);
    }

    #[test]
    fn knows_the_math_fonts_by_name() {
        assert_eq!(codes("CMEX10"), Some(Codes::Extension));
        assert_eq!(codes("ABCDEF+CMSY7"), Some(Codes::Symbols));
        assert_eq!(codes("CMMIB10"), Some(Codes::Italic));
        assert_eq!(codes("LMMathItalic10-Regular"), Some(Codes::Italic));
        assert_eq!(codes("CMR10"), None);
        assert_eq!(codes("NimbusRomNo9L-Regu"), None);
    }

    #[test]
    fn reads_codes_as_symbols() {
        // What PDFium gave on the pages these were found on.
        assert_eq!(symbol(Codes::Symbols, '\0', false), '−');
        assert_eq!(symbol(Codes::Symbols, '!', false), '→');
        assert_eq!(symbol(Codes::Symbols, '\u{c}', false), '⊙');
        assert_eq!(symbol(Codes::Italic, '\u{f}', false), 'ϵ');
        assert_eq!(symbol(Codes::Extension, 'X', true), '∑');
        assert_eq!(symbol(Codes::Extension, 'Y', true), '∏');
        assert_eq!(symbol(Codes::Extension, '\u{14}', true), '[');
        assert_eq!(symbol(Codes::Extension, '\u{15}', true), ']');
        assert_eq!(symbol(Codes::Extension, 'p', true), '√');
        assert_eq!(symbol(Codes::Extension, 'b', true), '\u{302}');
        assert_eq!(symbol(Codes::Extension, '\u{f8ee}', false), '⎡');
    }

    #[test]
    fn leaves_what_is_unicode_already() {
        // Calligraphic and italic letters have their own codes.
        assert_eq!(symbol(Codes::Symbols, 'F', false), 'F');
        assert_eq!(symbol(Codes::Italic, 't', false), 't');
        assert_eq!(symbol(Codes::Italic, ',', false), ',');
        // PDFium knows these glyphs and gives them as Unicode.
        assert_eq!(symbol(Codes::Symbols, '{', false), '{');
        assert_eq!(symbol(Codes::Symbols, '−', false), '−');
        assert_eq!(symbol(Codes::Italic, 'θ', false), 'θ');
        // A PDF that maps its extension font gives "(" for a big "(".
        assert!(!extension_gives_codes("()∑".chars()));
        assert_eq!(symbol(Codes::Extension, '(', false), '(');
        assert!(extension_gives_codes("(X".chars()));
    }
}
