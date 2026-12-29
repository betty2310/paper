//! Space shows the selected paper's PDF in the system's Quick Look panel, as
//! in Finder. The panel follows the selection while it is open. macOS only.
//!
//! GPUI's own `preview_file` shows one file until it is closed, so Paper
//! controls the panel itself. The panel looks for its controller along the
//! responder chain of the key window. `Controller` is at the end of the
//! library window's chain, after GPUI's view, which declines.
//!
//! The panel's Open with Preview button leads to an app that edits PDFs, so
//! the panel never gets the library's PDF, only a read-only copy of it. On
//! APFS the copy is a clone, which takes no time and no room.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::*;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSResponder, NSView,
    NSWindowDelegate,
};
use objc2_foundation::{
    NSInteger, NSObject, NSObjectNSDelayedPerforming as _, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString, NSURL,
};
use objc2_quick_look_ui::{
    QLPreviewItem, QLPreviewPanel, QLPreviewPanelDataSource, QLPreviewPanelDelegate,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tempfile::TempDir;

use super::{LIBRARY_CONTEXT, Workspace};

actions!(
    paper,
    [
        /// Shows the selected paper's PDF in the Quick Look panel, or closes
        /// the panel.
        QuickLook
    ]
);

pub fn key_binding() -> KeyBinding {
    KeyBinding::new("space", QuickLook, Some(LIBRARY_CONTEXT))
}

/// The virtual key codes of the keys the panel gives to the library.
const SPACE: u16 = 49;
const ARROWS: std::ops::RangeInclusive<u16> = 123..=126;

/// The paper in the panel and its PDF. A paper that gets a PDF while the
/// panel shows it is shown again.
type Shown = (String, Option<String>);

/// The library window's hold on the system's one Quick Look panel.
pub(super) struct Panel(Retained<Controller>);

impl Panel {
    pub fn new(window: &Window) -> Option<Self> {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return None;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        // SAFETY: GPUI's handle points to the window's live NSView.
        let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }?;
        let controller = Controller::alloc(MainThreadMarker::new()?).set_ivars(State {
            view,
            shown: RefCell::default(),
            item: RefCell::default(),
            folder: RefCell::default(),
            place: Rc::default(),
        });
        // SAFETY: `init` is NSResponder's designated initializer.
        Some(Self(unsafe { msg_send![super(controller), init] }))
    }

    /// Lies over `part` of the selected card or row and tells the panel where
    /// that is, so the panel grows out of it and shrinks back into it.
    pub fn place_marker(&self, part: Bounds<Pixels>) -> Canvas<()> {
        let place = self.0.ivars().place.clone();
        canvas(
            move |bounds, window, _| {
                let seen = window.content_mask().bounds.intersects(&bounds);
                place.set(seen.then_some(bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .left(part.left())
        .top(part.top())
        .w(part.size.width)
        .h(part.size.height)
    }

    /// Forgets the selected paper's place before each frame. The frame
    /// tells it again if the paper is on screen.
    pub fn forget_place(&self) {
        self.0.ivars().place.set(None);
    }

    /// Removes the copy the panel showed last. The panel's Open with Preview
    /// needs it after the panel closes, so it stays until the app quits.
    pub fn remove_copy(&self) {
        self.0.ivars().folder.take();
    }

    fn shown(&self) -> Option<Shown> {
        self.0.ivars().shown.borrow().clone()
    }

    fn show(&self, title: &str, file: &Path, folder: TempDir) {
        let state = self.0.ivars();
        let item = NSURL::from_file_path(file).map(|url| {
            let title = NSString::from_str(title);
            let item = PreviewItem::alloc(self.0.mtm()).set_ivars((url, title));
            // SAFETY: `init` is NSObject's designated initializer.
            unsafe { msg_send![super(item), init] }
        });
        state.item.replace(item);
        state.folder.replace(Some(folder));
        self.update();
    }

    fn close(&self) {
        self.0.ivars().shown.take();
        self.0.ivars().item.take();
        self.update();
    }

    /// Shows or closes the panel from the run loop. Quick Look waits for a
    /// preview in an event loop of its own, which must not start inside a
    /// GPUI update.
    fn update(&self) {
        // SAFETY: `Controller` has the method, and it takes no argument.
        unsafe {
            self.0
                .performSelector_withObject_afterDelay(sel!(updatePanel), None, 0.)
        };
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        // The window does not keep the next responder alive.
        if let Some(window) = self.0.ivars().view.window() {
            // SAFETY: the end of the chain is where it was before.
            unsafe { window.setNextResponder(None) };
        }
    }
}

impl Workspace {
    pub(super) fn quick_look(&mut self, _: &QuickLook, _: &mut Window, cx: &mut Context<Self>) {
        // Holding Space down opens the panel once instead of flashing it.
        let held = MainThreadMarker::new()
            .and_then(|main| NSApplication::sharedApplication(main).currentEvent())
            .is_some_and(|event| event.r#type() == NSEventType::KeyDown && event.isARepeat());
        if !held && !self.close_quick_look() {
            self.show_in_quick_look(cx);
        }
    }

    /// Closes the panel and returns whether it was open.
    pub(super) fn close_quick_look(&self) -> bool {
        let panel = self.quick_look.as_ref();
        let open = panel.filter(|panel| panel.shown().is_some());
        open.inspect(|panel| panel.close()).is_some()
    }

    /// Keeps the open panel on the selected paper, and closes it when a
    /// reader tab comes to the front.
    pub(super) fn sync_quick_look(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.quick_look.as_ref().and_then(Panel::shown) else {
            return;
        };
        let selected = self.selected.and_then(|index| self.items.get(index));
        match selected.filter(|_| self.front.is_none()) {
            Some(item) if (&item.id, &item.pdf_id) == (&shown.0, &shown.1) => {}
            Some(_) => self.show_in_quick_look(cx),
            None => _ = self.close_quick_look(),
        }
    }

    fn show_in_quick_look(&mut self, cx: &mut Context<Self>) {
        let (Some(panel), Some(item)) = (
            &self.quick_look,
            self.selected.and_then(|index| self.items.get(index)),
        ) else {
            return;
        };
        let shown = (item.id.clone(), item.pdf_id.clone());
        panel.0.ivars().shown.replace(Some(shown.clone()));
        let engine = self.engine.clone();
        let title = match item.has_pdf {
            true => item.title.clone(),
            false => format!("No PDF for \u{201c}{}\u{201d}", item.title),
        };
        cx.spawn(async move |this, cx| {
            let pdf = shown.1.clone();
            let copied = cx
                .background_executor()
                .spawn(async move {
                    let source = pdf.map(|id| engine.attachment_file(&id)).transpose();
                    let source = source.map_err(|error| error.to_string())?;
                    let source = source.map(|file| PathBuf::from(file.path));
                    preview_file(source.as_deref()).map_err(|error| error.to_string())
                })
                .await;
            _ = this.update(cx, |this, _| {
                // The selection may have moved on, or the panel closed.
                let panel = this.quick_look.as_ref();
                let Some(panel) = panel.filter(|panel| panel.shown() == Some(shown)) else {
                    return;
                };
                match copied {
                    Ok((file, folder)) => panel.show(&title, &file, folder),
                    Err(error) => {
                        eprintln!("paper-app: cannot preview the PDF: {error}");
                        panel.close();
                    }
                }
            });
        })
        .detach();
    }
}

/// A read-only copy of the PDF for the panel, in a folder of its own. For a
/// paper without a PDF the file does not exist, and the panel shows only
/// the title beside a blank document.
fn preview_file(pdf: Option<&Path>) -> std::io::Result<(PathBuf, TempDir)> {
    let folder = tempfile::tempdir()?;
    let name = pdf.and_then(Path::file_name);
    let file = folder.path().join(name.unwrap_or("No PDF.pdf".as_ref()));
    if let Some(pdf) = pdf {
        std::fs::copy(pdf, &file)?;
        let mut permissions = std::fs::metadata(&file)?.permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions)?;
    }
    Ok((file, folder))
}

struct State {
    /// GPUI's view of the library window.
    view: Retained<NSView>,
    /// What the panel shows or is about to show. `None` while it is closed.
    shown: RefCell<Option<Shown>>,
    item: RefCell<Option<Retained<PreviewItem>>>,
    /// Holds the item's file.
    folder: RefCell<Option<TempDir>>,
    /// The selected paper in the window, while it is on screen.
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl State {
    /// Where the selected paper is on screen. Without a place the panel
    /// fades in and out.
    fn place_on_screen(&self) -> Option<NSRect> {
        let (place, window) = (self.place.get()?, self.view.window()?);
        // GPUI measures down from the top of the view, AppKit up from its
        // bottom.
        let bottom = self.view.bounds().size.height - f64::from(place.bottom());
        let place = NSRect::new(
            NSPoint::new(place.left().into(), bottom),
            NSSize::new(place.size.width.into(), place.size.height.into()),
        );
        Some(window.convertRectToScreen(self.view.convertRect_toView(place, None)))
    }
}

/// Whether the library takes the event from the panel: Space or an arrow
/// key, pressed without a modifier.
fn is_library_key(event: &NSEvent) -> bool {
    let modifiers = NSEventModifierFlags::Command
        | NSEventModifierFlags::Option
        | NSEventModifierFlags::Control
        | NSEventModifierFlags::Shift;
    event.r#type() == NSEventType::KeyDown
        && !event.modifierFlags().intersects(modifiers)
        && (event.keyCode() == SPACE || ARROWS.contains(&event.keyCode()))
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = (Retained<NSURL>, Retained<NSString>)]
    struct PreviewItem;

    unsafe impl NSObjectProtocol for PreviewItem {}

    unsafe impl QLPreviewItem for PreviewItem {
        #[unsafe(method_id(previewItemURL))]
        fn url(&self) -> Option<Retained<NSURL>> {
            Some(self.ivars().0.clone())
        }

        #[unsafe(method_id(previewItemTitle))]
        fn title(&self) -> Option<Retained<NSString>> {
            Some(self.ivars().1.clone())
        }
    }
);

define_class!(
    // SAFETY: NSResponder has no subclassing requirements.
    #[unsafe(super(NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct Controller;

    // The panel asks each responder for control through these.
    impl Controller {
        #[unsafe(method(acceptsPreviewPanelControl:))]
        fn accepts(&self, _: Option<&QLPreviewPanel>) -> bool {
            self.ivars().item.borrow().is_some()
        }

        #[unsafe(method(beginPreviewPanelControl:))]
        fn begin(&self, panel: Option<&QLPreviewPanel>) {
            let Some(panel) = panel else { return };
            // SAFETY: `end` takes both back while the controller is alive.
            unsafe {
                panel.setDataSource(Some(ProtocolObject::from_ref(self)));
                panel.setDelegate(Some(self));
            }
        }

        /// Also when the user closes the panel with Escape or its button.
        #[unsafe(method(endPreviewPanelControl:))]
        fn end(&self, panel: Option<&QLPreviewPanel>) {
            self.ivars().shown.take();
            self.ivars().item.take();
            let Some(panel) = panel else { return };
            // SAFETY: the panel takes no data source and no delegate.
            unsafe {
                panel.setDataSource(None);
                panel.setDelegate(None);
            }
        }

        #[unsafe(method(updatePanel))]
        fn update_panel(&self) {
            let Some(window) = self.ivars().view.window() else {
                return;
            };
            // SAFETY: the panel is used on the main thread, and `Panel`
            // takes the controller out of the chain before it goes.
            unsafe {
                let Some(panel) = QLPreviewPanel::sharedPreviewPanel(self.mtm()) else {
                    return;
                };
                let controls = panel
                    .currentController()
                    .is_some_and(|controller| std::ptr::eq(&*controller, &****self));
                match (self.ivars().item.borrow().is_some(), controls) {
                    (true, true) => panel.reloadData(),
                    (true, false) => {
                        window.setNextResponder(Some(self));
                        panel.updateController();
                        panel.makeKeyAndOrderFront(None);
                    }
                    (false, true) => panel.close(),
                    (false, false) => {}
                }
            }
        }
    }

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl QLPreviewPanelDataSource for Controller {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _: Option<&QLPreviewPanel>) -> NSInteger {
            NSInteger::from(self.ivars().item.borrow().is_some())
        }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        fn item(
            &self,
            _: Option<&QLPreviewPanel>,
            _: NSInteger,
        ) -> Option<Retained<ProtocolObject<dyn QLPreviewItem>>> {
            let item = self.ivars().item.borrow().clone();
            item.map(ProtocolObject::from_retained)
        }
    }

    unsafe impl NSWindowDelegate for Controller {}

    unsafe impl QLPreviewPanelDelegate for Controller {
        /// The panel has the keyboard while it is open. Space and the arrow
        /// keys go to the library, which closes the panel or moves on.
        #[unsafe(method(previewPanel:handleEvent:))]
        fn handle_event(&self, _: Option<&QLPreviewPanel>, event: Option<&NSEvent>) -> bool {
            let event = event.filter(|event| is_library_key(event));
            if let Some(event) = event {
                self.ivars().view.keyDown(event);
            }
            event.is_some()
        }

        #[unsafe(method(previewPanel:sourceFrameOnScreenForPreviewItem:))]
        fn source_frame(
            &self,
            _: Option<&QLPreviewPanel>,
            _: Option<&ProtocolObject<dyn QLPreviewItem>>,
        ) -> NSRect {
            self.ivars().place_on_screen().unwrap_or(NSRect::ZERO)
        }
    }
);
