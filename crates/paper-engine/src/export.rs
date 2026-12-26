//! A copy of a PDF that carries the library's annotations, for other apps.
//!
//! The copy starts with the bytes of the PDF as they are. The annotations
//! follow as an incremental update (ISO 32000-1, 7.5.6), so the pages, their
//! fonts, and a signature stay as the publisher made them. Each annotation is
//! a standard one that other apps can select, edit, and remove, with its own
//! appearance stream, because not every viewer draws one without it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::SystemTime;

use lopdf::{
    Dictionary, Document, IncrementalDocument, Object, ObjectId, Stream, dictionary, text_string,
};
use paper_core::text_box::{FONT, FONT_NAME, LINE_HEIGHT, PADDING_X, PADDING_Y, TEXT_SIZE};
use paper_core::{Annotation, AnnotationKind, PageRect};
use pdf_oxide::fonts::GlyphRemapper;
use pdf_oxide::fonts::bundled::DEJAVU_SANS;
use pdf_oxide::writer::{EmbeddedFont, build_embedded_font_objects};

/// What an exported PDF holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExportedPdf {
    pub highlights: u32,
    pub notes: u32,
    pub text_boxes: u32,
    /// Annotations on pages the PDF does not have, after its file was
    /// replaced by a shorter one. They are not in the copy.
    pub left_out: u32,
}

/// The author that other apps show beside an annotation.
const AUTHOR: &str = "Paper";
/// Annotation flags, ISO 32000-1, table 165.
const PRINT: i64 = 1 << 2;
const NO_ZOOM: i64 = 1 << 3;
const NO_ROTATE: i64 = 1 << 4;
/// The window another app opens for a comment, in points.
const POPUP_SIZE: (f64, f64) = (200., 120.);
/// From the top of a line of a text box to its baseline, in points, where the
/// reader has it.
const BASELINE: f64 = 11.1;

/// `pdf` with `annotations` added to its pages.
pub(crate) fn annotated(
    pdf: Vec<u8>,
    annotations: &[Annotation],
) -> lopdf::Result<(Vec<u8>, ExportedPdf)> {
    let mut exported = ExportedPdf::default();
    if annotations.is_empty() {
        return Ok((pdf, exported));
    }
    let original = Document::load_mem(&pdf)?;
    let pages = original.get_pages();
    let mut copy = IncrementalDocument::create_from(pdf, original);

    let mut by_page: BTreeMap<ObjectId, Vec<&Annotation>> = BTreeMap::new();
    let mut texts = String::new();
    for annotation in annotations {
        // lopdf counts pages from 1.
        let page = u32::try_from(annotation.page_index)
            .ok()
            .and_then(|index| pages.get(&(index + 1)));
        let Some(page) = page else {
            exported.left_out += 1;
            continue;
        };
        let marks = by_page.entry(*page).or_default();
        // Paper 0.28.1 and older stored a second highlight when the same text
        // was highlighted twice. The two look like one in Paper, but would
        // look darker here, multiplied with the page.
        if marks.iter().any(|mark| is_repeat(mark, annotation)) {
            continue;
        }
        marks.push(annotation);
        match annotation.kind {
            AnnotationKind::Highlight => exported.highlights += 1,
            AnnotationKind::Note => exported.notes += 1,
            AnnotationKind::Text => {
                exported.text_boxes += 1;
                texts.push_str(&text_of(annotation));
            }
        }
    }
    let fonts = (exported.text_boxes > 0)
        .then(|| Fonts::embed(&mut copy.new_document, &texts))
        .transpose()?;
    for (page, marks) in by_page {
        add_to_page(&mut copy, page, &marks, fonts.as_ref())?;
    }

    let mut bytes = Vec::new();
    copy.save_to(&mut bytes)?;
    Ok((bytes, exported))
}

