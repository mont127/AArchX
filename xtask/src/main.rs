//! `cargo xtask <task>`: the build and test gates the C tree's Makefile ran.
//!
//! Every gate script under `tests/` runs `./ocerz` from the repository root, so `build` copies the release
//! binaries there. Like the Makefile, everything runs with `OCERZ_TCACHE=off` and `OCERZ_NO_CACHE_HOLDER=1`
//! unless the environment says otherwise, so no gate loads a translation another run stored.

mod compare;
mod parity;

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf()
}

fn run(cmd: &mut Command) -> bool {
    eprintln!("xtask: {cmd:?}");
    match cmd.current_dir(root()).status() {
        Ok(s) => s.success(),
        Err(e) => {
            eprintln!("xtask: cannot run {cmd:?}: {e}");
            false
        }
    }
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

fn bash(script: &str, args: &[&str]) -> bool {
    run(Command::new("bash").arg(script).args(args))
}

/// The two binaries, with FEXCore when `FEX_DIR` names a tree tools/fex-build.sh made.
fn build() -> bool {
    let mut cargo = cargo();
    cargo.args(["build", "--release", "--locked", "-p", "ocerz", "--bins"]);
    if env::var_os("FEX_DIR").is_some() {
        cargo.args(["--features", "fex"]);
    }
    if !run(&mut cargo) {
        return false;
    }
    for bin in ["ocerz", "ocerz-umbrella"] {
        let from = root().join("target/release").join(bin);
        let to = root().join(bin);
        let _ = std::fs::remove_file(&to);
        if let Err(e) = std::fs::copy(&from, &to) {
            eprintln!("xtask: copy {} -> {}: {e}", from.display(), to.display());
            return false;
        }
    }
    true
}

fn unit() -> bool {
    run(cargo()
        .args(["test", "-p", "ocerz", "--tests"])
        .env("OCERZ_NO_ARM_EXEC", "1"))
}

fn guest() -> bool {
    run(Command::new("make").args(["-C", "tests/guest"]))
}

/// The phases of the C tree's `make check`, in its order.
fn check() -> bool {
    let gates: &[(&str, &[&str])] = &[
        ("tests/run_guest_tests.sh", &["--no-jit"]),
        ("tests/run_guest_tests.sh", &[]),
        ("tests/run_diff_test.sh", &[]),
        ("tests/run_diff32.sh", &["."]),
        ("tests/run_dynamic_tests.sh", &[]),
        ("tests/run_native_tests.sh", &[]),
        ("tests/run_guest_library_tests.sh", &[]),
        ("tests/run_native_cxx_tests.sh", &[]),
        ("tests/run_native_framework_tests.sh", &[]),
        ("tests/run_native_format_tests.sh", &[]),
        ("tests/run_native_swift_tests.sh", &[]),
        ("tests/run_native_swift_overlay_tests.sh", &[]),
        ("tests/run_native_cache_swift_tests.sh", &[]),
        ("tests/run_app_tests.sh", &[]),
    ];
    build() && apis() && unit() && guest() && gates.iter().all(|(s, a)| bash(s, a))
}

/// The i386 databases m32 needs, in the Makefile's order.
const APIS32_LIBS: [&str; 32] = [
    "libSystem",
    "CoreFoundation",
    "libobjc",
    "Foundation",
    "CoreGraphics",
    "AppKit",
    "libz",
    "SystemConfiguration",
    "Security",
    "CFNetwork",
    "WebKit",
    "CoreServices",
    "CoreMedia",
    "CoreVideo",
    "libiconv",
    "IOKit",
    "Carbon",
    "AudioToolbox",
    "libbz2",
    "CoreAudio",
    "ForceFeedback",
    "QuartzCore",
    "OpenGL",
    "libGL",
    "Accelerate",
    "ApplicationServices",
    "CoreText",
    "OpenAL",
    "AudioUnit",
    "libcurl",
    "ImageIO",
    "GLUT",
];

/// The macOS SDK's version, which names the generated databases' directory.
fn sdk_version() -> Option<String> {
    let out = Command::new("xcrun").arg("--show-sdk-version").output().ok()?;
    let v = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

/// What the databases are generated from.
fn api_inputs() -> Vec<PathBuf> {
    let root = root();
    let mut inputs = vec![root.join("tools/sdkgen.sh")];
    for dir in [
        "tools/sdkgen",
        "tools/sdkgen/headers",
        "tools/sdkgen/own",
        "crates/sdkgen/src",
        "crates/sdkgen/src/bin",
    ] {
        let entries = std::fs::read_dir(root.join(dir)).into_iter().flatten().flatten();
        inputs.extend(entries.map(|e| e.path()).filter(|p| p.is_file()));
    }
    inputs
}

/// Whether `stamp` is there and no older than the generator and its inputs.
fn up_to_date(stamp: &Path) -> bool {
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    time(stamp).is_some_and(|made| api_inputs().iter().all(|p| time(p).is_some_and(|t| t <= made)))
}

/// Runs sdkgen.sh for one library, answering what it printed if it fails.
fn sdkgen(lib: &str, before: &[&str], dir: &str) -> Result<(), String> {
    let out = Command::new("bash")
        .args(["tools/sdkgen.sh", "--no-baseline"])
        .args(before)
        .args([lib, dir])
        .env("SDKGEN_BIN", root().join("target/release/sdkgen"))
        .current_dir(root())
        .output()
        .map_err(|e| format!("cannot run sdkgen for {lib}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let printed = [out.stdout, out.stderr].concat();
    Err(format!("{}sdkgen failed for {lib}", String::from_utf8_lossy(&printed)))
}

/// Generates `libs` into `dir`, several at once, unless its stamp says they are current.
fn generate(dir: &str, before: &[&str], libs: &[String]) -> bool {
    let Some(version) = sdk_version() else {
        eprintln!("xtask: xcrun --show-sdk-version failed (DEVELOPER_DIR=/Library/Developer/CommandLineTools?)");
        return false;
    };
    let stamp = root().join(dir).join(format!(".generated-{version}"));
    if up_to_date(&stamp) {
        return true;
    }
    if !run(cargo().args(["build", "--release", "--locked", "-p", "sdkgen", "--bin", "sdkgen"])) {
        return false;
    }
    eprintln!("xtask: generating {dir} from the macOS {version} SDK");
    let jobs = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                while !failed.load(Relaxed)
                    && let Some(lib) = libs.get(next.fetch_add(1, Relaxed))
                {
                    if let Err(e) = sdkgen(lib, before, dir) {
                        eprintln!("xtask: {e}");
                        failed.store(true, Relaxed);
                    }
                }
            });
        }
    });
    !failed.into_inner() && std::fs::write(&stamp, b"").is_ok()
}

