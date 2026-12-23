//! CrossOver bottles switched to AArchX: the two scripts that stand in for CrossOver's wineloader and wineserver,
//! the BinPath of a bottle's cxbottle.conf, and the script put in place of each launcher of a switched bottle.

use std::ffi::{CString, c_char, c_int};

use objc2_foundation::NSDictionary;

use crate::locate::{crossover_home, find_ocerz, path_is_passing, plist};
use crate::ns::{
    exists, exists_dir, home, join, list_dir, move_item, ns, path_ext, read_text, remove_item, set_mode,
    trim_whitespace, write_text,
};

pub fn crossover_bottles() -> String {
    join(&home(), "Library/Application Support/CrossOver/Bottles")
}

pub fn crossover_shims() -> String {
    join(&home(), "Library/Application Support/AArchX/CrossOver/bin")
}

/// The same two scripts with -native, for a bottle whose Wine is to run against the Mac's own libraries.  The
/// name begins with the other directory's, so that either one in a BinPath marks the bottle as AArchX's.
pub fn crossover_shims_native() -> String {
    format!("{}-native", crossover_shims())
}

fn crossover_binpath(native: bool) -> String {
    format!(
        "{}:${{CX_ROOT}}/bin",
        if native {
            crossover_shims_native()
        } else {
            crossover_shims()
        }
    )
}

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// wineloader and wineserver in the shim directory, each running CrossOver's
/// own binary of that name under ocerz, or as it is when ocerz has gone.  WINELOADER and WINESERVER go back to
/// CrossOver's real binaries, so the processes Wine starts itself are x86 ones,
/// which ocerz keeps under itself.
///
/// The script looks for ocerz when it runs.  It used to name one path, the ocerz of the AArchX that wrote it,
/// and a bottle went on running under that one whatever was installed since: a bottle switched by a build of
/// 0.9 still ran under 0.9 beside an installed 1.0.3, at twice the time to start a Windows program, and a
/// bottle switched by a copy that was then moved went back to Rosetta without a word.  The path written here
/// is still tried first, the places AArchX installs an ocerz after it, and every start of the app writes the
/// scripts again (refresh_crossover), so the AArchX opened last is the one bottles use.
///
/// Both scripts set SDL_NO_SIGNAL_HANDLERS.  The winedevice.exe that hosts Wine's game-controller driver loads
/// SDL, and SDL catches signal 15 to make a quit event of it that nothing in Wine reads: that one process
/// ignores the signal every other Wine process dies of.  macOS sends it to all of a launcher's processes at
/// once when a launcher that has already exited is force-quit from the Dock, wineserver among them, and
/// wineserver leaves at once without ending its programs as it does when it shuts down by itself.  So that
/// winedevice.exe stayed, with nothing left that would end it: one of a Steam bottle was found running hours
/// after its session.  Rosetta leaves the same process behind; with the variable set none is left.
pub fn write_crossover_shims(ocerz: &str) -> bool {
    let shims = crossover_shims();
    let shims_native = crossover_shims_native();
    for dir in [&shims, &shims_native] {
        let native = *dir == shims_native;
        if !crate::ns::create_dir(dir, true) {
            return false;
        }
        for name in ["wineloader", "wineserver"] {
            let script = format!(
                "#!/bin/sh\n\
                 # Written by AArchX.app: CrossOver's own {name}, run by ocerz{mode} instead of Rosetta.\n\
                 # The first ocerz is the one of the AArchX opened last; the others are where AArchX installs one.\n\
                 export WINELOADER=\"$CX_ROOT/bin/wineloader\"\n\
                 export WINESERVER=\"$CX_ROOT/bin/wineserver\"\n\
                 # SDL in Wine's game-controller driver would catch signal 15 and leave a winedevice.exe behind.\n\
                 export SDL_NO_SIGNAL_HANDLERS=1\n\
                 for ocerz in {quoted} \"$HOME/.aarchx/ocerz\" /Applications/AArchX.app/Contents/Resources/aarchx/ocerz \\\n\
                 \x20   \"$HOME/Applications/AArchX.app/Contents/Resources/aarchx/ocerz\" /opt/homebrew/bin/ocerz /usr/local/bin/ocerz; do\n\
                 \x20   [ -x \"$ocerz\" ] && exec \"$ocerz\"{flag} -- \"$CX_ROOT/bin/{name}\" \"$@\"\n\
                 done\n\
                 exec \"$CX_ROOT/bin/{name}\" \"$@\"\n",
                mode = if native { " in native mode" } else { "" },
                quoted = shell_quote(ocerz),
                flag = if native { " -native" } else { "" },
            );
            let path = join(dir, name);
            if !write_text(&path, &script) {
                return false;
            }
            set_mode(&path, 0o755);
        }
    }
    true
}

