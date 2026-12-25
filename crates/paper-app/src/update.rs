//! Tells the user when a newer release is out and installs it, as Eldir
//! does. Once a day the app reads the `latest.json` that the release job
//! uploads with the packages, and a button at the end of the tab bar names
//! the new version. Install Update downloads the package of this system,
//! checks its SHA-256, and puts it in place of the running app
//! (`install.rs`). The button then offers Restart to Update.
//! Paper › Check for Updates… checks at once, and Settings › General turns
//! the daily check off.

mod install;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::*;
use paper_engine::Engine;
use semver::Version;
use serde_json::Value;

use self::install::{Installed, Step};
use crate::CheckForUpdates;
use crate::theme::{TypeScale as _, metrics};

/// GitHub sends this link to the newest release that is not a pre-release.
/// It is not the GitHub API, so the API limit of 60 requests an hour for
/// each address does not apply.
const LATEST_URL: &str = "https://github.com/betty2310/paper/releases/latest/download/latest.json";
/// Reads `latest.json` from another place, such as a test server. A test of
/// the install serves a newer package with it.
const LATEST_URL_VAR: &str = "PAPER_UPDATE_URL";
/// The first check waits, so that it does not slow the start.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(5);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// How long Settings shows the result of a check by hand.
const RESULT_TIME: Duration = Duration::from_secs(5);

/// The name of the package of this system in `latest.json`. A system with
/// no package, such as an Intel Mac, gets the release page.
const ASSET: &str = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "macos-arm64"
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    "windows-x86_64"
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    "linux-x86_64"
} else {
    "none"
};

#[derive(Clone, Debug, PartialEq)]
struct Release {
    version: Version,
    notes_url: SharedString,
    /// The package of this system. None when `latest.json` has no package
    /// with a checksum for it; the user then gets the release page.
    package: Option<Package>,
}

#[derive(Clone, Debug, PartialEq)]
struct Package {
    url: String,
    sha256: String,
}

impl Release {
    fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let version = Version::parse(value.get("version")?.as_str()?).ok()?;
        let notes_url: SharedString = value.get("notes_url")?.as_str()?.to_owned().into();
        let package = value
            .pointer(&format!("/assets/{ASSET}"))
            .and_then(|asset| {
                Some(Package {
                    url: asset.get("url")?.as_str()?.to_owned(),
                    sha256: asset.get("sha256")?.as_str()?.to_owned(),
                })
            });
        Some(Self {
            version,
            notes_url,
            package,
        })
    }
}

pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo.toml has a semver version")
}

/// Whether to offer `latest`. A check by hand also offers a version that the
/// user skipped.
fn offer(latest: &Version, current: &Version, skipped: Option<&Version>, manual: bool) -> bool {
    latest > current && (manual || skipped != Some(latest))
}

/// The TLS of the check and the download: the platform's certificate store,
/// as the metadata lookups use, so campus and corporate proxies work.
fn tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build()
}

/// Blocks until GitHub answers or the timeout ends.
fn fetch_latest() -> Option<Release> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .tls_config(tls())
        .build()
        .into();
    let url = std::env::var(LATEST_URL_VAR).unwrap_or_else(|_| LATEST_URL.to_owned());
    let mut response = agent.get(&url).call().ok()?;
    let text = response.body_mut().read_to_string().ok()?;
    Release::from_json(&text)
}

enum Status {
    Idle,
    Checking,
    Available(Release),
    UpToDate,
    Failed,
    Installing(Release, Step),
    /// The new version is in place and runs after a restart.
    Installed(Release, Installed),
    InstallFailed(Release, SharedString),
}

impl Status {
    /// An install that runs or waits for the restart. A check must not
    /// replace it.
    fn installs(&self) -> bool {
        matches!(self, Self::Installing(..) | Self::Installed(..))
    }
}

/// The result of a check by hand. The main window shows it in a toast.
pub enum CheckResult {
    UpToDate,
    Failed,
}

impl CheckResult {
    pub fn notification(&self) -> Notification {
        match self {
            Self::UpToDate => Notification::success(format!(
                "Paper {} is the latest version.",
                current_version()
            )),
            Self::Failed => {
                Notification::error("Paper could not check for updates. Is the computer online?")
            }
        }
        .title("Check for Updates")
    }
}

impl EventEmitter<CheckResult> for Updater {}

/// The one updater of the app, for the main window and Settings.
struct UpdaterHandle(Entity<Updater>);

impl Global for UpdaterHandle {}