fn apis() -> bool {
    let list = std::fs::read_to_string(root().join("tools/sdkgen/libraries")).unwrap_or_default();
    let libs: Vec<String> = list
        .lines()
        .filter_map(|l| l.strip_prefix("library")?.split_whitespace().next())
        .map(String::from)
        .collect();
    !libs.is_empty() && generate("runtime/apis", &[], &libs)
}

fn apis32() -> bool {
    apis() && generate("runtime/apis32", &["--guest", "i386"], &APIS32_LIBS.map(String::from))
}

/// The phases of the C tree's `make check-m32`; `unit` runs the harness's other half.
fn check_m32() -> bool {
    build()
        && apis32()
        && bash("tests/m32/dbcheck.sh", &[])
        && run(cargo()
            .args(["test", "-p", "ocerz", "--test", "m32", "--", "carbon"])
            .env("OCERZ_NO_ARM_EXEC", "1"))
        && bash("tests/run_m32_tests.sh", &[])
        && run(Command::new("bash")
            .args(["tests/run_m32_tests.sh", "high8", "shiftmem"])
            .env("OCERZ_NO_HIGH8_ARITH", "1")
            .env("OCERZ_NO_SHIFT_MEM_IMM", "1"))
}

/// A step that cannot fail quietly: says what failed.
fn step(what: &str, done: std::io::Result<()>) -> bool {
    if let Err(e) = &done {
        eprintln!("xtask: {what}: {e}");
    }
    done.is_ok()
}