fn is_repeat(mark: &Annotation, other: &Annotation) -> bool {
    mark.kind == AnnotationKind::Highlight
        && mark.kind == other.kind
        && mark.quads == other.quads
        && mark.color == other.color
        && (other.comment.is_none() || mark.comment == other.comment)
}

fn add_to_page(
    copy: &mut IncrementalDocument,
    page: ObjectId,
    marks: &[&Annotation],
    fonts: Option<&Fonts>,
) -> lopdf::Result<()> {
    // The page's own links stay in front of the list. The list can be an
    // object of its own, which another page may share, so the page gets a
    // new one.
    let original = copy.get_prev_documents();
    let mut list = match original.get_dictionary(page)?.get(b"Annots") {
        Ok(annots) => match original.dereference(annots) {
            Ok((_, Object::Array(list))) => list.clone(),
            _ => Vec::new(),
        },
        Err(_) => Vec::new(),
    };
    let shown = as_shown(original, page);
    copy.opt_clone_object_to_new_document(page)?;
    let new = &mut copy.new_document;
    for mark in marks {
        let (mut entries, appearance) = match (mark.kind, fonts) {
            (AnnotationKind::Highlight, _) => highlight(mark),
            (AnnotationKind::Note, _) => note(mark),
            (AnnotationKind::Text, Some(fonts)) => text_box(mark, fonts, shown),
            (AnnotationKind::Text, None) => continue,
        };
        let appearance = new.add_object(appearance);
        entries.extend(&dictionary! {
            "Type" => "Annot",
            "P" => page,
            // Paper's id, so an import can tell its own annotations.
            "NM" => text_string(&mark.id),
            "T" => text_string(AUTHOR),
            "CreationDate" => date(mark.created_at),
            "M" => date(mark.modified_at),
            "AP" => dictionary! { "N" => appearance },
        });
        let id = new.add_object(entries);
        list.push(id.into());
        // A text box shows its text on the page.
        if let Some(comment) = &mark.comment
            && mark.kind != AnnotationKind::Text
        {
            let popup = new.add_object(popup(&mark.rect, page, id));
            list.push(popup.into());
            let entries = new.get_dictionary_mut(id)?;
            entries.set("Contents", text_string(comment));
            entries.set("Popup", popup);
        }
    }
    new.get_dictionary_mut(page)?.set("Annots", list);
    Ok(())
}

/// The marked lines in the highlight's color, multiplied with the page as
/// ink is, so the text stays black.
fn highlight(mark: &Annotation) -> (Dictionary, Stream) {
    let mut corners = Vec::with_capacity(mark.quads.len() * 8);
    let mut shape = format!("/Ink gs {} rg\n", numbers(&color(&mark.color)));
    for quad in &mark.quads {
        let (tl, tr) = (quad.top_left, quad.top_right);
        let (bl, br) = (quad.bottom_left, quad.bottom_right);
        corners.extend([tl, tr, bl, br].into_iter().flat_map(|at| [at.x, at.y]));
        for (at, operator) in [(tl, "m"), (tr, "l"), (br, "l"), (bl, "l h")] {
            let _ = writeln!(shape, "{} {operator}", numbers(&[at.x, at.y]));
        }
    }
    // One fill for all lines: the boxes of two lines can overlap, and two
    // fills would be darker there.
    shape.push('f');
    let entries = dictionary! {
        "Subtype" => "Highlight",
        "Rect" => rect(&mark.rect),
        "C" => color(&mark.color).map(Object::Real).to_vec(),
        "F" => PRINT,
        "QuadPoints" => corners.into_iter().map(Object::Real).collect::<Vec<_>>(),
    };
    let resources = dictionary! {
        "ExtGState" => dictionary! {
            "Ink" => dictionary! { "Type" => "ExtGState", "BM" => "Multiply" },
        },
    };
    (entries, form(&mark.rect, resources, shape))
}

