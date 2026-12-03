import AppKit
import SwiftUI

/// Every size, color, font, and duration the views use, defined once.
///
/// Colors are the system's semantic colors, so the app follows Light and Dark
/// Mode and the user's accent color like any first party Mac app. Fonts
/// follow the user's choice in Settings > Appearance; see `Font`.
@MainActor
enum Theme {
    enum Size {
        static let windowWidth: CGFloat = 1180
        static let windowHeight: CGFloat = 760
        static let windowMinWidth: CGFloat = 760
        static let windowMinHeight: CGFloat = 440

        static let sidebarWidth: CGFloat = 220
        static let sidebarMinWidth: CGFloat = 180
        /// Room for annotation cards and the note in a PDF's sidebar.
        static let sidebarMaxWidth: CGFloat = 400
        static let inspectorWidth: CGFloat = 340
        static let inspectorMinWidth: CGFloat = 280
        static let inspectorMaxWidth: CGFloat = 520
        static let listMinWidth: CGFloat = 320

        /// The ⌘P search palette.
        static let paletteWidth: CGFloat = 600
        static let paletteFieldHeight: CGFloat = 56
        static let paletteRowHeight: CGFloat = 48
        static let paletteSectionHeight: CGFloat = 28
        static let paletteVisibleRows = 8
        static let paletteMaxResults = 30
        static let paletteRadius: CGFloat = 16
        /// Where the palette's top edge sits, as a fraction of the window height.
        static let paletteTopFraction: CGFloat = 0.16
        /// Room for the selection bar before a row's text.
        static let paletteRowInset: CGFloat = 24
        static let paletteSelectionBar: CGFloat = 3
        /// Key hints and the action badge in rows.
        static let paletteBadgeSize: CGFloat = 20
        /// The strip above the list that names the active search filter.
        static let filterBarHeight: CGFloat = 32

        static let padding: CGFloat = 16
        static let gap: CGFloat = 8
        static let smallGap: CGFloat = 4
        static let iconSize: CGFloat = 16

        /// Two line paper rows: title and metadata.
        static let rowHeight: CGFloat = 52
        static let rowInset: CGFloat = 12
        /// The paper's preview at the start of its row: its whole first
        /// figure fitted inside, or the first letter of its title. Wider than
        /// tall, because most figures are.
        static let rowPreviewWidth: CGFloat = 56
        static let rowPreviewHeight: CGFloat = 40
        /// White space between a fitted figure and the tile's edge.
        static let rowPreviewInset: CGFloat = 4
        static let previewRadius: CGFloat = 6
        /// The larger preview at the top of the inspector.
        static let inspectorPreviewMaxHeight: CGFloat = 200
        static let inspectorLetterHeight: CGFloat = 96
        /// The longer side of a cached figure image, in pixels: enough for
        /// the inspector at 2x.
        static let previewPixels: CGFloat = 720
        /// A small figure is drawn at most this many pixels per point.
        static let previewMaxScale: CGFloat = 4
        static let rowTrailingWidth: CGFloat = 56
        static let statusIndicatorSize: CGFloat = 14
        static let sidebarRowHeight: CGFloat = 28
        static let sidebarGroupHeight: CGFloat = 24
        static let sidebarBadgeMinWidth: CGFloat = 20
        static let sidebarFooterHeight: CGFloat = 36
        static let tagDotSize: CGFloat = 10
        /// The dot inside a tag chip, which opens the tag's colors.
        static let tagChipDotSize: CGFloat = 8

