//! Reads a small PDF built here, through the real PDFium library.
//!
//! Set `PAPER_PDFIUM_DIR` to the folder that holds `libpdfium`; without it
//! the test does nothing. PDFium binds one time per process, so one test
//! function covers every request.

use std::path::{Path, PathBuf};

use paper_pdf::{Area, Link, LinkTarget, OutlineItem, PageSize, Pdf, Rect, Renderer};

/// Two pages. Page 0 is 300 × 400 pt with the supplied drawing commands and
/// three links: a named destination, a URI, and a GoTo action. Page 1 is
/// 200 × 100 pt, turned 90°, with a black 20 pt square in its bottom left
/// corner before the turn. The outline has an entry with a child, then a
/// second top level entry.
fn pdf_bytes(content: &str) -> Vec<u8> {
    let stream = format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    );
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 8 0 R /Names << /Dests 12 0 R >> >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 5 0 R \
         /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> \
         /F2 << /Type /Font /Subtype /Type1 /BaseFont /Times-Italic >> >> >> \
         /Annots [6 0 R 7 0 R 13 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Rotate 90 /Contents 14 0 R >>",
        &stream,
        "<< /Type /Annot /Subtype /Link /Rect [150 300 250 320] /Dest (target) >>",
        "<< /Type /Annot /Subtype /Link /Rect [150 200 250 220] /A << /S /URI /URI (https://arxiv.org/) >> >>",
        "<< /Type /Outlines /First 9 0 R /Last 11 0 R /Count 3 >>",
        "<< /Title (First) /Parent 8 0 R /Next 11 0 R /First 10 0 R /Last 10 0 R /Count 1 /Dest [3 0 R /Fit] >>",
        "<< /Title (Child) /Parent 9 0 R /Dest (target) >>",
        "<< /Title (Second) /Parent 8 0 R /Prev 9 0 R /Dest [4 0 R /Fit] >>",
        "<< /Names [(target) [4 0 R /XYZ 0 100 0]] >>",
        "<< /Type /Annot /Subtype /Link /Rect [150 100 250 120] /A << /S /GoTo /D [4 0 R /Fit] >> >>",
        "<< /Length 23 >>\nstream\n0 0 0 rg 0 0 20 20 re f\nendstream",
    ];
    let mut pdf = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let xref = pdf.len();
    pdf += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        pdf += &format!("{offset:010} 00000 n \n");
    }
    pdf += &format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    pdf.into_bytes()
}

/// The BGRA value of the pixel at column `x`, row `y` (row 0 is the top).
fn pixel(bitmap: &paper_pdf::Bitmap, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * bitmap.width + x) * 4) as usize;
    bitmap.bgra[at..at + 4].try_into().unwrap()
}