/// A sticky note: a small sheet in the note's color with three written lines.
/// It keeps its size when the page is zoomed, and stays upright.
fn note(mark: &Annotation) -> (Dictionary, Stream) {
    let entries = dictionary! {
        "Subtype" => "Text",
        "Rect" => rect(&mark.rect),
        "C" => color(&mark.color).map(Object::Real).to_vec(),
        "Name" => "Comment",
        "Open" => false,
        "F" => PRINT | NO_ZOOM | NO_ROTATE,
    };
    let PageRect { x0, y0, x1, y1 } = mark.rect;
    let (width, height) = (x1 - x0, y1 - y0);
    let fill = color(&mark.color);
    let edge = fill.map(|part| part * 0.6);
    let line = width / 20.;
    let mut shape = format!(
        "{} rg {} RG {} w\n{} re B\n",
        numbers(&fill),
        numbers(&edge),
        numbers(&[line]),
        numbers(&[
            x0 + 1.5 * line,
            y0 + 1.5 * line,
            width - 3. * line,
            height - 3. * line
        ]),
    );
    for (row, end) in [(0.7, 0.75), (0.5, 0.75), (0.3, 0.55)] {
        let y = y0 + height * row;
        let _ = writeln!(
            shape,
            "{} m {} l S",
            numbers(&[x0 + width * 0.25, y]),
            numbers(&[x0 + width * end, y])
        );
    }
    (entries, form(&mark.rect, Dictionary::new(), shape))
}

/// The user's text, without a border or a fill. An app that edits the text
/// sets it again in Helvetica, which every PDF app has.
fn text_box(mark: &Annotation, fonts: &Fonts, shown: [f64; 6]) -> (Dictionary, Stream) {
    let [padding_x, padding_y, line_height] = [PADDING_X, PADDING_Y, LINE_HEIGHT].map(f64::from);
    let PageRect { x0, x1, y1, .. } = mark.rect;
    let lines = fonts.wrap(&text_of(mark), x1 - x0 - 2. * padding_x);
    // The reader also moves pairs of letters closer, so the text can take
    // another line here.
    let height = lines.len() as f64 * line_height + 2. * padding_y;
    let area = PageRect {
        y0: mark.rect.y0.min(y1 - height),
        ..mark.rect
    };
    let fill = numbers(&color(&mark.color));
    let mut shape = format!(
        "BT\n{fill} rg\n{} TL\n{} Td\n",
        numbers(&[line_height]),
        numbers(&[x0 + padding_x, y1 - padding_y - BASELINE]),
    );
    for line in &lines {
        let _ = writeln!(shape, "{}T*", fonts.show(line));
    }
    shape.push_str("ET");
    let mut appearance = form(&area, dictionary! { "Font" => fonts.resources() }, shape);
    appearance
        .dict
        .set("Matrix", shown.map(Object::Real).to_vec());
    let [a, b, c, d, e, f] = shown;
    let place = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
    let ((left, bottom), (right, top)) = (place(area.x0, area.y0), place(area.x1, area.y1));
    let entries = dictionary! {
        "Subtype" => "FreeText",
        "Rect" => rect(&PageRect {
            x0: left.min(right),
            y0: bottom.min(top),
            x1: left.max(right),
            y1: bottom.max(top),
        }),
        // `C` would fill the box.
        "DA" => Object::string_literal(format!("{fill} rg /Helv {TEXT_SIZE} Tf")),
        "Contents" => text_string(mark.comment.as_deref().unwrap_or_default()),
        "BS" => dictionary! { "W" => 0 },
        "F" => PRINT,
    };
    (entries, appearance)
}

/// A text box's text as its appearance shows it.
fn text_of(mark: &Annotation) -> String {
    let text = mark.comment.as_deref().unwrap_or_default();
    text.replace("\r\n", "\n").replace('\t', "    ")
}

