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
use paper_core::{Annotation, AnnotationKind, PageRect};

/// What an exported PDF holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExportedPdf {
    pub highlights: u32,
    pub notes: u32,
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
        }
    }
    for (page, marks) in by_page {
        add_to_page(&mut copy, page, &marks)?;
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
    copy.opt_clone_object_to_new_document(page)?;
    let new = &mut copy.new_document;
    for mark in marks {
        let (mut entries, appearance) = match mark.kind {
            AnnotationKind::Highlight => highlight(mark),
            AnnotationKind::Note => note(mark),
        };
        let appearance = new.add_object(appearance);
        entries.extend(&dictionary! {
            "Type" => "Annot",
            "Rect" => rect(&mark.rect),
            "P" => page,
            // Paper's id, so an import can tell its own annotations.
            "NM" => text_string(&mark.id),
            "T" => text_string(AUTHOR),
            "C" => color(&mark.color).map(Object::Real).to_vec(),
            "CreationDate" => date(mark.created_at),
            "M" => date(mark.modified_at),
            "AP" => dictionary! { "N" => appearance },
        });
        let id = new.add_object(entries);
        list.push(id.into());
        if let Some(comment) = &mark.comment {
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
