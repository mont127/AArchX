//! `cargo xtask <task>`: the build and test gates the C tree's Makefile ran.
//!
//! Every gate script under `tests/` runs `./ocerz` from the repository root, so `build` copies the release
//! binaries there. Like the Makefile, everything runs with `OCERZ_TCACHE=off` and `OCERZ_NO_CACHE_HOLDER=1`
//! unless the environment says otherwise, so no gate loads a translation another run stored.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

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

fn build() -> bool {
    if !run(cargo().args(["build", "--release", "-p", "ocerz", "--bins"])) {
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

fn apis() -> bool {
    bash("tools/sdkgen.sh", &["--all"])
}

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
    let task = env::args().nth(1).unwrap_or_default();
    let ok = match task.as_str() {
        "build" => build(),
        "unit" => unit(),
        "guest" => guest(),
        "check" => check(),
        "apis" => apis(),
        _ => {
            eprintln!("usage: cargo xtask <build|unit|guest|check|apis>");
            false
        }
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