/// Starts the updater and handles Check for Updates. `may_poll` is false in
/// a capture or a measurement, which must not use the network by itself.
pub fn init(engine: Arc<Engine>, may_poll: bool, cx: &mut App) {
    let entity = cx.new(|cx| Updater::new(engine, may_poll, cx));
    cx.set_global(UpdaterHandle(entity));
    cx.on_action(|_: &CheckForUpdates, cx| {
        updater(cx).update(cx, |updater, cx| updater.check(cx));
    });
}

pub fn updater(cx: &App) -> Entity<Updater> {
    cx.global::<UpdaterHandle>().0.clone()
}

pub struct Updater {
    engine: Arc<Engine>,
    status: Status,
    check_automatically: bool,
    skipped: Option<Version>,
    may_poll: bool,
    /// The daily check, while automatic checks are on.
    poll: Option<Task<()>>,
    check: Option<Task<()>>,
    hide_result: Option<Task<()>>,
    install: Option<Task<()>>,
}

impl Updater {
    fn new(engine: Arc<Engine>, may_poll: bool, cx: &mut Context<Self>) -> Self {
        let saved = engine.settings();
        let mut this = Self {
            engine,
            status: Status::Idle,
            check_automatically: !saved.update_checks_off,
            skipped: saved
                .skipped_update
                .as_deref()
                .and_then(|text| Version::parse(text).ok()),
            may_poll,
            poll: None,
            check: None,
            hide_result: None,
            install: None,
        };
        this.set_polling(cx);
        this
    }

    pub fn check_automatically(&self) -> bool {
        self.check_automatically
    }

    /// Whether a check by hand can start now.
    pub fn can_check(&self) -> bool {
        !self.status.installs() && !matches!(self.status, Status::Checking)
    }

    /// What Settings says about the updates, when there is news.
    pub fn status_line(&self) -> Option<String> {
        Some(match &self.status {
            Status::Idle => return None,
            Status::Checking => "Checking for updates…".into(),
            Status::UpToDate => "Paper is up to date.".into(),
            Status::Failed => "Paper could not check for updates. Is the computer online?".into(),
            Status::Available(release) => format!(
                "Paper {} is available. The button above the library installs it.",
                release.version
            ),
            Status::Installing(release, _) => format!("Installing Paper {}…", release.version),
            Status::Installed(release, _) => format!(
                "Paper {} is installed. Restart Paper to use it.",
                release.version
            ),
            Status::InstallFailed(release, error) => {
                format!("Paper could not install {}. {error}", release.version)
            }
        })
    }

