import AppKit
import PDFKit
import SwiftUI

/// The sidebar while a PDF's tab is in front. It shows one of four views,
/// picked from the sidebar button's menu in the toolbar or from the View
/// menu, as in Preview: the PDF's pages, its table of contents, its
/// annotations as cards, or the paper's Markdown note. The choice is shared
/// by every PDF and remembered across launches.
@MainActor
final class ReaderSidebarViewController: NSViewController {
    /// The raw values are stored: Contents and Pages keep the values they had
    /// before Annotations and Notes moved here from the detail panel.
    enum Mode: Int, CaseIterable {
        case contents
        case pages
        case annotations
        case notes

        /// Preview's order: pages first.
        static let menuOrder: [Mode] = [.pages, .contents, .annotations, .notes]

        var title: String {
            switch self {
            case .contents: "Contents"
            case .pages: "Pages"
            case .annotations: "Annotations"
            case .notes: "Notes"
            }
        }

        var symbol: String {
            switch self {
            case .contents: Theme.Symbol.contents
            case .pages: Theme.Symbol.pages
            case .annotations: Theme.Symbol.highlight
            case .notes: Theme.Symbol.note
            }
        }

        /// ⌥⌘2 to ⌥⌘5, after ⌥⌘1 for Hide Sidebar, as in Preview.
        var keyEquivalent: String {
            String((Self.menuOrder.firstIndex(of: self) ?? 0) + 2)
        }
    }

    private static let modeKey = "readerSidebarMode"