        static let popoverWidth: CGFloat = 360
        static let welcomeWidth: CGFloat = 520
        static let welcomeHeight: CGFloat = 420
        /// The Settings window opens at this size; the user may resize it
        /// down to the minimum.
        static let settingsWidth: CGFloat = 520
        static let settingsHeight: CGFloat = 520
        static let settingsMinWidth: CGFloat = 420
        static let settingsMinHeight: CGFloat = 280
        /// The sheet that edits a paper's fields or takes a new paper's.
        static let metadataEditorWidth: CGFloat = 520
        static let metadataEditorHeight: CGFloat = 640
        /// The sheet that edits the library's topic list.
        static let topicsEditorWidth: CGFloat = 520
        static let topicsEditorHeight: CGFloat = 560
        /// The title and subtitle at the start of the toolbar, placed where
        /// the system puts its own: baselines from the top and between lines.
        static let windowTitleHeight: CGFloat = 32
        static let windowTitleBaseline: CGFloat = 14
        static let windowSubtitleBaseline: CGFloat = 14
        static let windowTitleInset: CGFloat = 3.75
        /// The tabs sit in a track as tall as the title and subtitle, one
        /// per open PDF after the Library tab.
        static let tabTrackHeight: CGFloat = windowTitleHeight
        static let tabTrackInset: CGFloat = 2
        static let tabHeight: CGFloat = tabTrackHeight - tabTrackInset * 2
        /// The narrowest a crowded tab gets: its icon and padding.
        static let tabMinWidth: CGFloat = 36
        /// Narrower than this, a tab shows only its icon.
        static let tabCompactWidth: CGFloat = 100
        static let tabPadding: CGFloat = 10
        static let tabSpacing: CGFloat = 2
        static let tabCloseSize: CGFloat = 16
        /// A pinned tab's letter tile, the size of a tab icon.
        static let tabPinnedRadius: CGFloat = 4
        /// The star at the end of a paper's title line: a round target
        /// around a 12 pt symbol.
        static let favoriteButtonSize: CGFloat = 20
        static let favoriteSymbolSize: CGFloat = 12
        /// How far the sidebar's lists and a PDF's table of contents travel
        /// as one replaces the other.
        static let sidebarSlide: CGFloat = 24
        /// A table of contents entry counts as on screen when it starts this
        /// far below the top of the view, in PDF points.
        static let outlinePositionSlop: CGFloat = 8
        /// The sidebar's page strip, measured from Preview's: each page fills
        /// the sidebar's width less these insets, with its number under it,
        /// and the current page sits on a rounded selection highlight.
        static let thumbnailHighlightInset: CGFloat = 16
        static let thumbnailHighlightRadius: CGFloat = 8
        /// Between the highlight's edges and the page image.
        static let thumbnailInset: CGFloat = 6
        static let thumbnailTopInset: CGFloat = 8
        static let thumbnailCornerRadius: CGFloat = 4
        /// Room for the number under the page, inside the highlight.
        static let thumbnailLabelHeight: CGFloat = 21
        /// Between one page's highlight and the next.
        static let thumbnailRowGap: CGFloat = 10
        /// The find field in the reader's controls, with the match count
        /// ("128 of 340") inside it.
        static let findFieldWidth: CGFloat = 240
        /// The reader's floating controls, over the top of the page.
        static let readerBarInset: CGFloat = 16
        static let readerBarButton: CGFloat = 28
        /// Inside the capsule's ends and inside each button.
        static let readerBarPadding: CGFloat = 6
        static let readerBarSpacing: CGFloat = 2
        /// Room for "100%" and "12 of 340" so the bar keeps its width.
        static let readerBarZoomWidth: CGFloat = 48
        /// Reader zoom limits and step, as PDFKit scale factors.
        static let minZoom: CGFloat = 0.5
        static let maxZoom: CGFloat = 4
        static let zoomStep: CGFloat = 1.25
        /// The floating markup toolbar over a selection or a highlight.
        static let markupBarHeight: CGFloat = 36
        static let markupBarPadding: CGFloat = 8
        static let markupBarRadius: CGFloat = 8
        /// Space between the toolbar and the text it belongs to.
        static let markupBarOffset: CGFloat = 8
        static let markupDotSize: CGFloat = 16
        /// The dot's hit area, larger than the dot.
        static let markupDotTarget: CGFloat = 24
        static let markupRingWidth: CGFloat = 2
        static let markupButtonHeight: CGFloat = 24
        static let markupButtonPadding: CGFloat = 8
        /// A sticky note's icon on the page, in PDF points.
        // The card that shows what a citation or a references entry cites.
        static let referenceCardWidth: CGFloat = 340
        static let referenceCardPadding: CGFloat = 12
        static let referenceCardRadius: CGFloat = 10
        static let referenceBadgeHeight: CGFloat = 18
        static let referenceBadgePadding: CGFloat = 6
        static let referenceTitleLines = 3
        static let referenceTextLines = 4
        /// Space between the card and the citation it belongs to.
        static let referenceCardOffset: CGFloat = 6
        /// How far the tint behind a hovered citation or entry reaches past
        /// its text, and its corners.
        static let referenceTintOutset: CGFloat = 2
        static let referenceTintRadius: CGFloat = 3
        static let noteIconSize: CGFloat = 20
        static let noteEditorWidth: CGFloat = 280
        static let noteEditorHeight: CGFloat = 120

        /// The outline around the list while PDFs are dragged over it.
        static let dropRingWidth: CGFloat = 2

