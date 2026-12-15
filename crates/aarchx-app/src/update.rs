//! ---- updates ----
//! A day apart at most, the app asks GitHub which release of AArchX is the
//! latest and offers it when it is newer than itself.  What it can do then
//! depends on how this copy got here.  The self-contained app, the one in the
//! disk image and the zip, replaces itself: the release's AArchX.zip is
//! fetched, its SHA-256 compared with the .sha256 file published beside it,
//! unpacked next to the app, checked to be the version that was offered and to
//! carry a signature that verifies, and moved into the app's place.  The app
//! the one-line installer put in ~/Applications replaces ~/.aarchx with the
//! release's archive as the installer does, keeping the 32-bit runtimes, and
//! itself with the app in it.  A copy Homebrew installed is Homebrew's to
//! change, so the user is given its command, and any other copy the release's
//! page.
//!
//! Nothing here is signed with an identity Apple issued, so what vouches for
//! a download is GitHub's TLS and the checksum from the same release, and
//! files are taken from this repository's release downloads only.  Nothing
//! about the user is sent: the request names the app's version.  The defaults
//! key UpdateCheckOff turns the daily question off, and UpdateAutomatically
//! installs a release that is found without asking, when nothing is running.
//! An update is never put in while a program runs: its ocerz would be moved
//! from under it.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSArray, NSBundle, NSData, NSDictionary, NSError, NSFileHandle, NSJSONSerialization, NSJSONReadingOptions, NSMutableURLRequest,
    NSNumber, NSPipe, NSString, NSTask, NSURL, NSURLRequestCachePolicy, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
    NSUUID, NSHTTPURLResponse,
};

use crate::ns::{
    dir_of, exists, fm, integer_value, is_executable, join, last_comp, move_item, ns, remove_item, resolve_symlinks,
    trim_whitespace_newlines,
};

pub const UPDATE_FEED: &str = "https://api.github.com/repos/mont127/AArchX/releases/latest";
pub const UPDATE_DOWNLOADS: &str = "https://github.com/mont127/AArchX/releases/download/";

/// -1, 0 or 1 for two dotted versions compared field by field as numbers, so that 1.0.10 is newer than 1.0.9.
pub fn version_compare(a: &str, b: &str) -> i32 {
    let x: Vec<&str> = a.split('.').collect();
    let y: Vec<&str> = b.split('.').collect();
    for i in 0..x.len().max(y.len()) {
        let p = x.get(i).map_or(0, |s| integer_value(s));
        let q = y.get(i).map_or(0, |s| integer_value(s));
        if p != q {
            return if p < q { -1 } else { 1 };
        }
    }
    0
}

/// How the AArchX this app runs was installed, which decides how it can be replaced.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallKind {
    Bundled,
    Home,
    Homebrew,
    Other,
}

pub fn install_kind(bundle: &str, ocerz: Option<&str>, home: &str) -> InstallKind {
    let real_bundle = resolve_symlinks(bundle);
    let real_ocerz = ocerz.map(resolve_symlinks).unwrap_or_default();
    for p in [&real_bundle, &real_ocerz] {
        if p.contains("/Caskroom/") || p.contains("/Cellar/") {
            return InstallKind::Homebrew;
        }
    }
    if real_ocerz.starts_with(&format!("{real_bundle}/Contents/Resources/aarchx/")) {
        return InstallKind::Bundled;
    }
    if real_ocerz == resolve_symlinks(&join(home, "ocerz")) {
        return InstallKind::Home;
    }
    InstallKind::Other
}

/// A release as the feed describes it: its version, its page, and the address of each of its files by name.
pub struct Release {
    pub version: String,
    pub page: Option<String>,
    pub files: HashMap<String, String>,
}

fn string_of(o: &AnyObject) -> Option<String> {
    o.downcast_ref::<NSString>().map(|s| s.to_string())
}

fn bool_of(o: Option<&AnyObject>) -> bool {
    match o {
        Some(o) if o.downcast_ref::<NSNumber>().is_some() || o.downcast_ref::<NSString>().is_some() => {
            // SAFETY: NSNumber and NSString both answer -boolValue.
            unsafe { objc2::msg_send![o, boolValue] }
        }
        _ => false,
    }
}