/// The `[Wine]` "BinPath" line of a cxbottle.conf, as an index into its lines, or
/// None; the second value is the index of the `[Wine]` header.
fn binpath_line(lines: &[String]) -> (Option<usize>, Option<usize>) {
    let mut section = String::new();
    let mut found = None;
    let mut wine_at = None;
    for (i, line) in lines.iter().enumerate() {
        let t = trim_whitespace(line);
        if t.starts_with('[') {
            section = t;
            if section.eq_ignore_ascii_case("[Wine]") && wine_at.is_none() {
                wine_at = Some(i);
            }
            continue;
        }
        if section.eq_ignore_ascii_case("[Wine]") && t.starts_with("\"BinPath\"") {
            found = Some(i);
        }
    }
    (found, wine_at)
}

fn lines_of(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_string).collect()
}

pub fn bottle_uses_aarchx(conf: &str) -> bool {
    let Some(text) = read_text(conf) else { return false };
    let lines = lines_of(&text);
    matches!(binpath_line(&lines).0, Some(i) if lines[i].contains(&crossover_shims()))
}

/// Whether a switched bottle's BinPath names the scripts that pass -native.
pub fn bottle_is_native(conf: &str) -> bool {
    let Some(text) = read_text(conf) else { return false };
    let lines = lines_of(&text);
    matches!(binpath_line(&lines).0, Some(i) if lines[i].contains(&format!("{}:", crossover_shims_native())))
}

/// Sets or removes the bottle's BinPath; native picks the scripts that pass
/// -native.  A BinPath someone else set is left alone and reported as a
/// failure.
pub fn set_bottle_aarchx(conf: &str, on: bool, native: bool) -> bool {
    let Some(text) = read_text(conf) else { return false };
    let mut lines = lines_of(&text);
    let (i, wine_at) = binpath_line(&lines);
    let ours = matches!(i, Some(i) if lines[i].contains(&crossover_shims()));
    if i.is_some() && !ours {
        return false;
    }
    let line = format!("\"BinPath\" = \"{}\"", crossover_binpath(native));
    if on && ours {
        lines[i.unwrap_or(0)] = line;
    } else if on && let Some(w) = wine_at {
        lines.insert(w + 1, line);
    } else if on {
        lines.extend(["[Wine]".to_string(), line, String::new()]);
    } else if ours {
        lines.remove(i.unwrap_or(0));
    } else {
        return true;
    }
    write_text(conf, &lines.join("\n"))
}

/// The launchers CrossOver wrote for a bottle into ~/Applications/CrossOver,
/// each naming its bottle in its Info.plist.
fn crossover_launchers(bottle: &str) -> Vec<String> {
    let root = join(&home(), "Applications/CrossOver");
    let mut found = Vec::new();
    let Some(e) = crate::ns::fm().enumeratorAtPath(&ns(&root)) else {
        return found;
    };
    while let Some(rel) = e.nextObject() {
        let rel = rel.to_string();
        if path_ext(&rel) != "app" {
            continue;
        }
        e.skipDescendants();
        let app = join(&root, &rel);
        let Some(info) = plist(&join(&app, "Contents/Info.plist")) else {
            continue;
        };
        if string_in(&info, "CXHelperAppBottleName").is_some_and(|b| b == bottle)
            && string_in(&info, "CFBundleExecutable").is_some_and(|e| !e.is_empty())
        {
            found.push(app);
        }
    }
    found
}

