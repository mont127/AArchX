//! The app without its window: tests/run_app_tests.sh builds it with the `apptest` feature and drives the CrossOver
//! functions and the updater from a command line.  What the first write is shell scripts, and the test runs those
//! against a CrossOver and a home of its own (the CrossOverPath and OcerzPath settings as arguments,
//! CFFIXED_USER_HOME); the updater gets a release served from a folder, and what each verb prints is what the test
//! compares.

use crate::update::{InstallKind, Release, release_from_feed};
use crate::{crossover, locate, run, update};

const ZIP: &str = "AArchX.zip";
const ARCHIVE: &str = "aarchx-macos-arm64.tar.gz";

fn release_in(path: &str) -> Option<Release> {
    release_from_feed(std::fs::read(path).ok().as_deref())
}

fn feed(path: &str) -> bool {
    let Some(release) = release_in(path) else { return false };
    let whole = [ZIP, ARCHIVE]
        .iter()
        .all(|f| release.files.contains_key(*f) && release.files.contains_key(&format!("{f}.sha256")));
    let files = if whole {
        "with both files and their checksums"
    } else {
        "INCOMPLETE"
    };
    println!("{} {files}", release.version);
    true
}

fn refuses(address: &str) -> bool {
    match update::update_fetch(address, false) {
        Ok(_) => return false,
        Err(why) if why.starts_with("the release names an address that is not one of AArchX's downloads") => {
            println!("refused unasked");
        }
        Err(why) => println!("{why}"),
    }
    true
}

fn install(feed: &str, name: &str, put: impl FnOnce(&[u8], &str) -> Result<(), String>) -> bool {
    let Some(release) = release_in(feed) else {
        println!("the feed does not describe a release");
        return false;
    };
    let done = update::release_file(&release, name, true).and_then(|file| put(&file, &release.version));
    match &done {
        Ok(()) => println!("installed {}", release.version),
        Err(why) => println!("{why}"),
    }
    done.is_ok()
}

fn kind_name(kind: InstallKind) -> &'static str {
    match kind {
        InstallKind::Bundled => "bundled",
        InstallKind::Home => "home",
        InstallKind::Homebrew => "homebrew",
        InstallKind::Other => "other",
    }
}

/// Runs the verb on the command line and answers the exit code.
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    let (what, third, fourth) = (arg(2), arg(3), arg(4));
    let on = third == "on";
    let ok = match arg(1) {
        "shims" => crossover::write_crossover_shims(what),
        "bottle" => crossover::set_bottle_aarchx(what, on, fourth == "native"),
        "uses" => crossover::bottle_uses_aarchx(what),
        "native" => crossover::bottle_is_native(what),
        "log" => run::log_ends_with(what, third),
        "launchers" => crossover::set_launchers_aarchx(what, on),
        "passing" => locate::path_is_passing(what),
        "refresh" => {
            crossover::refresh_crossover();
            true
        }
        "vercmp" => {
            println!("{}", update::version_compare(what, third));
            true
        }
        "kind" => {
            println!("{}", kind_name(update::install_kind(what, Some(third), fourth)));
            true
        }
        "refuses" => refuses(what),
        "feed" => feed(what),
        "update-app" => install(what, ZIP, |file, version| {
            update::install_bundled_update(file, version, third)
        }),
        "update-home" => install(what, ARCHIVE, |file, version| {
            update::install_home_update(file, version, third, fourth)
        }),
        _ => return 2,
    };
    i32::from(!ok)
}
