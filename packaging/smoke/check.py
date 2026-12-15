"""Checks what a smoke run left in its library and settings.

    python3 check.py <library dir> <settings dir> <pdf sha256 before> [highlights]

Fails unless the app rendered card previews with PDFium, listed the library
as recent, and left the PDF file unchanged. With `highlights`, it also needs
the highlight the driver script made and the page it scrolled to.
"""

import hashlib
import json
import os
import pathlib
import sqlite3
import sys

library, settings, sha_before = map(pathlib.Path, sys.argv[1:4])
want_highlight = sys.argv[4:] == ["highlights"]

previews = sorted((library / "cache" / "previews").glob("*.png"))
print(f"previews: {[p.name for p in previews]}")
assert previews, "no card preview was rendered"

recent = json.loads((settings / "settings.json").read_text())["recent_libraries"]
print(f"recent libraries: {recent}")
assert any(os.path.exists(r) and os.path.samefile(r, library) for r in recent), "not recent"

pdf = next(p for p in (library / "files").rglob("*.pdf") if p.name.startswith("Deep Residual"))
sha_after = hashlib.sha256(pdf.read_bytes()).hexdigest()
print(f"pdf sha256 before {sha_before}\npdf sha256 after  {sha_after}")
assert sha_after == str(sha_before), "the PDF on disk changed"

if want_highlight:
    db = sqlite3.connect(f"file:{library / 'library.db'}?mode=ro", uri=True)
    rows = db.execute(
        "select kind, color, page_index, selected_text from annotations where deleted_at is null"
    ).fetchall()
    print(f"annotations: {rows}")
    assert any(kind == "highlight" and text for kind, _, _, text in rows), "no highlight"
    # The driver scrolled to page 2 and quit with the reader open.
    pages = db.execute("select last_page from attachments where last_page is not null").fetchall()
    print(f"saved reading positions: {pages}")
    assert any(page >= 1 for (page,) in pages), "the reading position was not saved on quit"

print("ok")