pub fn release_from_feed(json: Option<&[u8]>) -> Option<Release> {
    let data = NSData::with_bytes(json?);
    // SAFETY: `data` is valid JSON-reading input; the result is only inspected through class checks.
    let top = unsafe { NSJSONSerialization::JSONObjectWithData_options_error(&data, NSJSONReadingOptions(0)) }.ok()?;
    let d = top.downcast_ref::<NSDictionary<NSString, AnyObject>>()?;
    let tag = string_of(&d.objectForKey(&ns("tag_name"))?)?;
    if bool_of(d.objectForKey(&ns("draft")).as_deref()) || bool_of(d.objectForKey(&ns("prerelease")).as_deref()) {
        return None;
    }
    let version = tag.strip_prefix('v').unwrap_or(&tag).to_string();
    if version.is_empty() || version.chars().any(|c| !(c.is_ascii_digit() || c == '.')) {
        return None;
    }
    let page = d.objectForKey(&ns("html_url")).and_then(|o| string_of(&o));
    let mut files = HashMap::new();
    if let Some(assets) = d.objectForKey(&ns("assets")).and_then(|o| o.downcast::<NSArray<AnyObject>>().ok()) {
        for a in assets.iter() {
            let Some(a) = a.downcast_ref::<NSDictionary<NSString, AnyObject>>() else { continue };
            let name = a.objectForKey(&ns("name")).and_then(|o| string_of(&o));
            let url = a.objectForKey(&ns("browser_download_url")).and_then(|o| string_of(&o));
            if let (Some(name), Some(url)) = (name, url) {
                files.insert(name, url);
            }
        }
    }
    Some(Release { version, page, files })
}

pub fn app_version() -> String {
    // SAFETY: the key is a string and the result is only read as one.
    let v = NSBundle::mainBundle().objectForInfoDictionaryKey(&ns("CFBundleShortVersionString"));
    v.and_then(|v| string_of(&v)).unwrap_or_else(|| "0".to_string())
}

/// The bytes at an address, or the reason there are none.  It waits for the answer, so it is not for the main thread.
/// `anywhere` is the tests', which serve a release from a folder: the app itself asks GitHub's API for the feed
/// and takes files from this repository's release downloads, and refuses any other address before asking it.
pub fn update_fetch(address: &str, anywhere: bool) -> Result<Vec<u8>, String> {
    let url = NSURL::URLWithString(&ns(address));
    let Some(url) = url.filter(|_| anywhere || address == UPDATE_FEED || address.starts_with(UPDATE_DOWNLOADS)) else {
        return Err(format!("the release names an address that is not one of AArchX's downloads: {address}"));
    };
    if url.isFileURL() {
        return match NSData::dataWithContentsOfURL(&url) {
            Some(d) => Ok(d.to_vec()),
            None => Err(format!("cannot read {}", url.path().map(|p| p.to_string()).unwrap_or_default())),
        };
    }
    let request = NSMutableURLRequest::requestWithURL_cachePolicy_timeoutInterval(
        &url,
        NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData,
        60.0,
    );
    request.setValue_forHTTPHeaderField(Some(&ns(&format!("AArchX/{}", app_version()))), &ns("User-Agent"));
    let session = NSURLSession::sessionWithConfiguration(&NSURLSessionConfiguration::ephemeralSessionConfiguration());
    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
    let handler = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
        // SAFETY: the pointers are what NSURLSession passes: nil or live objects for the length of this call.
        let (data, response, error) = unsafe { (data.as_ref(), response.as_ref(), error.as_ref()) };
        let status = response.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).map_or(0, |r| r.statusCode());
        let _ = tx.send(if let Some(e) = error {
            Err(e.localizedDescription().to_string())
        } else if status != 200 {
            Err(format!("the server answered {status}"))
        } else {
            data.map(|d| d.to_vec()).ok_or_else(|| "no answer".to_string())
        });
    });
    let task = session.dataTaskWithRequest_completionHandler(&request, &handler);
    task.resume();
    let got = rx.recv().unwrap_or_else(|_| Err("no answer".to_string()));
    session.finishTasksAndInvalidate();
    got
}