/// From a page as it is shown, which is where the reader puts a text box, to
/// the PDF's user space: a page can be turned, and show only a part of
/// itself.
fn as_shown(pdf: &Document, page: ObjectId) -> [f64; 6] {
    // A page takes these from the page tree when it has none of its own.
    let inherited = |key: &[u8]| {
        let mut node = pdf.get_dictionary(page).ok()?;
        // A damaged tree can go around in a circle.
        for _ in 0..64 {
            if let Ok(value) = node.get_deref(key, pdf) {
                return Some(value);
            }
            node = node.get_deref(b"Parent", pdf).ok()?.as_dict().ok()?;
        }
        None
    };
    let area = |key: &[u8]| {
        let corners = inherited(key)?.as_array().ok()?;
        let at = |index: usize| {
            let (_, number) = pdf.dereference(corners.get(index)?).ok()?;
            number.as_float_f64().ok()
        };
        let (x0, y0, x1, y1) = (at(0)?, at(1)?, at(2)?, at(3)?);
        Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
    };
    let media = area(b"MediaBox").unwrap_or([0., 0., 612., 792.]);
    let crop = area(b"CropBox").unwrap_or(media);
    let (left, bottom) = (media[0].max(crop[0]), media[1].max(crop[1]));
    let (right, top) = (media[2].min(crop[2]), media[3].min(crop[3]));
    let turn = inherited(b"Rotate").and_then(|turn| turn.as_i64().ok());
    match turn.unwrap_or_default().rem_euclid(360) {
        90 => [0., 1., -1., 0., right, bottom],
        180 => [-1., 0., 0., -1., right, top],
        270 => [0., -1., 1., 0., left, top],
        _ => [1., 0., 0., 1., left, bottom],
    }
}

/// The fonts of the text boxes, with the characters they use: the reader's,
/// then one for the symbols it does not have, such as ∈ and ∇.
struct Fonts(Vec<Font>);

struct Font {
    face: EmbeddedFont,
    /// From the font's glyphs to those in the copy.
    kept: GlyphRemapper,
    id: ObjectId,
}

impl Fonts {
    fn embed(pdf: &mut Document, texts: &str) -> lopdf::Result<Self> {
        let failed = |error: String| lopdf::Error::IO(std::io::Error::other(error));
        let mut fonts = Vec::new();
        let mut left = texts.to_string();
        for (name, data) in [(FONT_NAME, FONT), ("DejaVuSans", DEJAVU_SANS)] {
            let mut face =
                EmbeddedFont::from_data(Some(name.to_string()), data.to_vec()).map_err(failed)?;
            face.use_string(&left);
            left.retain(|c| c != '\n' && face.glyph_id(c.into()).is_none());
            if !face.is_used() {
                break;
            }
            let (ids, objects, kept) =
                build_embedded_font_objects(&mut face, || pdf.new_object_id().0)
                    .map_err(|error| failed(error.to_string()))?;
            for (id, object) in objects {
                pdf.set_object((id, 0), converted(object));
            }
            let id = (ids.type0, 0);
            fonts.push(Font { face, kept, id });
        }
        Ok(Self(fonts))
    }

    fn resources(&self) -> Dictionary {
        let fonts = self.0.iter().enumerate();
        fonts
            .map(|(index, font)| (format!("F{index}"), font.id.into()))
            .collect()
    }

    /// The font that has `c`, or else the first, which shows an empty box.
    fn font_of(&self, c: char) -> usize {
        let has = |font: &Font| font.face.glyph_id(c.into()).is_some();
        self.0.iter().position(has).unwrap_or_default()
    }

    fn width(&self, text: &str) -> f64 {
        let units: u32 = text
            .chars()
            .map(|c| {
                let face = &self.0[self.font_of(c)].face;
                // A box for a character neither font has is one em wide.
                face.glyph_id(c.into())
                    .map_or(1000, |glyph| u32::from(face.glyph_width(glyph)))
            })
            .sum();
        f64::from(units) / 1000. * f64::from(TEXT_SIZE)
    }