/// AArchX.app, a window that runs whatever Intel program is dropped on it under the ocerz it finds: inside its own
/// bundle, beside it, in ~/.aarchx or in Homebrew's bin.  It is signed ad hoc, which seals the bundle.
fn app() -> bool {
    use std::fs;
    let root = root();
    let (bundle, iconset) = (root.join("AArchX.app"), root.join("target/AppIcon.iconset"));
    let contents = bundle.join("Contents");
    let built = root.join("target/release");
    let plist = || {
        let text = fs::read_to_string(root.join("app/Info.plist"))?;
        fs::write(
            contents.join("Info.plist"),
            text.replace("@VERSION@", env!("CARGO_PKG_VERSION")),
        )
    };
    let fresh = |dir: &Path| if dir.exists() { fs::remove_dir_all(dir) } else { Ok(()) };
    run(cargo().args(["build", "--release", "--locked", "-p", "aarchx-app", "--bins"]))
        && step("remove the old app", fresh(&bundle).and_then(|()| fresh(&iconset)))
        && step(
            "make the bundle",
            fs::create_dir_all(contents.join("MacOS")).and_then(|()| fs::create_dir_all(contents.join("Resources"))),
        )
        && step(
            "copy the program",
            fs::copy(built.join("AArchX"), contents.join("MacOS/AArchX")).map(drop),
        )
        && run(Command::new(built.join("aarchx-icon")).arg(&iconset))
        && run(Command::new("iconutil")
            .args(["-c", "icns", "-o"])
            .arg(contents.join("Resources/AppIcon.icns"))
            .arg(&iconset))
        && step("write Info.plist", plist())
        && run(Command::new("codesign").args(["--force", "-s", "-"]).arg(&bundle))
}

const USAGE: &str = "usage: cargo xtask <task>
  build                      ocerz and ocerz-umbrella, with -fex when FEX_DIR is set
  app                        AArchX.app
  unit, guest                the unit tests; the guest test programs
  check                      every gate but the 32-bit one, in order
  check-m32                  the 32-bit gate
  native-cxx, native-frameworks, native-formats, native-swift,
  native-swift-overlays, native-cache-swift, app-tests, diff32
                             one gate of check
  i386diff [options]         32-bit decoding against capstone: a coverage figure, not a gate
  apis, apis32               the API databases, from this Mac's SDK
  steam32                    the Steamworks database (downloads Valve's headers)
  guest-cxx, guest-swift, guest-swift-overlays
                             x86_64 runtimes for native mode (they download)
  parity <C tree>            what the C AArchX has that this one lost
  compare <C tree> [runs]    speed and memory beside the C build and Rosetta
";

fn main() -> ExitCode {
    // SAFETY: single-threaded, before any child process is spawned.
    unsafe {
        if env::var_os("OCERZ_TCACHE").is_none() {
            env::set_var("OCERZ_TCACHE", "off");
        }
        if env::var_os("OCERZ_NO_CACHE_HOLDER").is_none() {
            env::set_var("OCERZ_NO_CACHE_HOLDER", "1");
        }
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let gate = |script: &str| build() && bash(&format!("tests/run_{script}_tests.sh"), &[]);
    let ok = match args[..] {
        ["build"] => build(),
        ["unit"] => unit(),
        ["guest"] => guest(),
        ["guest-cxx"] => bash("tools/build_guest_cxx.sh", &[]),
        ["guest-swift"] => bash("tools/install_guest_swift.sh", &[]),
        ["guest-swift-overlays"] => bash("tools/install_guest_swift_overlays.sh", &[]),
        ["check"] => check(),
        ["check-m32"] => check_m32(),
        ["native-cxx"] => gate("native_cxx"),
        ["native-frameworks"] => gate("native_framework"),
        ["native-formats"] => gate("native_format"),
        ["native-swift"] => gate("native_swift"),
        ["native-swift-overlays"] => apis() && gate("native_swift_overlay"),
        ["native-cache-swift"] => apis() && gate("native_cache_swift"),
        ["app-tests"] => bash("tests/run_app_tests.sh", &[]),
        ["diff32"] => bash("tests/run_diff32.sh", &["."]),
        ["i386diff", ref rest @ ..] => bash("tools/i386diff.sh", &[&["."], rest].concat()),
        ["apis"] => apis(),
        ["apis32"] => apis32(),
        ["steam32"] => bash("tools/steamgen.sh", &[]),
        ["app"] => app(),
        ["parity", c] => parity::parity(&root(), Path::new(c)),
        ["compare", c] => compare::compare(&root(), Path::new(c), 3),
        ["compare", c, runs] => runs.parse().is_ok_and(|n| compare::compare(&root(), Path::new(c), n)),
        _ => {
            eprint!("{USAGE}");
            false
        }
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