#[test]
fn reads_pages_links_and_outline() {
    let Some(library) = std::env::var_os("PAPER_PDFIUM_DIR") else {
        eprintln!("skipped: set PAPER_PDFIUM_DIR to the folder that holds libpdfium");
        return;
    };
    let path: PathBuf = std::env::temp_dir().join(format!("paper-pdf-{}.pdf", std::process::id()));
    let content = "0 0 0 rg 0 0 100 100 re f 1 0 0 rg 250 350 40 40 re f 0 0 0 rg BT /F1 20 Tf 150 50 Td (Hi) Tj ET";
    std::fs::write(&path, pdf_bytes(content)).unwrap();
    let pdf = Pdf::start(Path::new(&library)).unwrap();
    let (document, sizes) = pdf.open(&path).unwrap();

    // Page 1 is shown turned, so its width and height swap.
    assert_eq!(
        sizes,
        [
            PageSize {
                width: 300.0,
                height: 400.0
            },
            PageSize {
                width: 100.0,
                height: 200.0
            },
        ]
    );

    // At 600 × 800 px (2 px per point) the square covers columns 0..200
    // and the bottom 200 rows. A flipped y axis would put it at the top.
    let bitmap = pdf.render(document, 0, 600, 800).unwrap();
    assert_eq!((bitmap.width, bitmap.height), (600, 800));
    assert_eq!(bitmap.bgra.len(), 600 * 800 * 4);
    // A page is transparent where it has no ink.
    let black = [0, 0, 0, 255];
    let clear = [0, 0, 0, 0];
    assert_eq!(pixel(&bitmap, 10, 790), black);
    assert_eq!(pixel(&bitmap, 190, 610), black);
    assert_eq!(pixel(&bitmap, 210, 790), clear);
    assert_eq!(pixel(&bitmap, 10, 590), clear);
    assert_eq!(pixel(&bitmap, 590, 10), clear);
    // Red is the third byte: PDFium must not reverse the order to RGBA.
    assert_eq!(pixel(&bitmap, 540, 40), [0, 0, 255, 255]);
    // macOS draws with PDFKit, as Preview does.
    let renderer = match cfg!(target_os = "macos") {
        true => Renderer::PdfKit,
        false => Renderer::Pdfium,
    };
    assert_eq!(bitmap.renderer, renderer);

    // Turned 90° clockwise, the square's corner is the top left.
    let turned = pdf.render(document, 1, 100, 200).unwrap();
    assert_eq!(pixel(&turned, 5, 5), black);
    assert_eq!(pixel(&turned, 5, 195), clear);
    assert_eq!(pixel(&turned, 95, 5), clear);

    // The bottom left 100 × 100 px of the page at 150 × 200 px: the black
    // square fills its bottom left quarter. A flipped y axis would cut the
    // area from the top of the page, which is clear.
    let corner = Area {
        x: 0,
        y: 100,
        width: 100,
        height: 100,
    };
    let corner = pdf.render_region(document, 0, 150, 200, corner).unwrap();
    assert_eq!((corner.width, corner.height), (100, 100));
    assert_eq!(pixel(&corner, 10, 90), black);
    assert_eq!(pixel(&corner, 40, 60), black);
    assert_eq!(pixel(&corner, 60, 40), clear);
    assert_eq!(pixel(&corner, 90, 10), clear);

    // An area across the square's edge and "Hi" has the same pixels as
    // that part of the whole page, so the reader can put it on top
    // without a seam.
    let area = Area {
        x: 190,
        y: 640,
        width: 150,
        height: 100,
    };
    let part = pdf.render_region(document, 0, 600, 800, area).unwrap();
    assert_eq!((part.width, part.height), (150, 100));
    for y in 0..area.height {
        for x in 0..area.width {
            assert_eq!(
                pixel(&part, x, y),
                pixel(&bitmap, area.x + x, area.y + y),
                "at {x}, {y}"
            );
        }
    }
    let outside = Area { x: 500, ..area };
    assert!(pdf.render_region(document, 0, 600, 800, outside).is_err());

    let rect = |bottom, top| Rect {
        left: 150.0,
        bottom,
        right: 250.0,
        top,
    };
    assert_eq!(
        pdf.links(document, 0).unwrap(),
        [
            // The named destination is `/XYZ 0 100`: its view starts at
            // y 100, where a jump must land.
            Link {
                rect: rect(300.0, 320.0),
                target: LinkTarget::Page {
                    page: 1,
                    top: Some(100.0)
                }
            },
            Link {
                rect: rect(200.0, 220.0),
                target: LinkTarget::Uri("https://arxiv.org/".into())
            },
            // `/Fit` names no height: the top of the page.
            Link {
                rect: rect(100.0, 120.0),
                target: LinkTarget::Page { page: 1, top: None }
            },
        ]
    );
    assert_eq!(pdf.links(document, 1).unwrap(), []);

    // Helvetica's advance widths are 722 (H) and 222 (i) per 1000 em, so at
    // 20 pt "H" spans x 150 to 164.44 and "i" spans 164.44 to 168.88. Each
    // box reaches below the baseline at y 50 and above the cap height.
    let text = pdf.text(document, 0).unwrap();
    let letters: String = text.iter().map(|char| char.ch).collect();
    // The layout ends each line with a break.
    assert_eq!(letters, "Hi\n");
    let near = |value: f32, expected: f32| (value - expected).abs() < 0.5;
    let h = text[0].rect.expect("H has a box");
    let i = text[1].rect.expect("i has a box");
    assert!(near(h.left, 150.0) && near(h.right, 164.44), "{h:?}");
    assert!(near(i.left, 164.44) && near(i.right, 168.88), "{i:?}");
    for area in [h, i] {
        assert!(area.bottom < 50.0 && area.top > 64.0, "{area:?}");
    }
    assert!(pdf.text(document, 1).unwrap().is_empty());

    let item = |title: &str, depth, page| OutlineItem {
        title: title.into(),
        depth,
        page: Some(page),
    };
    assert_eq!(
        pdf.outline(document).unwrap(),
        [
            item("First", 0, 0),
            item("Child", 1, 1),
            item("Second", 0, 1)
        ]
    );

    assert!(pdf.render(document, 2, 100, 100).is_err());
    pdf.close(document);
    assert!(pdf.outline(document).is_err());
    let bytes = std::fs::read(&path).unwrap();
    let (snapshot, pages) = pdf.open_snapshot(bytes.into()).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(pages, sizes);
    assert_eq!(pdf.text(snapshot, 0).unwrap(), text);
    assert_eq!(pdf.render(snapshot, 0, 600, 800).unwrap().bgra, bitmap.bgra);
    pdf.close(snapshot);
    assert!(pdf.text(snapshot, 0).is_err());

    repeated_characters(&pdf);
}