        static let chipRadius: CGFloat = 6
        static let cardRadius: CGFloat = 8
        static let noteMinHeight: CGFloat = 120
        /// The reader's annotation cards: a color bar at the leading edge,
        /// the quote cut off after a few lines.
        static let annotationBarWidth: CGFloat = 3
        static let annotationCardPadding: CGFloat = 12
        static let annotationQuoteLines = 6
        /// TextEditor insets its text by the line fragment padding.
        static let textEditorInset: CGFloat = 5
        /// Room for a list's bullet or "10." in the rendered note.
        static let listMarkerWidth: CGFloat = 16
    }

    @MainActor enum Color {
        static let text = NSColor.labelColor
        static let secondaryText = NSColor.secondaryLabelColor
        static let tertiaryText = NSColor.tertiaryLabelColor
        static let selectedText = NSColor.alternateSelectedControlTextColor
        static let accent = NSColor.controlAccentColor
        static let separator = NSColor.separatorColor
        static let listBackground = NSColor.controlBackgroundColor
        /// The bar above the list that names the search filter.
        static let filterBarBackground = NSColor.windowBackgroundColor
        static let warning = NSColor.systemOrange
        static let danger = NSColor.systemRed
        /// A tag whose stored color is not one `NSColor(hexString:)` reads.
        static let defaultTag = NSColor.systemGray

        static let swiftUIText = SwiftUI.Color(nsColor: text)
        static let swiftUISecondaryText = SwiftUI.Color(nsColor: secondaryText)
        static let swiftUITertiaryText = SwiftUI.Color(nsColor: tertiaryText)
        static let swiftUIAccent = SwiftUI.Color.accentColor
        static let swiftUIWarning = SwiftUI.Color(nsColor: warning)
        static let swiftUIDanger = SwiftUI.Color(nsColor: danger)
        static let swiftUICard = SwiftUI.Color(nsColor: .quaternarySystemFill)
        static let swiftUISeparator = SwiftUI.Color(nsColor: separator)
        /// The canvas around the pages in the reader.
        static let readerBackground = NSColor.underPageBackgroundColor
        /// The tab track, the raised active tab, and the other tabs' fills.
        static let tabTrack = NSColor.labelColor.withAlphaComponent(0.05)
        static let tabSelected = NSColor.controlBackgroundColor
        static let tabHover = NSColor.labelColor.withAlphaComponent(0.06)
        static let tabPressed = NSColor.labelColor.withAlphaComponent(0.1)
        /// The page strip: a page's paper behind its image while it draws,
        /// and the current page's highlight, matched to Preview's.
        static let thumbnailPage = NSColor.white
        static let thumbnailHighlightShade = perAppearance(.labelColor, opacity: Opacity.thumbnailHighlightShade)
        static let thumbnailHighlightTint = perAppearance(.controlAccentColor, opacity: Opacity.thumbnailHighlightTint)
        /// Find matches on the page; the current one is the selection.
        static let findMatch = NSColor.findHighlightColor
        static let referenceTint = NSColor.controlAccentColor.withAlphaComponent(Opacity.tint)
        static let swiftUIReferenceBadge = SwiftUI.Color(nsColor: NSColor.labelColor.withAlphaComponent(0.08))
        static let swiftUIReaderBackground = SwiftUI.Color(nsColor: readerBackground)
        /// Toasts: an opaque capsule, white in Light Mode, with a gray close button.
        static let swiftUIToastBackground = SwiftUI.Color(nsColor: .controlBackgroundColor)
        static let swiftUIToastTrack = SwiftUI.Color(nsColor: NSColor.labelColor.withAlphaComponent(0.1))
        static let swiftUIToastClose = SwiftUI.Color(nsColor: NSColor.labelColor.withAlphaComponent(0.06))
        static let swiftUIToastCloseHover = SwiftUI.Color(nsColor: NSColor.labelColor.withAlphaComponent(0.1))
        static let swiftUIToastClosePressed = SwiftUI.Color(nsColor: NSColor.labelColor.withAlphaComponent(0.16))
        /// Hover and pressed fills of small icon buttons, such as the
        /// favorite star and the markup toolbar's buttons.
        static let controlHover = NSColor.labelColor.withAlphaComponent(0.06)
        static let controlPressed = NSColor.labelColor.withAlphaComponent(0.12)
        static let swiftUIControlHover = SwiftUI.Color(nsColor: controlHover)
        static let swiftUIControlPressed = SwiftUI.Color(nsColor: controlPressed)
        /// The ring around a color dot under the pointer.
        static let swiftUIDotHoverRing = SwiftUI.Color(nsColor: NSColor.labelColor.withAlphaComponent(0.25))
        static let swiftUIPanel = SwiftUI.Color(nsColor: .controlBackgroundColor)
        /// Keeps text on the palette's glass readable over busy windows. Built
        /// per appearance: `withAlphaComponent` on a system color keeps the
        /// shade of the appearance it first ran in, so a palette first shown
        /// in Dark Mode stayed dark, and looked gray, in Light Mode.
        static let paletteTint = perAppearance(.windowBackgroundColor, opacity: Opacity.glassTint)
        /// A light frost on the reader's floating controls, so their icons
        /// stay readable over dense page text and the page still shows
        /// through.
        static let floatingGlassTint = perAppearance(.windowBackgroundColor, opacity: Opacity.floatingGlassTint)