fn string_in(info: &NSDictionary<objc2_foundation::NSString, objc2::runtime::AnyObject>, key: &str) -> Option<String> {
    info.objectForKey(&ns(key))?
        .downcast::<objc2_foundation::NSString>()
        .ok()
        .map(|s| s.to_string())
}

const LAUNCHER_MARK: &str = "# Written by AArchX.app";

/// What a switched launcher runs.  Opened from Finder, the Dock or CrossOver,
/// with no arguments, it runs the command CrossOver wrote for the program (its
/// CrossOverHelperCommand, a script that calls CrossOver's wine with the bottle
/// and the program) as it is: the launcher itself would add
/// --enable-alt-loader, whose processes do not run under ocerz yet.  With
/// arguments it is CrossOver asking for the launcher itself, and the original
/// gets them.  The script becomes that command, so the launcher stays running
/// while the program does, as CrossOver's own launcher would.
///
/// CrossOver's command names its wine by a full path, the path of the CrossOver that wrote it, and that path
/// is dead once CrossOver has moved: one first opened from Downloads ran from a randomised copy
/// (/private/var/folders/.../AppTranslocation/...) and wrote that into every command, and dragging it to
/// Applications afterwards rewrote none of them.  The script used to run the command whenever the file was
/// there, so each launcher of such a bottle ended at once with status 126 and nothing on screen.  It now looks
/// at the path first, and when no wine is there, gives the same command to the CrossOver that is here: the
/// one the app found, or one in the usual places.  Its last resort used to hand the command file itself to
/// wine --start, which is a shell script and not a program of the bottle; the last resort is CrossOver's own
/// launcher now, under Rosetta.
fn launcher_script(exe: &str, crossover: Option<&str>) -> String {
    let template = "#!/bin/sh\n\
        @MARK@: starts this program through CrossOver's own wine without its\n\
        # alternate loader, so it runs under AArchX instead of Rosetta.  Switching the\n\
        # bottle off in AArchX puts the original launcher back.\n\
        here=$(cd \"$(dirname \"$0\")\" && pwd)\n\
        orig=\"$here/@EXE@.cx-original\"\n\
        case \"$1\" in ''|-psn_*) ;; *) exec \"$orig\" \"$@\" ;; esac\n\
        info=\"$here/../Info.plist\"\n\
        target=$(/usr/bin/plutil -extract CrossOverHelperCommand raw \"$info\" 2>/dev/null | /usr/bin/sed 's/^\"//; s/\"$//')\n\
        if [ -f \"$target\" ]; then\n\
        \x20   # CrossOver's command names its wine by a full path, which is dead once CrossOver has moved.\n\
        \x20   theirs=$(/usr/bin/sed -n 's/^exec \"\\([^\"]*\\)\".*/\\1/p' \"$target\" | /usr/bin/head -1)\n\
        \x20   if [ -x \"$target\" ] && { [ -z \"$theirs\" ] || [ -x \"$theirs\" ]; }; then\n\
        \x20       exec \"$target\"\n\
        \x20   fi\n\
        \x20   # The same command, with the wine of the CrossOver that is here in place of the dead one.\n\
        \x20   for app in @CROSSOVER@ /Applications/CrossOver.app \"$HOME/Applications/CrossOver.app\"; do\n\
        \x20       wine=\"$app/Contents/SharedSupport/CrossOver/bin/wine\"\n\
        \x20       if [ -n \"$theirs\" ] && [ -x \"$wine\" ]; then\n\
        \x20           exec /bin/sh -c \"$(/usr/bin/sed 's/^exec \"[^\"]*\"/exec \"$0\"/' \"$target\")\" \"$wine\"\n\
        \x20       fi\n\
        \x20   done\n\
        fi\n\
        exec \"$orig\" \"$@\"\n";
    template.replace("@MARK@", LAUNCHER_MARK).replace("@EXE@", exe).replace(
        "@CROSSOVER@",
        &shell_quote(crossover.unwrap_or("/Applications/CrossOver.app")),
    )
}