fn repeated_characters(pdf: &Pdf) {
    use paper_pdf::text::{find, line_rects, text_in};

    // Each Tj draws a separate text object. The slashes overlap and the
    // right slash is drawn first. PDFium 8179 returns a space for the left one.
    let content = "BT /F1 20 Tf 10 100 Td (http:) Tj 41.978 0 Td (/) Tj -3.058 0 Td (/) Tj 8.618 0 Td (nct.soict.hust.edu.vn/mmt/lab05/) Tj ET";
    let (id, _) = pdf.open_snapshot(pdf_bytes(content).into()).unwrap();
    let before = pdf.render(id, 0, 600, 800).unwrap();
    let chars = pdf.text(id, 0).unwrap();
    assert_eq!(
        text_in(&chars, 0..chars.len()),
        "http://nct.soict.hust.edu.vn/mmt/lab05/\n"
    );
    let matches = find(&chars, "//");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0], 5..7);
    assert_eq!(line_rects(&chars, matches[0].clone()).len(), 1);
    assert!(chars[5].rect.unwrap().left < chars[6].rect.unwrap().left);
    assert_eq!(pdf.text(id, 0).unwrap(), chars);
    assert_eq!(pdf.render(id, 0, 600, 800).unwrap().bgra, before.bgra);
    pdf.close(id);

    for (objects, expected) in [
        ("(sta) Tj 23.34 0 Td (f) Tj 5 0 Td (f) Tj", "staff"),
        (
            "(o) Tj 10 0 Td (f) Tj 5 0 Td (f) Tj 5.56 0 Td (icials) Tj",
            "officials",
        ),
        ("(f) Tj 5 0 Td (f) Tj 5 0 Td (f) Tj", "fff"),
        ("(0) Tj 4 0 Td (0) Tj", "00"),
        ("(+) Tj 4 0 Td (+) Tj", "++"),
        ("(/) Tj 3 0 Td (/) Tj 5.56 0 Td (x) Tj", "//x"),
        // Two impressions of one glyph simulate bold text.
        ("(f) Tj 0.3 0 Td (f) Tj", "f"),
        (
            "(f) Tj 0.3 0 Td (f) Tj 4.7 0 Td (f) Tj 0.3 0 Td (f) Tj",
            "ff",
        ),
        ("(http:) Tj 46 0 Td (/example.org) Tj", "http: /example.org"),
        ("(http: /example.org) Tj", "http: /example.org"),
    ] {
        let content = format!("BT /F2 20 Tf 10 100 Td {objects} ET");
        let (id, _) = pdf.open_snapshot(pdf_bytes(&content).into()).unwrap();
        let chars = pdf.text(id, 0).unwrap();
        assert_eq!(
            text_in(&chars, 0..chars.len()),
            format!("{expected}\n"),
            "{objects}"
        );
        pdf.close(id);
    }
}