        /// A system color at an opacity, resolved again in each appearance.
        private static func perAppearance(_ base: NSColor, opacity: Double) -> NSColor {
            NSColor(name: nil) { appearance in
                var color = base
                appearance.performAsCurrentDrawingAppearance {
                    color = base.usingColorSpace(.sRGB) ?? base
                }
                return color.withAlphaComponent(opacity)
            }
        }
    }

    /// Accent fills behind text: light enough that the text keeps its color.
    enum Opacity {
        static let tint: Double = 0.12
        static let hoverTint: Double = 0.18
        static let pressedTint: Double = 0.24
        static let glassTint: Double = 0.6
        static let floatingGlassTint: Double = 0.25
        /// The current page's highlight in the page strip, matched to Preview's.
        static let thumbnailHighlightShade: Double = 0.2
        static let thumbnailHighlightTint: Double = 0.18
    }

    /// Paper titles use the title font, the system serif (New York) unless
    /// the user picked another in Settings; the rest uses the interface
    /// font, San Francisco unless the user picked another. Icons and code
    /// keep the system fonts. Every font is read when it is used: SwiftUI
    /// views redraw on their own when the choice changes, and AppKit views
    /// set their fonts again on `didChange`.
    @MainActor enum Font {
        /// Posted on the main thread when the user picks another font.
        static let didChange = Notification.Name("PaperFontsDidChange")

        /// Paper titles in the list.
        static var rowTitle: NSFont { title(size: 15) }
        /// Paper titles in tabs.
        static var tabTitle: NSFont { title(size: 13) }
        /// The letter on a pinned tab's tile.
        static var tabPinnedLetter: NSFont { title(size: 11, weight: .semibold) }
        /// The selected paper's title in the inspector.
        static var inspectorTitle: NSFont { title(size: 20, weight: .semibold) }
        /// The window title and subtitle in the toolbar, as the system draws them.
        static var windowTitle: NSFont { interface(size: NSFont.systemFontSize, weight: .bold) }
        static var windowSubtitle: NSFont { interface(size: NSFont.smallSystemFontSize) }
        static var body: NSFont { interface(size: NSFont.systemFontSize) }
        static var secondary: NSFont { interface(size: NSFont.smallSystemFontSize) }
        static var caption: NSFont { interface(size: NSFont.smallSystemFontSize - 1, weight: .medium) }
        static var sidebar: NSFont { interface(size: NSFont.systemFontSize) }
        static var sidebarBadge: NSFont { monospacedDigits(interface(size: NSFont.smallSystemFontSize, weight: .medium)) }
        /// A PDF's table of contents entries, as small as Preview's.
        static var outlineEntry: NSFont { interface(size: NSFont.smallSystemFontSize) }
        /// A page's number under its thumbnail, as large as Preview's.
        static var thumbnailNumber: NSFont { monospacedDigits(interface(size: NSFont.systemFontSize)) }
        static let monospaced = NSFont.monospacedSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular)

