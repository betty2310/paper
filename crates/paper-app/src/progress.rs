//! What Paper does for a paper in the background: it looks up the paper's
//! details, then finds and downloads its PDF. One toast per paper follows
//! that work and changes in place as the work moves on, as the Swift app's
//! did. The inspector shows the PDF search of its paper.

use std::time::Duration;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::PdfStep;

use crate::workspace::Workspace;

/// How long a finished toast stays.
const LINGER: Duration = Duration::from_secs(5);

/// Where a paper's PDF search is.
#[derive(Clone, PartialEq)]
pub enum PdfSearch {
    /// Running, and its latest step once it made one.
    Running(Option<PdfStep>),
    NotFound,
    Failed,
}

impl PdfSearch {
    /// What the search does now, such as "Checking arXiv" or "Downloading
    /// PDF", the bytes so far, and the share of the file (0 to 1) when the
    /// server sent its size.
    pub fn describe(step: Option<&PdfStep>) -> (String, Option<String>, Option<f32>) {
        match step {
            None => ("Finding PDF".into(), None, None),
            Some(PdfStep::Checking { source }) => {
                (format!("Checking {}", source_name(source)), None, None)
            }
            Some(PdfStep::Downloading {
                received_bytes,
                total_bytes,
                ..
            }) => match total_bytes.filter(|total| *total > 0) {
                Some(total) => (
                    "Downloading PDF".into(),
                    Some(format!("{} of {}", bytes(*received_bytes), bytes(total))),
                    Some((*received_bytes as f32 / total as f32).min(1.)),
                ),
                None => ("Downloading PDF".into(), Some(bytes(*received_bytes)), None),
            },
        }
    }
}

/// The open access sources by the names their sites use.
fn source_name(source: &str) -> &str {
    match source {
        "arxiv" => "arXiv",
        "openalex" => "OpenAlex",
        "unpaywall" => "Unpaywall",
        "europepmc" => "Europe PMC",
        other => other,
    }
}