    /// A check by hand. It also offers a version that the user skipped.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        if self.can_check() {
            self.start_check(true, cx);
        }
    }

    pub fn set_check_automatically(&mut self, on: bool, cx: &mut Context<Self>) {
        self.check_automatically = on;
        self.save();
        self.set_polling(cx);
        cx.notify();
    }

    fn set_polling(&mut self, cx: &mut Context<Self>) {
        if !(self.may_poll && self.check_automatically) {
            self.poll = None;
            return;
        }
        self.poll = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK_DELAY).await;
            loop {
                if this
                    .update(cx, |this, cx| this.start_check(false, cx))
                    .is_err()
                {
                    return;
                }
                cx.background_executor().timer(CHECK_INTERVAL).await;
            }
        }));
    }

    fn start_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.status.installs() {
            return;
        }
        if manual {
            self.status = Status::Checking;
            self.hide_result = None;
            cx.notify();
        }
        let fetch = cx.background_spawn(async { fetch_latest() });
        self.check = Some(cx.spawn(async move |this, cx| {
            let latest = fetch.await;
            let _ = this.update(cx, |this, cx| this.finish_check(latest, manual, cx));
        }));
    }

    fn finish_check(&mut self, latest: Option<Release>, manual: bool, cx: &mut Context<Self>) {
        if self.status.installs() {
            return;
        }
        let current = current_version();
        self.status = match latest {
            Some(release) if offer(&release.version, &current, self.skipped.as_ref(), manual) => {
                Status::Available(release)
            }
            Some(_) if manual => Status::UpToDate,
            None if manual => Status::Failed,
            // An automatic check that fails, such as when the computer is
            // offline, says nothing and keeps what the tab bar shows.
            None => return,
            Some(_) => Status::Idle,
        };
        match self.status {
            Status::UpToDate => cx.emit(CheckResult::UpToDate),
            Status::Failed => cx.emit(CheckResult::Failed),
            _ => {}
        }
        if matches!(self.status, Status::UpToDate | Status::Failed) {
            self.hide_result = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RESULT_TIME).await;
                let _ = this.update(cx, |this, cx| {
                    this.status = Status::Idle;
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    /// Downloads and installs `release` on the background executor. The
    /// tab bar shows each step.
    fn start_install(&mut self, release: Release, cx: &mut Context<Self>) {
        let Some(package) = release.package.clone() else {
            return;
        };
        let (progress, steps) = async_channel::bounded(1);
        let start = Step::Downloading {
            received: 0,
            total: None,
        };
        self.status = Status::Installing(release.clone(), start);
        // The result of an earlier check must not hide the install.
        self.hide_result = None;
        cx.notify();
        let job = cx.background_spawn(async move { install::install(&package, &progress) });
        self.install = Some(cx.spawn(async move |this, cx| {
            // The channel holds only the newest step, and it closes when the
            // job ends.
            while let Ok(step) = steps.recv().await {
                let shown = this.update(cx, |this, cx| {
                    if let Status::Installing(_, shown) = &mut this.status {
                        *shown = step;
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
            }
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(installed) => Status::Installed(release, installed),
                    Err(error) => Status::InstallFailed(release, error.into()),
                };
                cx.notify();
            });
        }));
    }

    /// Starts the new version once this one has quit, and quits.
    fn restart(&mut self, cx: &mut Context<Self>) {
        let Status::Installed(release, installed) = &self.status else {
            return;
        };
        match install::relaunch(installed) {
            Ok(()) => cx.quit(),
            Err(error) => {
                self.status = Status::InstallFailed(release.clone(), error.into());
                cx.notify();
            }
        }
    }

    fn skip(&mut self, version: Version, cx: &mut Context<Self>) {
        self.skipped = Some(version);
        self.status = Status::Idle;
        self.save();
        cx.notify();
    }

    /// A failure only loses the choice for the next run.
    fn save(&self) {
        let mut settings = self.engine.settings();
        settings.update_checks_off = !self.check_automatically;
        settings.skipped_update = self.skipped.as_ref().map(Version::to_string);
        if let Err(error) = self.engine.update_settings(settings) {
            eprintln!("paper-app: cannot save the update choices: {error}");
        }
    }
}

/// The item at the end of the tab bar: the button of a new version, the
/// progress of an install, or the restart. Nothing when there is nothing to
/// say; the result of a check by hand is a toast.
pub fn tab_bar_item(cx: &App) -> Option<AnyElement> {
    let updater = updater(cx);
    let muted = cx.theme().muted_foreground;
    let text = |text: String| {
        div()
            .text_small()
            .text_color(muted)
            .whitespace_nowrap()
            .child(text)
            .into_any_element()
    };
    match &updater.read(cx).status {
        Status::Idle | Status::UpToDate | Status::Failed => None,
        Status::Checking => Some(text("Checking for updates…".into())),
        Status::Available(release) => {
            Some(available_button(updater.clone(), release.clone()).into_any_element())
        }
        Status::Installing(release, step) => {
            let (label, percent) = progress_label(&release.version, *step);
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(metrics::SNUG)
                    .child(
                        ProgressCircle::new("update-progress")
                            .xsmall()
                            .value(percent),
                    )
                    .child(text(label))
                    .into_any_element(),
            )
        }
        Status::Installed(release, _) => {
            Some(restart_button(updater.clone(), &release.version).into_any_element())
        }
        Status::InstallFailed(release, error) => {
            Some(failed_button(updater.clone(), release.clone(), error.clone()).into_any_element())
        }
    }
}

/// The text of an install step and its percent for the progress circle.
/// Without the size of the download, the circle stays empty and the text
/// counts the megabytes.
fn progress_label(version: &Version, step: Step) -> (String, f32) {
    match step {
        Step::Downloading {
            received,
            total: Some(total),
        } if total > 0 => {
            let percent = (received.min(total) * 100 / total) as f32;
            (format!("Downloading {version}… {percent:.0}%"), percent)
        }
        Step::Downloading { received, .. } => (
            format!(
                "Downloading {version}… {:.1} MB",
                received as f64 / 1_000_000.
            ),
            0.,
        ),
        Step::Installing => (format!("Installing {version}…"), 100.),
    }
}

fn available_button(updater: Entity<Updater>, release: Release) -> impl IntoElement {
    Button::new("update")
        .ghost()
        .small()
        .icon(IconName::ArrowUp)
        .label(format!("{} Available", release.version))
        .tooltip("A new version of Paper is out")
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu: PopupMenu, _, _| {
            let version = release.version.clone();
            let menu = menu.min_w(px(260.)).label(format!(
                "Paper {version} is available. You have {}.",
                current_version()
            ));
            // Without a package and checksum for this system, the browser
            // opens the release page.
            let menu = if release.package.is_some() {
                let (updater, release) = (updater.clone(), release.clone());
                menu.item(
                    PopupMenuItem::new("Install Update").on_click(move |_, _, cx| {
                        let release = release.clone();
                        updater.update(cx, |updater, cx| updater.start_install(release, cx));
                    }),
                )
            } else {
                let url = release.notes_url.clone();
                menu.item(
                    PopupMenuItem::new("Open Release Page")
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            };
            let (updater, notes_url) = (updater.clone(), release.notes_url.clone());
            menu.item(
                PopupMenuItem::new("Release Notes")
                    .on_click(move |_, _, cx| cx.open_url(&notes_url)),
            )
            .separator()
            .item(
                PopupMenuItem::new("Skip This Version").on_click(move |_, _, cx| {
                    let version = version.clone();
                    updater.update(cx, |updater, cx| updater.skip(version, cx));
                }),
            )
        })
}

fn restart_button(updater: Entity<Updater>, version: &Version) -> impl IntoElement {
    Button::new("update-restart")
        .primary()
        .small()
        .icon(IconName::ArrowUp)
        .label("Restart to Update")
        .tooltip(format!("Paper {version} is installed. Restart to use it."))
        .on_click(move |_, _, cx| updater.update(cx, |updater, cx| updater.restart(cx)))
}

fn failed_button(
    updater: Entity<Updater>,
    release: Release,
    error: SharedString,
) -> impl IntoElement {
    Button::new("update-failed")
        .ghost()
        .small()
        .icon(IconName::TriangleAlert)
        .label("Update Failed")
        .tooltip("Paper could not install the update")
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu: PopupMenu, _, _| {
            let (retry, release) = (updater.clone(), release.clone());
            let notes_url = release.notes_url.clone();
            // A menu label does not wrap, and the reason can be long.
            let reason = error.clone();
            menu.min_w(px(260.))
                .item(
                    PopupMenuItem::element(move |_, _| {
                        div()
                            .w(px(340.))
                            .py_1()
                            .whitespace_normal()
                            .child(reason.clone())
                    })
                    .accessibility_label(error.clone())
                    .disabled(true),
                )
                .separator()
                .item(PopupMenuItem::new("Try Again").on_click(move |_, _, cx| {
                    let release = release.clone();
                    retry.update(cx, |updater, cx| updater.start_install(release, cx));
                }))
                .item(
                    PopupMenuItem::new("Open Release Page")
                        .on_click(move |_, _, cx| cx.open_url(&notes_url)),
                )
        })
}