        static var swiftUIInspectorTitle: SwiftUI.Font { swiftUITitle(size: 20, weight: .semibold) }
        static var swiftUIPaletteTitle: SwiftUI.Font { swiftUITitle(size: 15) }
        static var swiftUIPaletteField: SwiftUI.Font { swiftUIInterface(size: 20) }
        static let swiftUIPaletteIcon = SwiftUI.Font.system(size: 18, weight: .medium)
        static var swiftUIBody: SwiftUI.Font { swiftUIInterface(.body, size: NSFont.systemFontSize) }
        static var swiftUIHeadline: SwiftUI.Font { swiftUIInterface(.headline, size: NSFont.systemFontSize, weight: .bold) }
        static var swiftUISecondary: SwiftUI.Font { swiftUIInterface(.callout, size: calloutSize) }
        static var swiftUICaption: SwiftUI.Font { swiftUIInterface(.caption, size: captionSize) }
        static var swiftUISectionLabel: SwiftUI.Font { swiftUICaption.weight(.semibold) }
        /// An annotation's comment, and quotes in the rendered note.
        static var swiftUIComment: SwiftUI.Font { swiftUIBody.italic() }
        static let swiftUICode = SwiftUI.Font.system(size: 12, design: .monospaced)
        /// Headings in the rendered note.
        static var swiftUINoteHeading1: SwiftUI.Font { swiftUIInterface(size: 20, weight: .semibold) }
        static var swiftUINoteHeading2: SwiftUI.Font { swiftUIInterface(size: 16, weight: .semibold) }
        static var swiftUINoteHeading3: SwiftUI.Font { swiftUIInterface(size: 13, weight: .semibold) }
        static var swiftUIToastMessage: SwiftUI.Font { swiftUIInterface(size: 13, weight: .medium) }
        static var swiftUIToastDetail: SwiftUI.Font { swiftUIInterface(size: 12).monospacedDigit() }
        static var swiftUIToastSubject: SwiftUI.Font { swiftUITitle(size: 12) }
        static var swiftUIToastAction: SwiftUI.Font { swiftUIInterface(size: 12, weight: .semibold) }
        static let swiftUIToastClose = SwiftUI.Font.system(size: 10, weight: .bold)
        static let swiftUIReaderBarIcon = SwiftUI.Font.system(size: 13, weight: .medium)
        static var swiftUIReferenceTitle: SwiftUI.Font { swiftUITitle(size: 15, weight: .semibold) }
        static var swiftUIReaderBarLabel: SwiftUI.Font { swiftUIInterface(size: 12, weight: .medium).monospacedDigit() }
        static let swiftUIDropIcon = SwiftUI.Font.system(size: 28, weight: .light)
        static var swiftUIWelcomeTitle: SwiftUI.Font { swiftUITitle(size: 28, weight: .semibold) }

        /// The letter on a preview tile of a paper without a figure.
        static var rowPreviewLetter: NSFont { title(size: 20) }
        static var swiftUIInspectorPreviewLetter: SwiftUI.Font { swiftUITitle(size: 48) }

        /// The font a hosted SwiftUI view gives text and controls that set
        /// none: nil, the system's, until the user picks an interface font.
        static var swiftUIDefault: SwiftUI.Font? {
            FontChoice.shared.interfaceFamily == nil ? nil : swiftUIBody
        }

        /// The sizes of the SwiftUI text styles on the Mac.
        private static let calloutSize: CGFloat = 12
        private static let captionSize: CGFloat = 10

        private static func title(size: CGFloat, weight: NSFont.Weight = .regular) -> NSFont {
            if let family = FontChoice.shared.titleFamily, let font = font(family: family, size: size, weight: weight) {
                return font
            }
            let base = NSFont.systemFont(ofSize: size, weight: weight)
            guard let descriptor = base.fontDescriptor.withDesign(.serif),
                  let font = NSFont(descriptor: descriptor, size: size)
            else { return base }
            return font
        }

        private static func interface(size: CGFloat, weight: NSFont.Weight = .regular) -> NSFont {
            if let family = FontChoice.shared.interfaceFamily, let font = font(family: family, size: size, weight: weight) {
                return font
            }
            return NSFont.systemFont(ofSize: size, weight: weight)
        }

        /// The family's face nearest the weight, or nil when the family is
        /// no longer installed.
        private static func font(family: String, size: CGFloat, weight: NSFont.Weight) -> NSFont? {
            let descriptor = NSFontDescriptor(fontAttributes: [
                .family: family,
                .traits: [NSFontDescriptor.TraitKey.weight: weight.rawValue],
            ])
            return NSFont(descriptor: descriptor, size: size)
        }

        private static func monospacedDigits(_ font: NSFont) -> NSFont {
            let descriptor = font.fontDescriptor.addingAttributes([.featureSettings: [[
                NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector,
            ]]])
            return NSFont(descriptor: descriptor, size: font.pointSize) ?? font
        }

        private static func swiftUITitle(size: CGFloat, weight: SwiftUI.Font.Weight = .regular) -> SwiftUI.Font {
            guard let family = FontChoice.shared.titleFamily else {
                return .system(size: size, weight: weight, design: .serif)
            }
            return .custom(family, size: size).weight(weight)
        }