    /// The view every PDF's sidebar shows.
    static var mode: Mode {
        get { Mode(rawValue: UserDefaults.standard.integer(forKey: modeKey)) ?? .contents }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: modeKey) }
    }

    let outline = ReaderOutlineViewController()
    let pages = ReaderPagesViewController()
    /// What the Annotations and Notes views show, and what they do.
    let panel = ReaderPanelModel()
    private let store: LibraryStore
    private let itemId: String
    private lazy var annotations = Self.host(AnnotationList(model: panel))
    private lazy var notes = Self.host(NotePanel(model: panel))

    init(store: LibraryStore, itemId: String) {
        self.store = store
        self.itemId = itemId
        super.init(nibName: nil, bundle: nil)
        panel.noteEdited = { [weak store] markdown in
            store?.scheduleNoteSave(itemId: itemId, markdown: markdown)
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    /// The split view item sizes the sidebar, so the SwiftUI views take the
    /// width they get instead of asking for one.
    private static func host(_ view: some View) -> NSView {
        let host = NSHostingView(rootView: view
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .font(Theme.Font.swiftUIDefault))
        host.sizingOptions = []
        return host
    }

    override func loadView() {
        let root = NSView()
        addChild(outline)
        addChild(pages)
        // The table of contents and the pages scroll under the toolbar. The
        // SwiftUI views start below it: a hosting view that reached under it
        // took clicks one toolbar height above where it drew.
        let scrolling = [outline.view, pages.view]
        for content in scrolling + [annotations, notes] {
            content.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(content)
            let top = scrolling.contains(content) ? root.topAnchor : root.safeAreaLayoutGuide.topAnchor
            NSLayoutConstraint.activate([
                content.topAnchor.constraint(equalTo: top),
                content.leadingAnchor.constraint(equalTo: root.leadingAnchor),
                content.trailingAnchor.constraint(equalTo: root.trailingAnchor),
                content.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            ])
        }
        view = root
        show()
    }

    /// As the tab comes forward: another PDF may have switched the view, and
    /// the inspector may have changed the note.
    override func viewWillAppear() {
        super.viewWillAppear()
        show()
        panel.note = store.note(itemId: itemId)
    }

    func load(_ document: PDFDocument) {
        _ = view
        outline.load(document)
        pages.load(document)
        show()
    }

    /// The view this PDF shows: the pages stand in for Contents when the PDF
    /// has no table of contents, so the sidebar is never empty. The shared
    /// choice stays Contents for the PDFs that have one.
    var shownMode: Mode {
        Self.mode == .contents && !outline.hasEntries ? .pages : Self.mode
    }

    /// Follows the part of the document at the top of the reader.
    func reveal(_ position: PDFDestination, pageIndex: Int) {
        outline.reveal(position, pageIndex: pageIndex)
        pages.reveal(pageIndex)
    }

    /// Shows a view here, and in every other PDF's sidebar as its tab comes forward.
    func set(_ mode: Mode) {
        _ = view
        Self.mode = mode
        show()
    }

    private func show() {
        let mode = shownMode
        outline.view.isHidden = mode != .contents
        pages.view.isHidden = mode != .pages
        annotations.isHidden = mode != .annotations
        notes.isHidden = mode != .notes
        if mode == .pages { pages.scrollToCurrent() }
    }
}

/// Every page of a PDF as a thumbnail with its number under it, as in
/// Preview: the pages fill the sidebar's width, and the current page sits on
/// the system's rounded selection highlight. Clicking a page goes there,
/// and Back returns, as after a link. Thumbnails are drawn off the main
/// actor the first time their row shows, and again when the sidebar grows
/// wider than they were drawn for.
@MainActor
final class ReaderPagesViewController: NSViewController, NSTableViewDataSource, NSTableViewDelegate {
    private static let cellIdentifier = NSUserInterfaceItemIdentifier("pageCell")

    /// Called with the 0 based index of the page the user picked.
    var onSelect: (Int) -> Void = { _ in }

    private let tableView = NSTableView()
    private let scrollView = NSScrollView()
    private var document: PDFDocument?
    /// Each page's height over its width, from its crop box and rotation.
    private var aspectRatios: [CGFloat] = []
    /// How wide the pages are drawn; follows the sidebar's width.
    private var thumbnailWidth: CGFloat = 0
    private var thumbnails: [Int: NSImage] = [:]
    private var rendering: Set<Int> = []
    private var current = 0
    private var suppressSelectionChange = false

    override func loadView() {
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("main"))
        column.resizingMask = .autoresizingMask
        tableView.addTableColumn(column)
        tableView.headerView = nil
        tableView.style = .plain
        tableView.backgroundColor = .clear
        // The current page's cell draws its highlight, inset as in Preview.
        tableView.selectionHighlightStyle = .none
        tableView.intercellSpacing = .zero
        tableView.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        tableView.focusRingType = .none
        tableView.dataSource = self
        tableView.delegate = self
        tableView.target = self
        tableView.action = #selector(clicked(_:))
        tableView.setAccessibilityLabel("Pages")

        scrollView.documentView = tableView
        scrollView.hasVerticalScroller = true
        scrollView.drawsBackground = false
        scrollView.automaticallyAdjustsContentInsets = true
        view = scrollView
    }

    func load(_ document: PDFDocument) {
        _ = view
        self.document = document
        thumbnails = [:]
        rendering = []
        current = 0
        aspectRatios = (0..<document.pageCount).map { index in
            guard let page = document.page(at: index) else { return 0 }
            var box = page.bounds(for: .cropBox).size
            if page.rotation % 180 != 0 { box = NSSize(width: box.height, height: box.width) }
            return box.width > 0 ? box.height / box.width : 0
        }
        tableView.reloadData()
        select(current)
    }

    /// The pages follow the sidebar's width.
    override func viewDidLayout() {
        super.viewDidLayout()
        let inset = (Theme.Size.thumbnailHighlightInset + Theme.Size.thumbnailInset) * 2
        let width = max(0, scrollView.contentView.bounds.width - inset).rounded()
        guard width != thumbnailWidth else { return }
        thumbnailWidth = width
        tableView.reloadData()
    }

    private func thumbnailSize(_ row: Int) -> NSSize {
        NSSize(width: thumbnailWidth, height: (thumbnailWidth * aspectRatios[row]).rounded())
    }

    /// Marks the page at the top of the reader and keeps it in view.
    func reveal(_ index: Int) {
        guard index != current, index < aspectRatios.count else { return }
        let old = current
        current = index
        tableView.reloadData(forRowIndexes: [old, index], columnIndexes: [0])
        select(index)
        scrollToCurrent()
    }

    func scrollToCurrent() {
        guard current < tableView.numberOfRows else { return }
        tableView.scrollRowToVisible(current)
    }

    private func select(_ row: Int) {
        guard row < tableView.numberOfRows, tableView.selectedRow != row else { return }
        suppressSelectionChange = true
        tableView.selectRowIndexes([row], byExtendingSelection: false)
        suppressSelectionChange = false
    }

    /// A click goes to the page, even the current one when it is scrolled
    /// partly out of view.
    @objc private func clicked(_ sender: Any?) {
        let row = tableView.clickedRow
        guard row >= 0 else { return }
        onSelect(row)
    }

    // MARK: Thumbnails

    /// The page's image, drawn again when the sidebar is wider than it was
    /// drawn for. A narrower sidebar scales the image down.
    private func thumbnail(for index: Int) -> NSImage? {
        let size = thumbnailSize(index)
        // Drawn at 2x so they stay sharp on Retina displays.
        let pixels = NSSize(width: size.width * 2, height: size.height * 2)
        let cached = thumbnails[index]
        if let cached, cached.size.width >= pixels.width { return cached }
        guard !rendering.contains(index), pixels.width > 0, let document, let page = document.page(at: index) else { return cached }
        rendering.insert(index)
        let box = PDFKitBox(value: page)
        Task { [weak self] in
            let image = await Task.detached(priority: .utility) {
                PDFKitBox(value: box.value.thumbnail(of: pixels, for: .cropBox))
            }.value
            guard let self, self.document === document else { return }
            self.rendering.remove(index)
            self.thumbnails[index] = image.value
            self.tableView.reloadData(forRowIndexes: [index], columnIndexes: [0])
        }
        return cached
    }

    // MARK: Table

    func numberOfRows(in tableView: NSTableView) -> Int {
        aspectRatios.count
    }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        PageCellView.height(forThumbnail: thumbnailSize(row))
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let cell = tableView.makeView(withIdentifier: Self.cellIdentifier, owner: self) as? PageCellView
            ?? PageCellView(identifier: Self.cellIdentifier)
        cell.configure(number: row + 1, size: thumbnailSize(row), image: thumbnail(for: row), isCurrent: row == current)
        return cell
    }

    /// The arrow keys move between pages; clicks go through `clicked`.
    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !suppressSelectionChange, NSApp.currentEvent?.type == .keyDown, tableView.selectedRow >= 0 else { return }
        onSelect(tableView.selectedRow)
    }
}