#[cfg(test)]
mod tests {
    use semver::Version;

    use super::{ASSET, Package, Release, offer};

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn offers_only_a_newer_version_that_the_user_did_not_skip() {
        let current = version("0.15.9");
        // As text, "0.15.10" sorts before "0.15.9".
        assert!(offer(&version("0.15.10"), &current, None, false));
        assert!(!offer(&version("0.15.9"), &current, None, true));
        assert!(!offer(&version("0.15.8"), &current, None, true));

        let skipped = version("0.15.10");
        assert!(!offer(&skipped, &current, Some(&skipped), false));
        assert!(offer(&skipped, &current, Some(&skipped), true));
        assert!(offer(&version("0.15.11"), &current, Some(&skipped), false));

        // A pre-release is older than its release.
        assert!(offer(
            &version("0.16.0"),
            &version("0.16.0-rc.1"),
            None,
            false
        ));
    }

    #[test]
    fn reads_the_package_of_this_system_or_none() {
        let notes = "https://github.com/betty2310/paper/releases/tag/v0.15.0";
        let text = format!(
            r#"{{ "version": "0.15.0", "notes_url": "{notes}",
                 "assets": {{ "{ASSET}": {{ "url": "https://example.com/pkg", "sha256": "ab" }},
                              "other-system": {{ "url": "https://example.com/other", "sha256": "cd" }} }} }}"#
        );
        let release = Release::from_json(&text).unwrap();
        assert_eq!(release.version, version("0.15.0"));
        assert_eq!(release.notes_url, notes);
        assert_eq!(
            release.package,
            Some(Package {
                url: "https://example.com/pkg".into(),
                sha256: "ab".into(),
            })
        );

        let no_asset =
            format!(r#"{{ "version": "0.15.0", "notes_url": "{notes}", "assets": {{}} }}"#);
        assert_eq!(Release::from_json(&no_asset).unwrap().package, None);

        // A package without a checksum is not installed.
        let no_checksum = format!(
            r#"{{ "version": "0.15.0", "notes_url": "{notes}",
                 "assets": {{ "{ASSET}": {{ "url": "https://example.com/pkg" }} }} }}"#
        );
        assert_eq!(Release::from_json(&no_checksum).unwrap().package, None);

        assert_eq!(Release::from_json(r#"{ "version": "five" }"#), None);
    }
}