    /// The operators that show `line`.
    fn show(&self, line: &str) -> String {
        let mut shape = String::new();
        let mut last = None;
        for c in line.chars() {
            let index = self.font_of(c);
            if last != Some(index) {
                if last.is_some() {
                    shape.push_str("> Tj ");
                }
                let _ = write!(shape, "/F{index} {TEXT_SIZE} Tf <");
                last = Some(index);
            }
            let font = &self.0[index];
            let glyph = font.face.glyph_id(c.into()).unwrap_or_default();
            let _ = write!(shape, "{:04X}", font.kept.get(glyph).unwrap_or_default());
        }
        if last.is_some() {
            shape.push_str("> Tj ");
        }
        shape
    }

    /// The lines of `text`, broken where the next word does not fit, or
    /// inside a word that is wider than the box.
    fn wrap(&self, text: &str, width: f64) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            // Where the last word of the line starts.
            let mut word = 0;
            for c in paragraph.chars() {
                line.push(c);
                if c == ' ' {
                    word = line.len();
                } else if self.width(&line) > width {
                    let last = line.len() - c.len_utf8();
                    let next = line.split_off(if word > 0 { word } else { last });
                    if !line.is_empty() {
                        lines.push(line);
                    }
                    line = next;
                    word = 0;
                }
            }
            lines.push(line);
        }
        lines
    }
}

/// An object of `pdf_oxide`, which builds the font, for `lopdf`, which
/// writes the copy.
fn converted(object: pdf_oxide::object::Object) -> Object {
    use pdf_oxide::object::Object as From;
    let entries = |entries: std::collections::HashMap<String, From>| {
        entries
            .into_iter()
            .map(|(key, value)| (key, converted(value)))
            .collect::<Dictionary>()
    };
    match object {
        From::Null => Object::Null,
        From::Boolean(value) => value.into(),
        From::Integer(value) => value.into(),
        From::Real(value) => value.into(),
        From::String(value) => Object::string_literal(value),
        From::Name(value) => Object::Name(value.into_bytes()),
        From::Array(values) => values.into_iter().map(converted).collect::<Vec<_>>().into(),
        From::Dictionary(values) => entries(values).into(),
        From::Stream { dict, data } => Stream::new(entries(dict), data.to_vec()).into(),
        From::Reference(to) => (to.id, to.r#gen).into(),
    }
}

/// Where other apps show the comment of the annotation `parent`: beside it.
fn popup(mark: &PageRect, page: ObjectId, parent: ObjectId) -> Dictionary {
    dictionary! {
        "Type" => "Annot",
        "Subtype" => "Popup",
        "Rect" => rect(&PageRect {
            x0: mark.x1,
            y0: mark.y1 - POPUP_SIZE.1,
            x1: mark.x1 + POPUP_SIZE.0,
            y1: mark.y1,
        }),
        "P" => page,
        "Parent" => parent,
        "Open" => false,
    }
}

/// An appearance drawn in the page's own coordinates.
fn form(area: &PageRect, resources: Dictionary, shape: String) -> Stream {
    let entries = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => rect(area),
        "Resources" => resources,
    };
    Stream::new(entries, shape.into_bytes())
}

fn rect(area: &PageRect) -> Object {
    [area.x0, area.y0, area.x1, area.y1]
        .map(Object::Real)
        .to_vec()
        .into()
}

fn numbers(values: &[f64]) -> String {
    let values: Vec<String> = values.iter().map(|value| format!("{value:.3}")).collect();
    values.join(" ")
}

/// `#RRGGBB`, which the library checks when it stores a color, from 0 to 1.
fn color(hex: &str) -> [f64; 3] {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or_default();
    [16, 8, 0].map(|shift| f64::from(value >> shift & 0xFF) / 255.)
}

fn date(time: SystemTime) -> Object {
    let time = jiff::Timestamp::try_from(time).unwrap_or_default();
    Object::string_literal(time.strftime("D:%Y%m%d%H%M%SZ").to_string())
}