/// One page: its thumbnail, centered, and its number under it. The current
/// page sits on a rounded highlight inset from the row's edges, as in
/// Preview's page strip.
@MainActor
private final class PageCellView: NSTableCellView {
    private let highlight = PageHighlightView()
    private let thumbnail = PageThumbnailView()
    private let number = NSTextField(labelWithString: "")
    private let thumbnailWidth: NSLayoutConstraint
    private let thumbnailHeight: NSLayoutConstraint

    static func height(forThumbnail size: NSSize) -> CGFloat {
        Theme.Size.thumbnailRowGap + Theme.Size.thumbnailTopInset + size.height + Theme.Size.thumbnailLabelHeight
    }

    init(identifier: NSUserInterfaceItemIdentifier) {
        thumbnailWidth = thumbnail.widthAnchor.constraint(equalToConstant: 0)
        thumbnailHeight = thumbnail.heightAnchor.constraint(equalToConstant: 0)
        super.init(frame: .zero)
        self.identifier = identifier
        applyFonts()
        NotificationCenter.default.addObserver(self, selector: #selector(applyFonts), name: Theme.Font.didChange, object: nil)
        number.alignment = .center
        for subview in [highlight, thumbnail, number] {
            subview.translatesAutoresizingMaskIntoConstraints = false
            addSubview(subview)
        }
        let highlightInset = Theme.Size.thumbnailHighlightInset
        NSLayoutConstraint.activate([
            highlight.topAnchor.constraint(equalTo: topAnchor, constant: Theme.Size.thumbnailRowGap / 2),
            highlight.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -Theme.Size.thumbnailRowGap / 2),
            highlight.leadingAnchor.constraint(equalTo: leadingAnchor, constant: highlightInset),
            highlight.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -highlightInset),
            thumbnailWidth,
            thumbnailHeight,
            thumbnail.topAnchor.constraint(equalTo: topAnchor, constant: Theme.Size.thumbnailRowGap / 2 + Theme.Size.thumbnailTopInset),
            thumbnail.centerXAnchor.constraint(equalTo: centerXAnchor),
            number.topAnchor.constraint(equalTo: thumbnail.bottomAnchor),
            number.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -Theme.Size.thumbnailRowGap / 2),
            number.centerXAnchor.constraint(equalTo: centerXAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    @objc private func applyFonts() {
        number.font = Theme.Font.thumbnailNumber
    }

    func configure(number page: Int, size: NSSize, image: NSImage?, isCurrent: Bool) {
        thumbnailWidth.constant = size.width
        thumbnailHeight.constant = size.height
        thumbnail.image = image
        highlight.isHidden = !isCurrent
        number.stringValue = String(page)
        number.textColor = isCurrent ? Theme.Color.selectedText : Theme.Color.secondaryText
        setAccessibilityLabel("Page \(page)")
        setAccessibilityValue(isCurrent ? "Current page" : nil)
    }
}

/// The current page's highlight: a shade with a light accent tint over it,
/// matched to Preview's in both appearances and with any accent color.
@MainActor
private final class PageHighlightView: NSView {
    override func draw(_ dirtyRect: NSRect) {
        let radius = Theme.Size.thumbnailHighlightRadius
        let shape = NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius)
        Theme.Color.thumbnailHighlightShade.setFill()
        shape.fill()
        Theme.Color.thumbnailHighlightTint.setFill()
        shape.fill()
    }
}

/// A page image with rounded corners and a hairline border.
@MainActor
private final class PageThumbnailView: NSView {
    var image: NSImage? { didSet { needsDisplay = true } }

    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        let hairline = 1 / (window?.backingScaleFactor ?? 2)
        let radius = Theme.Size.thumbnailCornerRadius
        let page = NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius)
        NSGraphicsContext.saveGraphicsState()
        page.addClip()
        Theme.Color.thumbnailPage.setFill()
        bounds.fill()
        image?.draw(in: bounds)
        NSGraphicsContext.restoreGraphicsState()

        let inset = hairline / 2
        let border = NSBezierPath(roundedRect: bounds.insetBy(dx: inset, dy: inset), xRadius: radius - inset, yRadius: radius - inset)
        border.lineWidth = hairline
        Theme.Color.separator.setStroke()
        border.stroke()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsDisplay = true
    }
}
