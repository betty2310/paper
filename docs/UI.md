# UI design

Decided 2026-10-27. The reference mockups are `docs/design/library.png` and `docs/design/reader.png`. The implementation should match them to the pixel where the mockups are specific, and follow the rules below where they are not.

## Principles

1. The library is the main view and opens first. Each PDF opens in a tab next to the Library tab in the same window, never in a separate window.
2. The interface is elegant and quiet. Paper titles are set in a serif typeface, everything else in a sans-serif. There is one accent color, used only to mark selection, links, the primary button, and the active tab.
3. Every text size, margin, height, and radius is one of the steps under Typography and Spacing and shape. Borders are exactly one physical pixel, text sits on consistent baselines, and icons have one size beside each text size. Nothing is blurry, misaligned, or off by a pixel. Check every screen at 1x and 2x device scale.
4. Nothing moves without a reason. Transitions are at most 150 ms and only for panels opening, tabs switching, and the selection toolbar appearing.

## Layout

The window is a three pane layout under a unified toolbar, in the style of Rex by Superlogical: the toolbar, the sidebar, the detail panel, and the gaps between them are one translucent chrome (the system's sidebar material), and the center sits on that chrome too, with no card of its own.

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  ▯ │ All Papers  (▥ │ <PDF title> ✕ │ <PDF title>)            ▯ │ toolbar
│          │ 14 papers                                                      │
│ sidebar  │                                             detail panel       │
│ on the   │   center: paper list or PDF, on the chrome  on the chrome,     │
│ chrome   │                                             hideable           │
│          │                                                                │
└──────────────────────────────────────────────────────────────────────────────┘
```

The toolbar draws no background or separator of its own, and nothing scrolls under it: a translucent toolbar let the white pages show through as a gray band in Dark Mode. It holds the sidebar button, the current list's name with its paper count under it, and, while any PDF is open, the tabs: a quiet track as tall as the two title lines that holds the Library icon and one tab per PDF, with the active tab raised out of it in white with a hairline border and a soft shadow. Library and PDF tabs use the same icon size. The tabs share the toolbar's free width equally and shrink to their icon when crowded. A PDF tab can be pinned from its context menu (right or Control click) or Window > Pin Tab: pinned tabs sit right after the Library icon, in the order they were pinned, as narrow as it, and show the paper's first letter on its preview color instead of the document icon and title. They have no close button and ignore a middle click; Close Tab in the context menu closes and unpins one. Unpinning moves the tab to just after the pinned tabs. Pinned tabs reopen behind the library at the next launch, and a paper deleted since, or without its PDF, drops out. The center starts under the toolbar and reaches the window's bottom edge and the panels on either side with no margin. It has no card, fill, border, or rounded corners: the paper list sits on the chrome like the sidebar, and the reader's page canvas fills the center. As in Preview, the reader's page canvas has no fill of its own: it shows the window's background, the same as the toolbar above it, white in Light Mode and dark gray in Dark Mode, while the sidebar keeps its own material. The split view dividers are invisible. The sidebar is shared by all tabs and can be collapsed with ⌘B. While a PDF tab is in front, the sidebar shows one of four views of that PDF instead of the library's lists, as Preview does: Pages, Contents, Annotations, and Notes. The sidebar button in the toolbar becomes a button with a chevron, and a click opens its menu: Hide Sidebar (⌥⌘1), then the four views with their icons (⌥⌘2 to ⌥⌘5), with a checkmark on the one shown. Picking a view while the sidebar is hidden shows it. The View menu has the same items. The choice is shared by all PDFs and remembered across launches. Going from the library to a PDF, the lists slide out to the leading side as the PDF's view slides in from the trailing side (24 px, cross faded, the tab switch duration), and back the other way; between two PDFs the views cross fade. Contents is a Contents group with the outline tree in the sidebar's rows. Clicking an entry goes there, and Back returns, as after a link. The entry for the part at the top of the view stays selected while scrolling. A PDF without an outline shows Pages instead, and Contents is disabled in the menu for it; the saved choice stays Contents, so the next PDF with an outline opens on it. Pages is the thumbnail strip, as in Preview: every page fits a box 128 px wide, with its number under it in label text. The current page has a 2 px accent ring, like a selected card, and its number is white on an accent pill. The strip follows the reader as it scrolls, and clicking a page goes there, with Back returning as after a link; the arrow keys move between pages. Annotations and Notes are described under Reader tab. The detail panel belongs to the library and can be collapsed with ⌥⌘B. PDF tabs hide it and its toolbar button, and the library brings it back as the user left it. Both dividers are draggable. The window frame, both panel widths, and whether each panel is hidden are remembered across launches, so the window opens the way it was left; hiding or showing a panel is saved at once. The window opens on the display it was on, moved inside it if part of it would be off the screen, or in the middle of the main display when that one is gone. A maximized window opens maximized, and one that was full screen opens at the size it had before.

### Sidebar

Three groups with section headers: Library (All papers, Unread, Recently added, Documents, No PDF), Collections (a tree with disclosure chevrons and folder icons, a "+" at the group label), and Tags (wrapped chips, with a search icon at the group label). Rows are 28 px tall and inset 8 px from the sidebar's edges, so their icons start 16 px in, on the line of the headers; each nesting level adds 16 px. The selected row has the accent tint background and accent text. The bottom of the sidebar shows the library path in muted text with a switch icon that opens the library chooser.

A tag's chip holds its name, cut with an ellipsis when it is wider than the sidebar, and its paper count, on a 20% tint of its color in the theme, with the text darkened or lightened only until it has a contrast of 4.5; a tag without a color is gray. The tags with the most papers come first, and tags with as many papers are in alphabetical order. Chips are 22 px tall, 6 px apart, and start 14 px in, so their round ends line up with the headers by eye. The chip of the tag the library shows trades its colors: the text's color fills it. A tag's context menu renames it in its chip, which grows with the name, lists the tag colors with a checkmark on its own and changes it, and deletes it. The search icon opens a field over the chips that keeps only the tags whose names hold its text; the icon again, or Escape, closes it and shows every tag.

### Library tab

A 52 px toolbar row holds a search field that fills the width and the primary button "Add DOI" at the right. The search field accepts a DOI, a doi.org URL, or an arXiv ID; when the text matches an identifier, pressing Enter adds the paper instead of searching, and the field shows an inline hint "Press Enter to add". Below the toolbar is a table with columns Title (serif, fills), Authors (first author et al.), Journal (short name), Year, Added, and PDF (icon or an outlined "No PDF" badge). The list view's rows are 32 px tall: the title in body text and the other columns in small text. In the grid view a card has its title in two lines of body text, then the venue, folder, and labels in one line of small text each. A selected row has the accent tint. Double click or Enter opens the PDF in a tab. Sorting is by clicking a header, and the sort column shows a small chevron. Favorite papers come first in every list (All papers, the smart lists, collections, tags, and search results), each group in the chosen sort order. A favorite shows a filled accent star before the date on its title line; other rows show an outlined star while the pointer is over them. Clicking the star, ⌘D, Paper > Add to Favorites, the row's context menu, or the star button in the inspector's actions toggles it; with several papers selected, the command marks them all unless all are favorites already, which clears them. The star is a 20 px round target with the hover and pressed fills of the other small icon buttons, and the focus ring only for keyboard focus.

Dragging PDFs from Finder over the paper list covers it with an 8 px inset accent outline on a light accent tint and a card that says "Add 2 PDFs". Dropping adds one row per file, named after the file, which the engine then identifies. Each file gets a toast: "Added to library" with Open when the file named its DOI, "Added by matching its title" with Show when only the title matched, "Could not identify the PDF" with Add DOI… when nothing did and with Retry when a request failed, and "Already in your library" for a paper the library has. A paper nothing identified is listed with a warning and "Not identified. Add its DOI.", and its detail panel offers "Add DOI…", "Keep as Document", and a Retry Lookup icon button that identifies the PDF again; "Keep as Document" keeps the PDF without a DOI.

### Documents and opening a PDF

A document is any PDF the user keeps that has no DOI, such as a draft, a report, a manual, or a book chapter. Paper never looks it up or searches for its PDF, so it never reads "Not identified" or "Lookup failed": its card and list row say "Document" where a journal goes, and the detail panel's label reads Document. Its card has a line under that with a disk icon and the folder of the file it came from, such as "~/Drafts/gnss-review", which loses its start when long, so two drafts with one name tell apart; in the list view the folder takes the authors column when it has no authors, and its icon is the pen on a page. The sidebar's Documents row lists every document. Every reader feature works on it as on any paper, and it is organized, tagged, and searched the same way. Its menu and the palette offer Rename…, a dialog with the title alone, as wide as the paper form; Edit Details… changes the rest. Add DOI… or a DOI typed in Edit Details… looks it up, and the details it finds, its kind among them, replace the document's.

File > Open… (⌘O) opens any PDF in a tab, as Preview does, and so do a PDF opened with Paper from Finder (Open With, or a double click once Paper is the default for PDFs), a PDF dropped on the Dock icon, a PDF on the command line, and a PDF dropped on a PDF tab. One file never makes two items: a file the library copied a document from opens that document even after it was compiled again, and a file the library has byte for byte opens its paper. A document's copy in the library follows its original: when Paper starts, when its window comes to the front, when the document opens, and every 400 ms while its tab is open, a draft compiled again replaces the copy, and its tab, card picture, highlights, and notes stay with it. A copy changes only to a complete PDF, an original that is gone leaves the copy as it is, and a paper's copy never changes. Two opens of one file at once, or an import or a drop of a file the library has, end the same way. Any other file is added as a document named after the PDF's title metadata, or its file name when the metadata has no real title, with a toast "Added as a document" and Rename…. A drop on the library still adds and identifies the PDF. File > New Document… (⌥⌘N) opens a form with the PDF row first, then Title, Authors, and Year; picking or dropping a PDF fills an empty title the same way, and only the title is required.

Paper lists itself for PDFs without taking them from the system's viewer: macOS shows it under Open With (Get Info > Change All makes it the default), Linux desktops list it for `application/pdf`, and on Windows each launch writes the "Open with" keys under the current user.

### Detail panel

The selected paper's title in display text, set in the serif, authors in prose text, venue line "NeurIPS · 2020" in muted small text, the DOI as an accent colored link with an external link icon, then a row of two buttons: "Copy BibTeX" and "Cite" (copies the APA reference, as rich text with its italics and as plain text). The PDF is opened from its row in the PDF section. For a paper with a PDF, that section says where it is: "Original file", the file the user opened, dropped, imported, or attached, while Paper knows it ("moved or deleted", struck through, once it is gone), then "Copy in library", the copy the reader opens. Each has its name in body text, its folder in muted small text with "~" for the home folder that loses its start when long, and two small buttons: Copy Path and Show in Finder (File Explorer on Windows, File Manager on Linux). Show in Finder and Copy PDF Path in the paper's menu use the original while it exists, else the copy. When the PDF is in the library more than once, as files opened before Paper matched them were, a quiet card above the buttons says so and offers Merge Duplicates…; File > Merge Duplicate PDFs… and the palette do the same for every such PDF. A dialog asks first, then the copy added first keeps the highlights, notes (joined with a rule), tags, collections, favorite, and reading position of the others, which leave the library; no PDF file is deleted. Below are sections with section headers and hairline dividers, 16 px apart: Abstract, Attachments (file rows with size), Tags (22 px chips plus a "+" chip; each chip is filled with its tag's color at 16% behind the name, which is set in the same color made 45% darker in Light Mode and 35% lighter in Dark Mode so every color reads as text, and its dot opens a popover with the tag colors as 16 px dots, the current one ringed in the accent color), and Notes (a quiet card that opens the note editor on click). A "⋯" menu at the end of the button row holds Copy DOI, Copy Citation Key, Export BibTeX…, Edit Metadata…, Open Publisher Page, Retry Lookup, Attach PDF…, Reveal PDF in Finder, and Delete. The Details section lists the paper's citation key, and the metadata editor has a Citation key field; clearing it makes a new key from the metadata. With several papers selected, the panel offers Copy BibTeX, Cite, Export BibTeX…, and Delete for all of them.

The citation commands act on the list's selection, or on the paper in front while a PDF tab is. They are in the Paper menu (Copy BibTeX, Copy APA Citation, Copy Citation Key), in the paper list's context menu with Export BibTeX…, and Export BibTeX… is in the File menu. A collection's context menu in the sidebar exports the papers directly in it to a .bib file named after the collection; a single paper's file is named after its key. Each copy or export confirms with a toast, and an export's toast has Show to reveal the file in Finder.

Topic tags are ordinary tags, listed in the Tags group and on the chips with the tags the user types. When Jev tags a paper that was just added, a toast with the paper's title says which tags were added, such as "Tagged GNSS spoofing, GNSS, and Inertial navigation"; that toast's message may take a second line so no tag is cut off, and the toast keeps the capsule's 20 px corner radius when it grows. Paper > Tag with Topics and the paper list's context menu ask Jev again for the paper in front or the selected papers, and one toast reports what was added. The Settings window has a Jev API key field with an Edit Topics… button that opens a sheet listing each topic's name and description, with Add Topic, a remove button on each row (the round 28 pt icon button of the reader's controls), Cancel, and Save. Below it, a Send crash reports toggle with the same explanation as the system alert that asks the question the first time Paper.app runs. The Settings window is resizable, with a toolbar of two tabs: General holds the fields above, and Appearance holds two font pickers, Title font (paper titles in the list, tabs, inspector, and toasts; New York by default) and Interface font (everything else; San Francisco by default), each listing the system font first and then every installed family, with a preview of a paper's title and metadata line. A change applies at once in every open window and is kept for every library. Icons and code keep the system fonts.

### Reader tab

The reader fills the center of its tab. The detail panel is hidden while the tab is in front; the PDF's annotations and the paper's note are views of the sidebar.

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  ▯⌄ │ All Papers  ▥ │ <PDF title> ✕                                    │ toolbar
│           │    ( ‹ ›  3 of 12  − 110% +  ↔  🖍 🗒  🔍 )   floating glass       │
│ Pages,    │                                                                  │
│ Contents, │ page canvas on the window background, pages centered              │
│ Annota-   │                                                                  │
│ tions, or │                                                                  │
│ Notes     │                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
```

The reader has no toolbar row of its own: its controls float in one capsule, 34 px tall with 22 px buttons, centered 16 px below the toolbar. On macOS 26 and later the capsule is regular Liquid Glass with a light frost of the window background at 25%, so the page shows through and the controls stay readable over dense text. A 1 px white rim, brightest at the top, and a shadow drawn only outside the capsule, with a thin dark edge, keep the glass visible on a white page in both appearances; before macOS 26 it is styled like the toasts (an opaque capsule with a hairline border and a soft shadow). The selection toolbar uses the same glass. The first page starts a page gap under the capsule, and jumps to a page, a link's destination, or a search match land just under it, so the capsule never covers what the reader went to. From left to right it holds Back and Forward after following a link (Back shows the page it returns to, such as "‹ p. 3"), the current page "3 of 12", zoom out, the zoom percentage, zoom in, and the "Fit width" toggle, then Highlight selection and Add note, then Find. While a note is being placed the page label reads "Click where the note goes" and the note button stays tinted. The thumbnail strip is the Pages view of the sidebar. The canvas is the window's background, as in Preview, pages are white with a hairline border and no shadow, continuous vertical scrolling, zoom from 50% to 400% around the cursor with ⌘ and scroll or pinch and around the middle of the view with the keys and buttons, and ⌘0 for fit width. Pages narrower than the view sit in its middle. Each scroll gesture keeps the axis it begins on, as in Preview: it moves the pages sideways only when it is clearly sideways and the zoom makes them wider than the view, which then also shows a horizontal scroll bar.

Side by side: a tab shows one PDF or two panes, with two PDFs or two places in one. Split Right (⌘\, the split button at the end of the tab bar, or a tab's context menu) shows the PDF twice. Another PDF opens beside the one being read with ⌘Return on the library's selected paper or on a paper in the command palette, with Open Beside in a paper's or a tab's context menu, from the split button's menu, which lists the open PDFs, or by dragging its tab onto either half of the pages, which tints in the accent color. ⌘-click on a link inside the PDF shows its destination beside, and the pane with the link stays in use; the link's tooltip says so. A PDF has one tab, so one opened beside another leaves its own tab, and one that loses its place in a split gets a tab again. The tab of a split shows the two-column icon and both titles, once when both panes show one PDF.

One pane is in use. The keys, the menus, the palette, the sidebar, the highlight bar, and Present act on it; its controls show at full strength and its title in the text color, while the other pane's controls are at 60% until the pointer is over them and its title is muted. A click in a pane or on its title puts it in use, and so does ⌥⌘\ (F6 on Windows and Linux). Each pane has its own page, zoom, Back and Forward, and search. A pane starts at fit width, and the zoom and sideways scroll from before the split come back when it ends, unless the user zoomed since. A highlight made, recolored, or removed in one pane changes in the other when both show the PDF. The line between the panes is a hairline that a drag moves and a double click centers; a pane keeps at least 240 px, and in a window too narrow for that the panes are equal. A search field narrower than 200 px shows the match count as "3/97". ⌘W closes the pane in use, and the tab's close button closes both. The split button's menu also has Swap Panes and Separate into Tabs. Splits are not remembered across launches.

Selection and markup: dragging over text draws the selection in a translucent accent blue. Releasing shows a floating toolbar 8 px above the selection with five color dots (yellow, green, blue, pink, purple), highlight, underline, strikethrough, note, and a "Copy" text button. Clicking a color applies the last used markup kind in that color. Text has one layer of color: a color on a selection inside a highlight recolors the whole highlight, and one on a selection that goes past a highlight, or touches several, makes them and the selected text one highlight in that color, with their comments joined in the order of the text. A click on a highlight, where the pointer is a hand, shows the toolbar with the highlight's color ringed and a red trash button that removes it, along with any copies in the same color under it. A selection that touches highlights has the trash button too, after Copy, and it removes all of them. Backspace or Delete does the same as the button. A highlight without a comment goes at once; for one with a comment, a dialog shows the comment and asks first. A highlight is one felt tip stroke per line, like the highlights in Amp: the long edges waver by about a pixel, the ends slant, the ink is darker where the pen was put down and lifted, and a few fibers run dry at the right end. Its color multiplies with the page, so text stays black and sharp on white, cream, and shaded pages; on a dark fill the stroke is laid over the page at 45%, and the light text shows through. A sticky note shows a 20 px icon in the margin and opens a small popover for the comment. The sidebar's Annotations view lists every highlight and sticky note of the PDF as cards in page order, top to bottom on each page: a white card with a hairline border and 8 px radius, a 3 px bar in the annotation's color at the leading edge, the quoted text (up to six lines), the comment in italics, and a muted line with the kind's icon and "Page 4". Hovering a card darkens it and shows "Add a comment…" on a highlight without one. Clicking a card scrolls the page so the annotation sits just below the reader's controls and marks the card with the accent tint and outline, and Back returns, as after a link; clicking a highlight or a note on the page marks its card and scrolls the list to it. Clicking a comment edits it in place; Return or leaving the field saves it, Escape cancels, and the edit is undoable. A card's context menu edits the comment or removes the annotation. With no annotations the view reads "No annotations yet. Select text to highlight it, or add a note." in muted text. The sidebar's Notes view holds the paper's one Markdown note, the same note as the inspector's Notes section: a plain editor in a white card, autosaved after a short pause, and a Preview button (⌥⌘P) that shows it rendered, with headings, paragraphs, bullet, numbered, and task lists, quotes, fenced code, rules, and inline emphasis, code, and links. Whether the note shows rendered is shared by all PDFs and remembered. Switching between the reader and the library saves the note at once, so the inspector and the sidebar always show the same text. The export button at the end of the Annotations heading saves a copy of the PDF with its highlights, notes, and text boxes in it, for other apps. It shows once the PDF has one of them. Export PDF with Annotations… in the File menu, a paper's context menu, and the command palette does the same. The save dialog starts in Documents with "<title> (annotated).pdf", and a notification then says what the copy holds; a click on it shows the file. Find lives in the reader's controls: a search button at the capsule's end, after a divider. Clicking it or ⌘F grows the capsule (the content animation of the toasts): the button opens into a 240 px field in a quiet well, with the match count ("3 of 97", "No matches") at its trailing end, then Previous and Next, which are disabled with no matches, and Done. ⌘F with a one line selection finds that text; otherwise the last search comes back, and ⌘F again puts the keyboard back in the field. Matches are found case and diacritic insensitive as the user types, every match is marked on the pages, and the current one is selected. Return and ⌘G go to the next match, ⇧Return and ⇧⌘G to the previous one, and Escape or Done closes the search, clears the marks, and shrinks the capsule; the text stays for next time. Leaving the field empty for another part of the window closes it too, and ⌘G with the search closed opens it again. Each PDF tab keeps its own search. When the grown capsule is wider than the reader less 16 px on each side, the zoom controls step aside until there is room again. In the library tab ⌘F opens the search palette.

Text boxes: the user can write on a page, in the margin or anywhere else, and the text is part of the page as it scrolls and zooms. The text button in the controls, after the pin button, or ⌃⌘T (Ctrl+Shift+T on Windows and Linux) turns on a crosshair for one click, and Escape ends it. The click puts an empty box there with the caret in it: 170 pt wide, or as wide as the room to the page's edge. The text is handwriting in felt tip, like the highlights: Mansalva, which has all Vietnamese letters, at 10.5 pt on 15.5 pt lines, so its letters are about as high as a paper's 10 pt text. It wraps at the box's width, and has no fill. A selected box has a 1 px outline in the accent color, a small handle at its right edge that sets the width, and the floating toolbar above it, with five colors (blue, red, green, purple, black; the last one picked is the next box's) and the red trash button. On a dark fill the text shows lighter. A pointer over a box is a hand and shows a faint outline. A click selects a box, a drag moves it on its page, and a click on the selected box, a double click, or Return edits the text. Escape ends typing and keeps the box selected; a click elsewhere or ⌘Return ends it too. While the caret is in a box, Backspace and Delete only edit its text; on a selected box they delete it, after the same dialog as for a highlight with a comment. A box left empty is gone. Typing is saved after a short pause, and at once when the box, the tab, or the app closes. The sidebar's Annotations view lists text boxes with the highlights, and they show in pinned boxes too.

Pinned boxes: a box dragged around a figure, a table, or an equation stays over the pages while they scroll, as if that piece were cut out of the page, so the text can be read without jumping back to the figure. The pin button in the controls or ⇧⌘B turns on a crosshair for one drag, and Escape ends it; ⌘ and a drag (Ctrl elsewhere) draws a box at any time, while a ⌘-click still follows a link. The box is drawn with a hairline in the accent color and a light accent tint. On release the piece flies from the page to its place in 150 ms: down the reader's right edge, then down the left one, in the first spot that covers no other panel, as wide as the box is on the page but at most 42% of the reader's width and half its height. A panel is the box and nothing around it: no title bar and no margin, only a hairline border, a 6 px radius, and a soft shadow that lift it off the page. While the pointer is on it, a small group of buttons shows inside its top right corner: the page ("Page 3", which jumps there, and Back returns), the picture's zoom once it is zoomed (a click shows the whole box again), and Unpin. A drag anywhere on the picture moves the panel, and a press brings it to the front. Its corners resize it, always in the box's shape. ⌘ and scroll or a pinch zooms the picture around the pointer, up to 400% or as far as one 12 megapixel bitmap stays sharp; a zoomed picture moves with a scroll, and until then a scroll over a panel scrolls the pages. Highlights and search matches show in the picture too. Panels stay 16 px inside the reader and 8 px under its controls, and keep their share of the free room when the reader changes size, so a panel at the right edge stays there, and one too big for the reader shows smaller until there is room again. Pins are saved for each PDF with the machine's settings, not in the library, and come back with their places and sizes when the PDF opens again.

## Typography

Text has six steps. Each sets its size and its line height together, so a font the user picks in Settings cannot change the height of a row.

| Step | Size and line height | Use |
|---|---|---|
| `text_label` | 11 / 16 px medium | Section headers, the names of the Settings panes, page numbers in the thumbnail strip |
| `text_small` | 12 / 16 px | Metadata, counts, captions, hints, chips, highlights in the sidebar, the reader's controls |
| `text_body` | 13 / 18 px | Rows, tabs, menus, buttons, fields, and paper titles in cards, lists, and the palette |
| `text_prose` | 13 / 20 px | Text over several lines: abstracts, notes, authors, and questions in dialogs |
| `text_title` | 15 / 20 px | The one main line of a floating panel: the palette's field, the Add by DOI field, a work's title |
| `text_display` | 20 / 26 px | The paper title in the detail panel, and the page number typed while presenting |

Paper titles are set in the serif at the step of the place they are in. Section headers are label text in muted color, written in title case ("Collections", never "COLLECTIONS"), with no letter spacing. Hierarchy comes from color and weight before size: a second line is small text in muted color, not a smaller step of its own.

Both fonts are bundled under the SIL Open Font License. On macOS they ship in the app bundle and are registered through `ATSApplicationFontsPath` in `Info.plist`, so the same files render on every platform. Numbers in tables use tabular figures. Text is never scaled fractionally; sizes are chosen so that at 1x and 2x the glyphs land on whole pixels.

## Color

Light theme is the default and the only theme in the MVP. A dark theme uses the same structure with inverted neutrals and is scheduled after 1.0.

| Token | Value | Use |
|---|---|---|
| bg.canvas | #FBFAF7 | center background |
| bg.sidebar | #F4F2EE | sidebar and thumbnail strip |
| bg.panel | #FFFFFF | detail panel, cards, table rows |
| bg.reader | #EFEDE8 | reader page canvas |
| border | #E6E2DB | all hairlines |
| text.primary | #1E1D1A | titles and body |
| text.secondary | #5F5B54 | authors, metadata |
| text.muted | #8E8A82 | labels, placeholders |
| accent | #2F4A7A | selection text, links, primary button, active tab |
| accent.tint | #E8EEF8 | selected row and selected sidebar item background |
| selection | #2F4A7A at 22% | text selection on the page |
| highlight.yellow | #FFE58A | |
| highlight.green | #CFE8B8 | |
| highlight.blue | #BFD9F2 | |
| highlight.pink | #F7C6D0 | |
| highlight.purple | #DCCBEE | |
| danger | #B4473A | delete confirmations |
| tag.red | #D25F55 | |
| tag.orange | #DE8A3E | |
| tag.yellow | #D9AE36 | |
| tag.green | #67A55A | |
| tag.teal | #3E9A92 | |
| tag.blue | #4F87C9 | |
| tag.purple | #8C6CC6 | |
| tag.pink | #D3699A | |

The tag colors are the highlight hues plus red, orange, and teal, deep enough that a 10 px dot stands out in Light and Dark Mode. A new tag gets the tag color that the fewest tags have, so tags look different without the user picking; ties go through the palette in steps of three (red, green, purple, orange, teal, pink, yellow, blue), so the first tags are far apart in hue. Tags made before tags had colors get theirs the same way when the library opens. The user changes a tag's color from its context menu in the sidebar or from the dot on its chip in the detail panel, and the color shows everywhere the tag does. Each theme in `themes.json` has its own color for each of these eight names under `tags`, and a tag shows in that color everywhere: a Green tag is the theme's green. Red, yellow, green, teal, blue, and purple are the theme's base colors where those have that hue; the others come from the scheme's published palette, or from between two of its colors where it has none. The values in the table are what the library stores. Colors are stored by hex with the tag, so a tag keeps its color across launches, and removing a tag from its last paper deletes it with its color.

## Spacing and shape

Every margin, padding, and gap is one of six steps. The library view adds 32 px around the cards, 28 px between them, and 34 px between their rows.

| Step | Size | Use |
|---|---|---|
| `HAIR` | 2 px | Between a title and its second line |
| `TIGHT` | 4 px | Between the detail panel's chips, and between small parts of one thing |
| `SNUG` | 6 px | Between the sidebar's tag chips, and above and below the lines of a row that holds several |
| `GAP` | 8 px | Between an icon and its label, two buttons, or a header and its content |
| `INSET` | 12 px | Inside a card or a floating panel |
| `PADDING` | 16 px | From a pane's edge to its text, and between its sections |

| Part | Height |
|---|---|
| Small button, chip, reader control | 22 px |
| Menu row | 24 px, with 2 px between rows |
| Sidebar row, tab | 28 px |
| Button and field in a dialog | 30 px |
| List row | 32 px |
| Reader controls, selection toolbar | 34 px |
| Settings row, palette command | 36 px |
| Palette and Add by DOI field | 48 px |
| Palette paper, always with two lines | 52 px |

Corners are 6 px on rows, tabs, controls, and menu rows, 8 px on cards and panels, and 12 px on the palette and the Add by DOI popup. Chips have full radius. Icons are 14 px beside body text and in menus, 12 px beside small text, and 16 px in the palette, stroke based, in the muted text color.

The command palette is 680 × 440 px whatever it lists, and at most three fifths of the window's height. The Add by DOI popup has the same width, field, and place, so switching between them keeps the field still.

Borders are 1 physical pixel, so at 2x scale the border width is 0.5 logical px. There are no drop shadows except under popovers and the floating selection toolbar, which use a 1 px border plus a soft 8 px shadow at 8% black.

## States

Every interactive element has hover (background 3% darker), pressed (6% darker), focused (2 px accent ring outside the element, visible only for keyboard focus), and disabled (50% opacity) states. Empty states have a short sentence in text.muted and one action, for example "No papers yet. Paste a DOI above to add one." Loading states use a thin 2 px accent progress line at the top of the row or panel that is loading, never a spinner over content. Errors appear as a toast at the bottom right with one line of text and a "Retry" action when retrying is possible.

## Keyboard

| Action | macOS | Windows and Linux |
|---|---|---|
| Open a PDF | ⌘O | Ctrl+O |
| Add paper by DOI | ⌘L | Ctrl+L |
| New document | ⌥⌘N | Ctrl+Alt+N |
| Command palette | ⌘K | Ctrl+K |
| Open selected paper | Enter | Enter |
| Open selected paper beside the PDF read last | ⌘Return | Ctrl+Enter |
| Split right | ⌘\ | Ctrl+\ |
| Switch pane | ⌥⌘\ | F6 |
| Close pane, or tab without a split | ⌘W | Ctrl+W |
| Next and previous tab | ⌘⇧] and ⌘⇧[ | Ctrl+Tab and Ctrl+Shift+Tab |
| Add to or remove from favorites | ⌘D | Ctrl+D |
| Toggle sidebar, detail panel | ⌘B, ⌥⌘B | Ctrl+B, Ctrl+Alt+B |
| Hide or show the sidebar in a PDF tab | ⌥⌘1 (and ⌘B) | Ctrl+Alt+1 |
| Sidebar views: Pages, Contents, Annotations, Notes | ⌥⌘2, ⌥⌘3, ⌥⌘4, ⌥⌘5 | Ctrl+Alt+2 to 5 |
| Find in document | ⌘F | Ctrl+F |
| Note preview in the sidebar's Notes | ⌥⌘P | Ctrl+Alt+P |
| Next and previous match | ⌘G and ⇧⌘G | F3 and Shift+F3 |
| Highlight, underline, strikethrough selection | ⌘⇧H, ⌘⇧U, ⌘⇧S | Ctrl+Shift+H, U, S |
| Remove the clicked highlight or text box, or the highlights in the selection | ⌫ or ⌘⌫ | Backspace or Delete |
| Add sticky note (then click where it goes) | ⌃⌘N, because ⌘⇧N is New Collection | Ctrl+Shift+N |
| Pin a box over the pages (then drag it; or ⌘ and a drag) | ⇧⌘B | Ctrl+Shift+B |
| Add a text box (then click where it goes) | ⌃⌘T | Ctrl+Shift+T |
| Edit the selected text box | Return | Enter |
| Back and forward after following a link | ⌘[ and ⌘] | Alt+Left and Alt+Right |
| Copy BibTeX, copy citation | ⌥⌘B, ⌘⇧C | Ctrl+Alt+B, Ctrl+Shift+C |
| Export BibTeX | ⌘⇧E | Ctrl+Shift+E |
| Zoom in, out, fit width | ⌘+, ⌘−, ⌘0 | Ctrl++, Ctrl+−, Ctrl+0 |

## Implementation notes

`crates/paper-app` builds the UI with GPUI and gpui-component, through gpui-kit, on macOS, Windows, and Linux. Paper's own views are GPUI elements: the title bar with the tabs (`workspace.rs`), the sidebar, the paper cards in justified rows (`cards/`), the reader (`reader.rs`), the floating highlight bar (`markup.rs`), and the inspector (`inspector.rs`). gpui-component supplies the buttons, text inputs, selects, scroll bars, and the title bar, and the Settings window (`settings.rs`) is built from them.

The shared sizes are named constants in the `metrics` module of `crates/paper-app/src/theme.rs`, such as `SIDEBAR_WIDTH`, `TITLE_BAR_HEIGHT`, `CARD_RADIUS`, and `PAGE_GAP`, with the spacing steps at its top. The text steps are the methods of `TypeScale` in the same file, and `section_header` draws every section header. A view sets text with a step, never with `text_size`; the letter that stands in for a missing card picture is the one exception. Views read colors from gpui-component's theme (`cx.theme()`). A size that only one view uses stays in that view.

`theme.rs` sets gpui-component's theme colors from the system. On macOS it reads the accent color the user picked in System Settings, and on Windows and Linux it uses macOS's default blue. It follows the window's Light or Dark appearance, applies the colors again when the appearance changes, and gives the text, separators, fills, and selection AppKit's documented values for that mode. On macOS the window background is blurred behind the clear title bar and sidebar. Paper titles use the system serif (New York on macOS, Georgia on Windows, and DejaVu Serif on Linux), and the rest uses the system interface font, unless the user picks other fonts in Settings. gpui-component sizes its menus, buttons, fields, and dialogs in rems, with their text at 0.875 rem. `REM_SIZE` in `metrics` is 13 / 0.875 px, so that text is 13 px like Paper's own (`TEXT_SIZE`), and a menu matches the sidebar beside it. Change the two together.

`paper-app --capture <png>`, in a build with the `capture` feature, saves a screenshot of the window after its first frames, to compare a screen state with the mockups in `docs/design/`. It draws only GPUI's scene, so the blur, the traffic lights, and the menus are not in it. `gpui-smoke.yml` also takes screenshots of the packaged app on Linux and Windows.