/// A file size as Finder writes it, such as "1.2 MB".
fn bytes(count: u64) -> String {
    const UNITS: [&str; 4] = ["bytes", "KB", "MB", "GB"];
    let mut value = count as f64;
    let mut unit = 0;
    while value >= 1000. && unit + 1 < UNITS.len() {
        value /= 1000.;
        unit += 1;
    }
    match unit {
        0 => format!("{count} bytes"),
        1 => format!("{value:.0} KB"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

/// How a toast's work stands.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// Running, with the share done (0 to 1) when it is known.
    Working(Option<f32>),
    Done,
    Warning,
    Error,
}

/// What a toast's button does to its paper.
#[derive(Clone, Copy, PartialEq)]
pub enum ToastAction {
    Open,
    Show,
    AttachPdf,
    FindPdf,
    RetryLookup,
    AddDoi,
    Rename,
}

#[derive(Clone, PartialEq)]
pub struct Toast {
    pub tone: Tone,
    pub message: SharedString,
    /// Muted text after the message, such as "1.2 MB of 2.2 MB".
    pub detail: Option<SharedString>,
    pub action: Option<(&'static str, ToastAction)>,
}

impl Toast {
    pub fn new(tone: Tone, message: impl Into<SharedString>) -> Self {
        Self {
            tone,
            message: message.into(),
            detail: None,
            action: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn action(mut self, label: &'static str, action: ToastAction) -> Self {
        self.action = Some((label, action));
        self
    }
}

/// The toast of one paper. The notification holds this view, so a new step
/// redraws the view instead of pushing a notification again, which would
/// slide it in anew.
pub struct PaperToast {
    item_id: String,
    subject: SharedString,
    toast: Toast,
    workspace: WeakEntity<Workspace>,
    /// Takes a finished toast away after a while.
    hide: Option<Task<()>>,
}

impl PaperToast {
    pub fn new(
        item_id: String,
        subject: SharedString,
        toast: Toast,
        workspace: WeakEntity<Workspace>,
    ) -> Self {
        Self {
            item_id,
            subject,
            toast,
            workspace,
            hide: None,
        }
    }

    /// Shows the new state. A finished toast leaves on its own; work in
    /// progress and errors stay until the user closes them.
    pub fn set(
        &mut self,
        subject: SharedString,
        toast: Toast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lingers = matches!(toast.tone, Tone::Done | Tone::Warning);
        self.subject = subject;
        self.toast = toast;
        self.hide = lingers.then(|| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(LINGER).await;
                _ = this.update_in(cx, |this, window, cx| this.dismiss(window, cx));
            })
        });
        cx.notify();
    }

    /// Takes the toast away. The workspace forgets it at once, so new work
    /// on the paper gets a new toast instead of this one as it fades.
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.item_id.clone();
        _ = self
            .workspace
            .update(cx, |workspace, _| workspace.forget_toast(&id));
        window.remove_notification1::<PaperToast>(id, cx);
    }
}

impl Render for PaperToast {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        // The title and message lines of the app's other notifications.
        let line = rems(1.25);
        let icon = match self.toast.tone {
            Tone::Working(share) => ProgressCircle::new("paper-toast-progress")
                .loading(share.is_none())
                .value(share.unwrap_or(0.) * 100.)
                .color(theme.primary)
                .into_any_element(),
            Tone::Done => Icon::new(IconName::CircleCheck)
                .text_color(theme.success)
                .into_any_element(),
            Tone::Warning => Icon::new(IconName::TriangleAlert)
                .text_color(theme.warning)
                .into_any_element(),
            Tone::Error => Icon::new(IconName::CircleX)
                .text_color(theme.danger)
                .into_any_element(),
        };
        let action = self.toast.action.map(|(label, action)| {
            let (workspace, id) = (self.workspace.clone(), self.item_id.clone());
            Button::new("paper-toast-action")
                .label(label)
                .small()
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Retrying keeps the toast for the new attempt.
                    if !matches!(action, ToastAction::FindPdf | ToastAction::RetryLookup) {
                        this.dismiss(window, cx);
                    }
                    let id = id.clone();
                    _ = workspace.update(cx, |workspace, cx| {
                        workspace.run_toast_action(&id, action, window, cx)
                    });
                }))
        });
        div()
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .self_start()
                    .h(line)
                    .flex()
                    .items_center()
                    .child(icon),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_sm()
                    .line_height(line)
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .font_semibold()
                                    .child(self.toast.message.clone()),
                            )
                            .when_some(self.toast.detail.clone(), |row, detail| {
                                row.child(
                                    div().min_w_0().truncate().text_color(muted).child(detail),
                                )
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(muted)
                            .font_family(crate::theme::title_font(cx))
                            .child(self.subject.clone()),
                    ),
            )
            // Clear of the close button the notification shows on hover.
            .when_some(action, |row, action| {
                row.child(div().flex_none().mr(rems(0.875)).child(action))
            })
    }
}

#[cfg(test)]
mod tests {
    use paper_engine::PdfStep;

    use super::PdfSearch;

    #[test]
    fn a_download_reports_its_share_only_with_a_size() {
        let step = |total| PdfStep::Downloading {
            source: "arxiv".into(),
            received_bytes: 500_000,
            total_bytes: total,
        };
        let (message, detail, share) = PdfSearch::describe(Some(&step(Some(2_000_000))));
        assert_eq!(message, "Downloading PDF");
        assert_eq!(detail.as_deref(), Some("500 KB of 2.0 MB"));
        assert_eq!(share, Some(0.25));
        let (_, detail, share) = PdfSearch::describe(Some(&step(None)));
        assert_eq!((detail.as_deref(), share), (Some("500 KB"), None));
        let (_, _, share) = PdfSearch::describe(Some(&step(Some(0))));
        assert_eq!(share, None, "a zero size is no size");
        let checking = PdfStep::Checking {
            source: "europepmc".into(),
        };
        assert_eq!(
            PdfSearch::describe(Some(&checking)).0,
            "Checking Europe PMC"
        );
    }
}