unsafe extern "C" {
    fn CC_SHA256(data: *const c_void, len: u32, md: *mut u8) -> *mut u8;
}

fn sha256_hex(d: &[u8]) -> String {
    let mut h = [0u8; 32];
    // SAFETY: `d` is valid for its length and `h` holds CC_SHA256_DIGEST_LENGTH (32) bytes.
    unsafe { CC_SHA256(d.as_ptr().cast(), d.len() as u32, h.as_mut_ptr()) };
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// A file of the release, and only if it is the one its .sha256 file names.
pub fn release_file(r: &Release, name: &str, anywhere: bool) -> Result<Vec<u8>, String> {
    let at = r.files.get(name);
    let sum_at = r.files.get(&format!("{name}.sha256"));
    let (Some(at), Some(sum_at)) = (at, sum_at) else {
        return Err(format!("release {} has no {} with a checksum", r.version, name));
    };
    let sum = update_fetch(sum_at, anywhere)?;
    let said = String::from_utf8(sum).unwrap_or_default();
    let want = said
        .split(|c: char| c.is_whitespace())
        .next()
        .unwrap_or("")
        .to_lowercase();
    if want.len() != 2 * 32 {
        return Err("the release's checksum file does not hold a SHA-256".to_string());
    }
    let d = update_fetch(at, anywhere)?;
    if sha256_hex(&d) != want {
        return Err(format!("{name} is not the file the release's checksum names"));
    }
    Ok(d)
}

fn null_device() -> Retained<NSFileHandle> {
    NSFileHandle::fileHandleWithNullDevice()
}

pub fn run_tool(tool: &str, arguments: &[&str]) -> i32 {
    let t = NSTask::new();
    t.setExecutableURL(Some(&NSURL::fileURLWithPath(&ns(tool))));
    let args: Vec<Retained<NSString>> = arguments.iter().map(|a| ns(a)).collect();
    t.setArguments(Some(&NSArray::from_retained_slice(&args)));
    t.setStandardOutput(Some(&null_device()));
    t.setStandardError(Some(&null_device()));
    // SAFETY: the task is configured with an absolute executable path and plain arguments.
    if unsafe { t.launchAndReturnError() }.is_err() {
        return -1;
    }
    // SAFETY: the task has been launched.
    unsafe { t.waitUntilExit() };
    // SAFETY: the task has exited.
    unsafe { t.terminationStatus() }
}

/// A folder beside `path`, on its volume, so that moving something out of it into place is a rename.
fn update_workplace(path: &str) -> Option<String> {
    let work = join(&dir_of(path), &format!(".aarchx-update-{}", NSUUID::UUID().UUIDString()));
    crate::ns::create_dir(&work, false).then_some(work)
}

fn write_data(bytes: &[u8], path: &str) -> bool {
    NSData::with_bytes(bytes).writeToFile_atomically(&ns(path), false)
}

/// Puts the self-contained app of a release where `bundle` is.  The old app goes back if the new one cannot be
/// moved in, and nothing of the attempt is left beside it either way.
pub fn install_bundled_update(zip: &[u8], version: &str, bundle: &str) -> Result<(), String> {
    if bundle.contains("/AppTranslocation/") {
        return Err("macOS is running this AArchX from a temporary copy. Move it to Applications and open it from there.".to_string());
    }
    let Some(work) = update_workplace(bundle) else {
        return Err(format!("the folder {} is in cannot be written to", last_comp(bundle)));
    };
    let archive = join(&work, "AArchX.zip");
    let fresh = join(&work, "AArchX.app");
    let old = join(&work, "old.app");
    let info = || crate::locate::plist(&join(&fresh, "Contents/Info.plist"));
    let result = if !write_data(zip, &archive) {
        Err("the download could not be written".to_string())
    } else if run_tool("/usr/bin/ditto", &["-x", "-k", &archive, &work]) != 0 {
        Err("the download does not unpack".to_string())
    } else if !info().is_some_and(|i| {
        i.objectForKey(&ns("CFBundleShortVersionString")).and_then(|o| string_of(&o)).is_some_and(|v| v == version)
    }) {
        Err(format!("the download is not AArchX {version}"))
    } else if !is_executable(&join(&fresh, "Contents/MacOS/AArchX"))
        || !is_executable(&join(&fresh, "Contents/Resources/aarchx/ocerz"))
    {
        Err("the download is not a whole AArchX".to_string())
    } else if run_tool("/usr/bin/codesign", &["--verify", "--strict", "--deep", &fresh]) != 0 {
        Err("the download's signature does not verify".to_string())
    } else if !move_item(bundle, &old) {
        Err(format!("{} cannot be moved aside", last_comp(bundle)))
    } else if !move_item(&fresh, bundle) {
        move_item(&old, bundle);
        Err("the new app could not be moved into place".to_string())
    } else {
        Ok(())
    };
    remove_item(&work);
    result
}

/// Puts a release's archive where ~/.aarchx (`home`) is, as docs/install.sh does: the 32-bit runtimes a user
/// fetched once are kept, and the app the archive carries takes the place of `app`, the one the installer put in
/// ~/Applications, when there is one.
pub fn install_home_update(archive: &[u8], version: &str, home: &str, app: &str) -> Result<(), String> {
    let Some(work) = update_workplace(home) else {
        return Err(format!("the folder {} is in cannot be written to", last_comp(home)));
    };
    let file = join(&work, "aarchx.tar.gz");
    let fresh = join(&work, "aarchx");
    let old = join(&work, "old");
    let fresh_ocerz = join(&fresh, "ocerz");
    let result = if !write_data(archive, &file) {
        Err("the download could not be written".to_string())
    } else if run_tool("/usr/bin/tar", &["-xzf", &file, "-C", &work]) != 0 {
        Err("the download does not unpack".to_string())
    } else if !is_executable(&fresh_ocerz) || ocerz_version(&fresh_ocerz) != format!("AArchX {version}") {
        Err(format!("the download is not AArchX {version}"))
    } else if !move_item(home, &old) {
        Err(format!("{home} cannot be moved aside"))
    } else if !move_item(&fresh, home) {
        move_item(&old, home);
        Err("the new files could not be moved into place".to_string())
    } else {
        let kept = join(&old, "runtime/guest32");
        let keep_at = join(home, "runtime/guest32");
        if exists(&kept) && !exists(&keep_at) {
            move_item(&kept, &keep_at);
        }
        let new_app = join(home, "AArchX.app");
        let old_app = join(&work, "old.app");
        if !app.is_empty() && exists(&new_app) && exists(app) && move_item(app, &old_app) && !move_item(&new_app, app) {
            move_item(&old_app, app);
        }
        Ok(())
    };
    remove_item(&work);
    result
}

/// What `ocerz version` prints, e.g. "AArchX 0.7".
pub fn ocerz_version(ocerz: &str) -> String {
    let t = NSTask::new();
    t.setExecutableURL(Some(&NSURL::fileURLWithPath(&ns(ocerz))));
    t.setArguments(Some(&NSArray::from_retained_slice(&[ns("version")])));
    let pipe = NSPipe::pipe();
    t.setStandardOutput(Some(&pipe));
    t.setStandardError(Some(&null_device()));
    // SAFETY: the task is configured with an absolute executable path and a fixed argument.
    if unsafe { t.launchAndReturnError() }.is_err() {
        return "ocerz".to_string();
    }
    let d = pipe.fileHandleForReading().readDataToEndOfFile();
    // SAFETY: the task has been launched.
    unsafe { t.waitUntilExit() };
    let v = String::from_utf8(d.to_vec()).map(|s| trim_whitespace_newlines(&s)).unwrap_or_default();
    if v.is_empty() { "ocerz".to_string() } else { v }
}

#[allow(dead_code)]
fn _unused(_: &NSError) {
    let _ = fm();
}
