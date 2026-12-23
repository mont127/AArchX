//! Where things are on this Mac: ocerz, Wine builds, CrossOver, and whether a path is one that will go away.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSBundle, NSDictionary, NSNumber, NSString, NSURL, NSURLVolumeIsReadOnlyKey};

use crate::macho::{ARCH_X86_64, macho_arches};
use crate::ns::{
    exists, home, is_executable, join, last_comp, ns, path_ext, resolve_symlinks, setting_string, strip_ext,
    tilde_expand,
};

pub fn bundle_path() -> String {
    NSBundle::mainBundle().bundlePath().to_string()
}

pub fn rosetta_cache_present() -> bool {
    for d in [
        "/System/Volumes/Preboot/Cryptexes/Rosetta",
        "/System/Volumes/Preboot/Cryptexes/OS",
    ] {
        let f = join(d, "System/Library/dyld/dyld_shared_cache_x86_64");
        if exists(&f) {
            return true;
        }
    }
    false
}

pub fn find_ocerz() -> Option<String> {
    let bundle = bundle_path();
    let custom = setting_string("OcerzPath");
    let mut candidates: Vec<String> = Vec::new();
    if let Some(c) = custom.filter(|c| !c.is_empty()) {
        candidates.push(c);
    }
    candidates.push(join(&bundle, "Contents/Resources/aarchx/ocerz"));
    candidates.push(join(&crate::ns::dir_of(&bundle), "ocerz"));
    candidates.push(join(&home(), ".aarchx/ocerz"));
    candidates.push("/opt/homebrew/bin/ocerz".to_string());
    candidates.push("/usr/local/bin/ocerz".to_string());
    candidates.into_iter().find(|c| is_executable(c))
}

/// A Wine build the app can hand Windows programs to.
#[derive(Clone, Debug)]
pub struct WineBuild {
    pub name: String,
    pub wine: String,
}

/// The string under a key of a property list's top dictionary, when there is one.
pub fn plist_string(path: &str, key: &str) -> Option<String> {
    let info = plist(path)?;
    let v = info.objectForKey(&ns(key))?;
    v.downcast::<NSString>().ok().map(|s| s.to_string())
}

pub fn plist(path: &str) -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
    let url = NSURL::fileURLWithPath(&ns(path));
    // SAFETY: a property list's dictionaries have string keys, and its values are looked at by class.
    unsafe { NSDictionary::<NSString, AnyObject>::dictionaryWithContentsOfURL_error(&url) }.ok()
}

/// Wine builds on this Mac: WineHQ's app bundles wherever Launch Services or the
/// usual folders have them (MacNdCheese keeps its own in its deps), Whisky's,
/// the Game Porting Toolkit's and a wine on Homebrew's PATH.  Only x86_64 ones
/// count, and each appears once however many routes lead to it.
pub fn find_wines() -> Vec<WineBuild> {
    let mut found: Vec<WineBuild> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut add = |name: String, wine: &str| {
        let real = resolve_symlinks(wine);
        if seen.contains(&real) || !is_executable(&real) || macho_arches(&real) & ARCH_X86_64 == 0 {
            return;
        }
        seen.push(real.clone());
        found.push(WineBuild { name, wine: real });
    };

    let home = home();
    let mut apps: Vec<String> = Vec::new();
    for dir in [
        "/Applications".to_string(),
        join(&home, "Applications"),
        join(&home, "Library/Application Support/MacNCheese/deps"),
    ] {
        for n in ["Wine Staging.app", "Wine Stable.app", "Wine Devel.app"] {
            apps.push(join(&dir, n));
        }
    }
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    for bid in [
        "org.winehq.wine-staging.wine",
        "org.winehq.wine-stable.wine",
        "org.winehq.wine-devel.wine",
    ] {
        for u in workspace.URLsForApplicationsWithBundleIdentifier(&ns(bid)) {
            if let Some(p) = u.path() {
                apps.push(p.to_string());
            }
        }
    }
    for app in &apps {
        let wine = join(app, "Contents/Resources/wine/bin/wine");
        if !exists(&wine) {
            continue;
        }
        let version = plist_string(&join(app, "Contents/Info.plist"), "CFBundleShortVersionString");
        let mut name = strip_ext(&last_comp(app));
        if let Some(v) = version.filter(|v| !v.is_empty()) {
            name = format!("{name} {v}");
        }
        if app.contains("/MacNCheese/") {
            name.push_str(" (MacNdCheese)");
        }
        add(name, &wine);
    }
    add(
        "Whisky's Wine".to_string(),
        &join(
            &home,
            "Library/Application Support/com.isaacmarovitz.Whisky/Libraries/Wine/bin/wine64",
        ),
    );
    add(
        "Game Porting Toolkit".to_string(),
        "/usr/local/opt/game-porting-toolkit/bin/wine64",
    );
    for p in ["/opt/homebrew/bin/wine", "/usr/local/bin/wine", "/usr/local/bin/wine64"] {
        add(format!("{} ({})", last_comp(p), crate::ns::dir_of(p)), p);
    }
    found
}