/// Points one launcher at that script, keeping its own executable beside it as
/// `<name>.cx-original`, or puts the original back.  Unticking leaves a launcher
/// CrossOver has written again since as CrossOver wrote it.  Ticking takes such
/// a launcher as the original from then on: it used to find the older
/// `<name>.cx-original` still beside it and refuse, so a launcher CrossOver had
/// written again could never be switched again.
fn set_launcher_aarchx(app: &str, on: bool, crossover: Option<&str>) -> bool {
    let Some(info) = plist(&join(app, "Contents/Info.plist")) else {
        return false;
    };
    let exe = string_in(&info, "CFBundleExecutable").unwrap_or_default();
    if exe.is_empty() {
        return false;
    }
    let path = join(&join(app, "Contents/MacOS"), &exe);
    let orig = format!("{path}.cx-original");
    let current = read_text(&path);
    let ours = current.is_some_and(|c| c.contains(LAUNCHER_MARK));
    let wrapped = exists(&orig);
    if !on {
        if !wrapped || !ours {
            return true;
        }
        return remove_item(&path) && move_item(&orig, &path);
    }
    let mut moved = false;
    if !wrapped {
        if !move_item(&path, &orig) {
            return false;
        }
        moved = true;
    } else if !ours && exists(&path) {
        if !remove_item(&orig) || !move_item(&path, &orig) {
            return false;
        }
        moved = true;
    }
    if !write_text(&path, &launcher_script(&exe, crossover)) || !set_mode(&path, 0o755) {
        if moved {
            remove_item(&path);
            move_item(&orig, &path);
        }
        return false;
    }
    true
}

/// Every launcher of a bottle; false if any of them could not be changed.
pub fn set_launchers_aarchx(bottle: &str, on: bool) -> bool {
    let crossover = crossover_home();
    let mut ok = true;
    for app in crossover_launchers(bottle) {
        ok = set_launcher_aarchx(&app, on, crossover.as_deref()) && ok;
    }
    ok
}

/// Bottles switched by an earlier AArchX go on using what that one wrote: the path of its ocerz in the two
/// scripts, and launcher scripts as it wrote them.  So each start of the app writes both again, when this copy
/// is one that stays where it is.  Nothing is written for someone who never switched a bottle.
pub fn refresh_crossover() {
    let Some(ocerz) = find_ocerz() else { return };
    let (there, is_dir) = exists_dir(&crossover_shims());
    if path_is_passing(&ocerz) || !there || !is_dir {
        return;
    }
    write_crossover_shims(&ocerz);
    let dir = crossover_bottles();
    for b in list_dir(&dir) {
        if bottle_uses_aarchx(&join(&join(&dir, &b), "cxbottle.conf")) {
            set_launchers_aarchx(&b, true);
        }
    }
}

unsafe extern "C" {
    fn removexattr(path: *const c_char, name: *const c_char, options: c_int) -> c_int;
}

const XATTR_NOFOLLOW: c_int = 0x0001;

/// A copy downloaded with a browser carries the quarantine flag on every file;
/// once the user has let the app open, ocerz inside it must not be stopped
/// again on its own.
pub fn clear_own_quarantine() {
    let res = join(&crate::locate::bundle_path(), "Contents/Resources/aarchx");
    let e = crate::ns::fm().enumeratorAtPath(&ns(&res));
    let strip = |path: &str, options: c_int| {
        if let Ok(p) = CString::new(path) {
            // SAFETY: both strings are NUL-terminated and outlive the call.
            unsafe { removexattr(p.as_ptr(), c"com.apple.quarantine".as_ptr(), options) };
        }
    };
    strip(&res, 0);
    if let Some(e) = e {
        while let Some(rel) = e.nextObject() {
            strip(&join(&res, &rel.to_string()), XATTR_NOFOLLOW);
        }
    }
}