        private static func swiftUIInterface(_ system: SwiftUI.Font? = nil, size: CGFloat, weight: SwiftUI.Font.Weight = .regular) -> SwiftUI.Font {
            guard let family = FontChoice.shared.interfaceFamily else {
                return system ?? .system(size: size, weight: weight)
            }
            return .custom(family, size: size).weight(weight)
        }
    }

    enum Duration {
        /// Panels opening and closing.
        static let panel: TimeInterval = 0.15
        /// How long a finished toast stays before it leaves.
        static let toast: TimeInterval = 5
        /// One turn of the toast spinner.
        static let spinnerTurn: TimeInterval = 0.9
        /// The progress ring catching up with a download event.
        static let progressStep: TimeInterval = 0.12
        /// Hover fills fading in and out.
        static let hover: TimeInterval = 0.1
        /// Keystrokes to wait before the note is saved.
        static let noteAutosave: TimeInterval = 0.8
        /// A row flying into its new tab when a PDF opens.
        static let tabFlight: TimeInterval = 0.5
        /// A tab growing in or shrinking out of the tab strip.
        static let tabResize: TimeInterval = 0.25
        /// Cross fade between the library and a reader, or two readers.
        static let tabSwitch: TimeInterval = 0.2
        /// Pages fading in once PDFKit has the document.
        static let documentFade: TimeInterval = 0.15
        /// Keystrokes to wait before the find bar searches.
        static let findDelay: TimeInterval = 0.15
        /// Page turns to wait before the reading position is saved.
        static let readingPositionSave: TimeInterval = 1
        /// How long the pointer rests on a citation before its card shows,
        /// so the card does not flash while the pointer crosses the text.
        static let referenceHover: TimeInterval = 0.35
        /// From one citation's card to the next one's, once a card is open.
        static let referenceSwitch: TimeInterval = 0.1
        /// How long the card stays after the pointer leaves, so it can travel
        /// from the citation to the card.
        static let referenceLinger: TimeInterval = 0.3
        static let copiedFeedback: TimeInterval = 1.2
    }

    /// A named color stored by hex in the library.
    struct Swatch: Identifiable, Hashable {
        let name: String
        let hex: String
        var id: String { hex }
        var color: NSColor { NSColor(hexString: hex)! }
        var swiftUIColor: SwiftUI.Color { SwiftUI.Color(nsColor: color) }
    }

    /// Highlight and note colors, stored by hex in the library. Pastels that
    /// keep black text readable under PDFKit's multiply blending.
    enum Markup {
        static let swatches = [
            Swatch(name: "Yellow", hex: "#FFE58A"),
            Swatch(name: "Green", hex: "#CFE8B8"),
            Swatch(name: "Blue", hex: "#BFD9F2"),
            Swatch(name: "Pink", hex: "#F7C6D0"),
            Swatch(name: "Purple", hex: "#DCCBEE"),
        ]
        /// Notes are drawn in a stronger yellow so the icon stands out.
        static let noteColor = "#F5C04A"
        /// Every Paper annotation carries this `userName`, so annotations that
        /// came inside the file can be told apart.
        static let author = "Paper"
        static let shadowColor = SwiftUI.Color.black.opacity(0.08)
        static let shadowRadius: CGFloat = 8
        static let shadowY: CGFloat = 2
        static let pressedScale: CGFloat = 0.88
    }

    /// Tag colors, stored by hex in the library. The highlight hues plus red,
    /// orange, and teal, deep enough that a 10 px dot stands out on the
    /// sidebar in Light and Dark Mode. In hue order, as the pickers show them.
    enum TagColor {
        static let swatches = [
            Swatch(name: "Red", hex: "#D25F55"),
            Swatch(name: "Orange", hex: "#DE8A3E"),
            Swatch(name: "Yellow", hex: "#D9AE36"),
            Swatch(name: "Green", hex: "#67A55A"),
            Swatch(name: "Teal", hex: "#3E9A92"),
            Swatch(name: "Blue", hex: "#4F87C9"),
            Swatch(name: "Purple", hex: "#8C6CC6"),
            Swatch(name: "Pink", hex: "#D3699A"),
        ]
        /// A new tag takes the color fewest tags have. Ties go in steps of
        /// this many swatches (red, green, purple, orange, teal, pink,
        /// yellow, blue), so the first tags are far apart in hue.
        static let assignStep = 3
        /// The chip's fill behind its name, light enough that the text keeps its color.
        static let chipOpacity: Double = 0.16
        /// How far a chip's name moves from its tag color toward black in
        /// Light Mode, or toward white in Dark Mode, so even yellow reads.
        static let chipTextShade: CGFloat = 0.45
        static let chipTextTint: CGFloat = 0.35

        /// A tag's name on its chip: the tag color, deep enough for text.
        static func chipText(_ color: NSColor) -> NSColor {
            NSColor(name: nil) { appearance in
                appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
                    ? color.blended(withFraction: chipTextTint, of: .white) ?? color
                    : color.blended(withFraction: chipTextShade, of: .black) ?? color
            }
        }
    }

    /// Paper previews: figures sit on white like the page they came from, and
    /// a paper without one gets its title's first letter on a soft color,
    /// picked from its title so it stays the same.
    enum Preview {
        struct Tile {
            let background: NSColor
            let letter: NSColor
            var swiftUIBackground: SwiftUI.Color { SwiftUI.Color(nsColor: background) }
            var swiftUILetter: SwiftUI.Color { SwiftUI.Color(nsColor: letter) }
        }

        static let figureBackground = NSColor.white
        /// The same white, for drawing figures off the main thread.
        nonisolated static let figureBackgroundCG = CGColor(gray: 1, alpha: 1)
        static let swiftUIFigureBackground = SwiftUI.Color(nsColor: figureBackground)
        static let border = NSColor.labelColor.withAlphaComponent(0.12)
        static let swiftUIBorder = SwiftUI.Color(nsColor: border)
        static let tiles = [
            ("#E3EAF5", "#3D5A8A"),
            ("#E4EFE0", "#4A6B3F"),
            ("#F4E9DA", "#8A5E2E"),
            ("#F3E3E8", "#8A4357"),
            ("#EAE4F3", "#5E4A86"),
            ("#DFEEEC", "#36706A"),
        ].map { Tile(background: NSColor(hexString: $0.0)!, letter: NSColor(hexString: $0.1)!) }
    }

    /// The raised active tab's soft shadow.
    enum Tab {
        static let shadowOpacity: Float = 0.08
        static let shadowRadius: CGFloat = 2
        static let shadowY: CGFloat = 1
    }

    /// The floating toasts in the window's bottom right corner.
    /// Liquid Glass under the reader's floating controls. On a white page
    /// clear glass shows almost nothing, so a bright rim, lit from above as
    /// in Control Center, and a shadow outside the shape draw its edge.
    enum Glass {
        /// A bright edge lit from above, one physical pixel wide.
        static let rim = LinearGradient(
            stops: [
                .init(color: SwiftUI.Color.white.opacity(0.85), location: 0),
                .init(color: SwiftUI.Color.white.opacity(0.2), location: 0.5),
                .init(color: SwiftUI.Color.white.opacity(0.55), location: 1),
            ],
            startPoint: .top, endPoint: .bottom)
        /// The same edge on dark glass. At the light rim's strength it read
        /// as a white border, so it is as faint as the edge macOS draws
        /// around dark windows.
        static let darkRim = LinearGradient(
            stops: [
                .init(color: SwiftUI.Color.white.opacity(0.22), location: 0),
                .init(color: SwiftUI.Color.white.opacity(0.06), location: 0.5),
                .init(color: SwiftUI.Color.white.opacity(0.12), location: 1),
            ],
            startPoint: .top, endPoint: .bottom)
        static let shadowColor = SwiftUI.Color.black.opacity(0.16)
        static let shadowRadius: CGFloat = 6
        static let shadowY: CGFloat = 2
        /// A tight dark edge just outside the rim, so the glass has an
        /// outline on white.
        static let contactShadowColor = SwiftUI.Color.black.opacity(0.18)
        static let contactShadowRadius: CGFloat = 0.5
        static let contactShadowY: CGFloat = 0.5
        /// How far outside the shape the shadow can reach.
        static let shadowRoom: CGFloat = shadowRadius * 2 + shadowY
    }

    enum Toast {
        static let height: CGFloat = 40
        static let cornerRadius: CGFloat = height / 2
        static let iconSize: CGFloat = 18
        /// The action capsule's height and the close button's diameter.
        static let controlSize: CGFloat = 24
        static let leadingPadding: CGFloat = 12
        static let trailingPadding: CGFloat = 8
        static let verticalPadding: CGFloat = 8
        static let actionPadding: CGFloat = 10
        static let lineSpacing: CGFloat = 1
        static let textMaxWidth: CGFloat = 280
        /// Every toast about a paper is this wide, so it never jumps as it updates.
        static let width: CGFloat = 360
        /// How far below its place a toast starts as it fades in.
        static let enterOffset: CGFloat = 12
        static let ringWidth: CGFloat = 2
        /// A started download shows at least a sliver of ring.
        static let ringMinimum: Double = 0.03
        static let spinnerArc: Double = 0.28
        static let focusWidth: CGFloat = 2
        static let disabledOpacity: Double = 0.4
        static let removalScale: CGFloat = 0.92
        static let iconPopScale: CGFloat = 0.5
        static let shadowColor = SwiftUI.Color.black.opacity(0.1)
        static let shadowRadius: CGFloat = 12
        static let shadowY: CGFloat = 4
        static let contactShadowColor = SwiftUI.Color.black.opacity(0.06)
        static let contactShadowRadius: CGFloat = 1
        static let contactShadowY: CGFloat = 0.5
        /// Toasts arriving, leaving, and moving up.
        static let spring = Animation.spring(duration: 0.4, bounce: 0.18)
        /// A toast's own text and icon changing.
        static let contentAnimation = Animation.smooth(duration: 0.25)
        /// At most this many toasts show; older ones leave first.
        static let maxCount = 4
    }

    enum Symbol {
        static let allPapers = "books.vertical"
        static let unread = "circle"
        static let recentlyAdded = "clock"
        static let noPdf = "doc.questionmark"
        static let collection = "folder"
        static let tag = "tag"
        static let addPaper = "plus"
        static let sort = "arrow.up.arrow.down"
        static let inspector = "sidebar.trailing"
        /// The PDF tab's sidebar button and the views its menu picks.
        static let sidebar = "sidebar.leading"
        static let pages = "rectangle.portrait.on.rectangle.portrait"
        static let contents = "list.bullet.indent"
        static let newCollection = "folder.badge.plus"
        static let pdf = "doc.richtext"
        static let failed = "exclamationmark.triangle.fill"
        static let more = "ellipsis.circle"
        static let link = "arrow.up.right.square"
        static let copy = "doc.on.doc"
        static let retry = "arrow.clockwise"
        static let library = "building.columns"
        static let openLibrary = "folder"
        static let newLibrary = "plus.rectangle.on.folder"
        static let close = "xmark"
        static let paper = "doc.text"
        static let edit = "pencil"
        static let delete = "trash"
        static let removeTopic = "minus.circle"
        static let addTopic = "plus"
        static let search = "magnifyingglass"
        static let showInList = "list.bullet"
        static let returnKey = "return"
        static let clear = "xmark.circle.fill"
        static let zoomIn = "plus.magnifyingglass"
        static let zoomOut = "minus.magnifyingglass"
        static let attach = "paperclip"
        static let findPdf = "arrow.down.doc"
        static let reveal = "folder"
        static let back = "chevron.left"
        static let forward = "chevron.right"
        static let note = "note.text"
        static let highlight = "highlighter"
        static let fitWidth = "arrow.left.and.right"
        static let findPrevious = "chevron.up"
        static let findNext = "chevron.down"
        static let importPdf = "arrow.down.doc"
        static let preview = "eye"
        static let task = "square"
        static let taskDone = "checkmark.square.fill"
        static let favorite = "star"
        static let favoriteOn = "star.fill"
        static let openLink = "arrow.up.right"
        static let inLibrary = "checkmark.circle.fill"
        static let copied = "checkmark"
        static let generalSettings = "gearshape"
        static let appearanceSettings = "paintbrush"
    }
}

/// The font families the user picked in Settings > Appearance, kept in the
/// app's defaults for every library; nil is the system's font. Views read
/// them through `Theme.Font`.
@MainActor @Observable
final class FontChoice {
    static let shared = FontChoice()
    private static let titleKey = "titleFontFamily"
    private static let interfaceKey = "interfaceFontFamily"

    var titleFamily = UserDefaults.standard.string(forKey: FontChoice.titleKey) {
        didSet { save(titleFamily, as: Self.titleKey) }
    }
    var interfaceFamily = UserDefaults.standard.string(forKey: FontChoice.interfaceKey) {
        didSet { save(interfaceFamily, as: Self.interfaceKey) }
    }

    private init() {}

    private func save(_ family: String?, as key: String) {
        UserDefaults.standard.set(family, forKey: key)
        NotificationCenter.default.post(name: Theme.Font.didChange, object: nil)
    }
}