/// The WinePrefix default, else $WINEPREFIX, else one of the app's own so no
/// other Wine setup's prefix is touched.
pub fn wine_prefix() -> String {
    let mut p = setting_string("WinePrefix").filter(|p| !p.is_empty());
    if p.is_none() {
        p = std::env::var("WINEPREFIX").ok().filter(|p| !p.is_empty());
    }
    let p = p.unwrap_or_else(|| join(&home(), "Library/Application Support/AArchX/Wine"));
    tilde_expand(&p)
}

/// Every place CrossOver.app may be: the CrossOverPath setting when there is one, and nothing else then, or
/// wherever Launch Services and the usual folders have it.
pub fn crossover_candidates() -> Vec<String> {
    if let Some(custom) = setting_string("CrossOverPath").filter(|c| !c.is_empty()) {
        return vec![tilde_expand(&custom)];
    }
    let mut candidates: Vec<String> = Vec::new();
    for u in objc2_app_kit::NSWorkspace::sharedWorkspace()
        .URLsForApplicationsWithBundleIdentifier(&ns("com.codeweavers.CrossOver"))
    {
        if let Some(p) = u.path() {
            candidates.push(p.to_string());
        }
    }
    let home = home();
    candidates.push("/Applications/CrossOver.app".to_string());
    candidates.push(join(&home, "Applications/CrossOver.app"));
    candidates.push(join(&home, "Downloads/CrossOver.app"));
    candidates
}

/// A path that stops existing by itself: inside the randomised read-only copy macOS runs a downloaded app
/// from, or on a volume that cannot be written, which is what an opened disk image is.
pub fn path_is_passing(path: &str) -> bool {
    if path.contains("/AppTranslocation/") {
        return true;
    }
    let url = NSURL::fileURLWithPath(&ns(path));
    // SAFETY: NSURLVolumeIsReadOnlyKey is a valid resource key constant.
    let readonly =
        unsafe { url.resourceValuesForKeys_error(&objc2_foundation::NSArray::from_slice(&[NSURLVolumeIsReadOnlyKey])) };
    match readonly {
        Ok(values) => {
            // SAFETY: the key is a valid resource key constant.
            let v: Option<Retained<AnyObject>> = unsafe { values.objectForKey(NSURLVolumeIsReadOnlyKey) };
            v.and_then(|v| v.downcast::<NSNumber>().ok())
                .is_some_and(|n| n.boolValue())
        }
        Err(_) => false,
    }
}

/// CrossOver.app, wherever it is.
pub fn find_crossover() -> Option<String> {
    crossover_candidates()
        .into_iter()
        .find(|c| is_executable(&join(c, "Contents/SharedSupport/CrossOver/bin/wineloader")))
}

/// Where CrossOver lives, for the launcher scripts: never a translocated copy,
/// whose path is gone once that copy quits.
pub fn crossover_home() -> Option<String> {
    crossover_candidates().into_iter().find(|c| {
        !c.contains("/AppTranslocation/") && is_executable(&join(c, "Contents/SharedSupport/CrossOver/bin/wine"))
    })
}

pub fn is_exe(path: &str) -> bool {
    path_ext(path).to_lowercase() == "exe"
}
