//! The window's side of updates: when to look, what to ask, and starting the new app.  See the `update` module.

use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertThirdButtonReturn, NSControlStateValueOn, NSPasteboard,
    NSPasteboardTypeString, NSWorkspace,
};
use objc2_foundation::{NSArray, NSDate, NSTask, NSURL, NSUserDefaults};

use crate::delegate::AppDelegate;
use crate::dispatch::{in_background, on_main};
use crate::layout::state;
use crate::locate::{bundle_path, find_ocerz};
use crate::ns::{home, join, ns, set_setting_bool, setting_bool};
use crate::update::{
    InstallKind, Release, UPDATE_FEED, app_version, install_bundled_update, install_home_update, install_kind,
    release_file, release_from_feed, update_fetch, version_compare,
};

const DAY: f64 = 24.0 * 3600.0;
const LAST_CHECK: &str = "UpdateLastCheck";
const AUTOMATICALLY: &str = "UpdateAutomatically";
const BREW: &str = "brew upgrade --cask aarchx";

fn latest_release() -> Result<Release, String> {
    let feed = update_fetch(UPDATE_FEED, false)?;
    release_from_feed(Some(&feed)).ok_or_else(|| "GitHub's answer did not describe a release".to_string())
}

fn open_page(page: Option<&str>) {
    if let Some(url) = page.and_then(|p| NSURL::URLWithString(&ns(p))) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

impl AppDelegate {
    pub fn update_check_if_due(&self) {
        let last = NSUserDefaults::standardUserDefaults().objectForKey(&ns(LAST_CHECK));
        let last = last.and_then(|d| d.downcast::<NSDate>().ok());
        if setting_bool("UpdateCheckOff") || last.is_some_and(|d| -d.timeIntervalSinceNow() < DAY) {
            return;
        }
        self.update_check(false);
    }

    /// Asks which release is the latest.  One the user `asked` for says how it ended whatever that is; the daily one
    /// speaks only when there is something newer.
    pub fn update_check(&self, asked: bool) {
        if self.ivars().update_busy.replace(true) {
            return;
        }
        // SAFETY: a date is a property list object.
        unsafe {
            NSUserDefaults::standardUserDefaults().setObject_forKey(Some(&NSDate::date()), &ns(LAST_CHECK));
        }
        in_background(move || {
            let latest = latest_release();
            on_main(move || AppDelegate::shared().update_answered(latest, asked));
        });
    }

    fn update_answered(&self, latest: Result<Release, String>, asked: bool) {
        self.ivars().update_busy.set(false);
        let have = app_version();
        match latest {
            Ok(release) if version_compare(&release.version, &have) > 0 => self.update_found(release, asked),
            _ if !asked => {}
            Ok(_) => self.say(&format!("AArchX {have} is the latest version"), ""),
            Err(why) => self.say("AArchX could not look for an update", &why),
        }
    }

    fn update_found(&self, release: Release, asked: bool) {
        let kind = install_kind(&bundle_path(), find_ocerz().as_deref(), &join(&home(), ".aarchx"));
        let replaceable = matches!(kind, InstallKind::Bundled | InstallKind::Home);
        if !asked && replaceable && setting_bool(AUTOMATICALLY) {
            // otherwise tomorrow's check, or the next start, finds it again
            if !self.anything_running() {
                self.update_install(release, kind, true);
            }
            return;
        }
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&ns(&format!("AArchX {} is available", release.version)));
        let (text, button) = match kind {
            InstallKind::Homebrew => (
                format!("This copy was installed with Homebrew, which updates it with:\n\n{BREW}"),
                "Copy Command",
            ),
            InstallKind::Other => (
                "This copy runs an ocerz it did not install, so it cannot replace itself.".to_string(),
                "Open the Release",
            ),
            InstallKind::Bundled | InstallKind::Home => (
                "The update comes from the release on GitHub, is checked against the release's SHA-256, and takes this \
                 copy's place."
                    .to_string(),
                "Update Now",
            ),
        };
        alert.setInformativeText(&ns(&format!("You have {}. {text}", app_version())));
        alert.addButtonWithTitle(&ns(button));
        if replaceable {
            alert.setShowsSuppressionButton(true);
            if let Some(always) = alert.suppressionButton() {
                always.setTitle(&ns("Install updates without asking from now on"));
                always.setState(state(setting_bool(AUTOMATICALLY)));
            }
        }
        alert.addButtonWithTitle(&ns("Later"));
        let page = release.page.clone().filter(|p| !p.is_empty());
        if page.is_some() && replaceable {
            alert.addButtonWithTitle(&ns("Release Notes"));
        }
        let chosen = alert.runModal();
        if replaceable {
            let always = alert.suppressionButton();
            set_setting_bool(
                AUTOMATICALLY,
                always.is_some_and(|b| b.state() == NSControlStateValueOn),
            );
        }
        if chosen == NSAlertThirdButtonReturn {
            open_page(page.as_deref());
        } else if chosen == NSAlertFirstButtonReturn {
            match kind {
                InstallKind::Homebrew => {
                    let pasteboard = NSPasteboard::generalPasteboard();
                    pasteboard.clearContents();
                    // SAFETY: a pasteboard type constant.
                    pasteboard.setString_forType(&ns(BREW), unsafe { NSPasteboardTypeString });
                }
                InstallKind::Other => open_page(page.as_deref()),
                InstallKind::Bundled | InstallKind::Home => self.update_install(release, kind, false),
            }
        }
    }

    /// Fetches the release's file for this kind of copy, puts it in place and starts the new app.  A `quiet` install
    /// is the automatic one: when it cannot be done it says nothing and the next check tries again.
    fn update_install(&self, release: Release, kind: InstallKind, quiet: bool) {
        if self.ivars().update_busy.get() {
            return;
        }
        if self.anything_running() {
            if !quiet {
                self.say(
                    "Programs are still running",
                    "An update replaces the ocerz they run on. Stop them or wait for them to end, then choose Check for \
                     Updates again.",
                );
            }
            return;
        }
        self.ivars().update_busy.set(true);
        let version = release.version.clone();
        self.ui()
            .footer
            .setStringValue(&ns(&format!("Downloading AArchX {version}…")));
        let (bundle, home) = (bundle_path(), join(&home(), ".aarchx"));
        in_background(move || {
            let done = if kind == InstallKind::Bundled {
                release_file(&release, "AArchX.zip", false)
                    .and_then(|file| install_bundled_update(&file, &version, &bundle))
            } else {
                release_file(&release, "aarchx-macos-arm64.tar.gz", false)
                    .and_then(|file| install_home_update(&file, &version, &home, &bundle))
            };
            on_main(move || AppDelegate::shared().update_installed(done, &version, &bundle, quiet));
        });
    }

    fn update_installed(&self, done: Result<(), String>, version: &str, bundle: &str, quiet: bool) {
        self.ivars().update_busy.set(false);
        let Err(why) = done else {
            self.relaunch(bundle);
            return;
        };
        self.update_footer();
        if !quiet {
            self.say(&format!("AArchX {version} was not installed"), &why);
        }
    }

    /// Opens `bundle` once this process is gone, and ends it.
    fn relaunch(&self, bundle: &str) {
        let task = NSTask::new();
        task.setExecutableURL(Some(&NSURL::fileURLWithPath(&ns("/bin/sh"))));
        task.setArguments(Some(&NSArray::from_retained_slice(&[
            ns("-c"),
            ns("while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open \"$2\""),
            ns("sh"),
            ns(&std::process::id().to_string()),
            ns(bundle),
        ])));
        let _ = task.launchAndReturnError();
        self.app().terminate(None);
    }
}
