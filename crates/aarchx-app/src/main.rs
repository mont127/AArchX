//! AArchX.app: runs the Intel programs dropped on it under ocerz.
//!
//! A program reaches it by being dropped on its window or its Dock icon, by Open With in Finder, or through Choose.
//! Each one runs as `ocerz [-native] [-fex] <path>` with its output in ~/Library/Logs/AArchX, and the window lists
//! every run with how it ended.  ocerz is looked for inside the bundle, then beside it, then in ~/.aarchx and
//! Homebrew's bin.  A Windows program runs as `ocerz <wine> <path>` with a Wine build found on the Mac, in a prefix of
//! the app's own.  CrossOver bottles can be switched to AArchX one by one: the bottle's `[Wine]` BinPath, CrossOver's
//! documented way to use another Wine, puts two small scripts ahead of CrossOver's own bin, and they run CrossOver's
//! wineloader and wineserver under ocerz instead of Rosetta.  CrossOver's own files are not modified.  Those scripts,
//! and the one put in place of each launcher of a switched bottle, find ocerz and CrossOver when they run, and every
//! start of the app writes them again, so that a bottle follows the AArchX and the CrossOver that are installed now
//! rather than the ones that were there when it was switched.  tests/run_app_tests.sh builds this crate with the
//! `apptest` feature and runs what it writes.  -fex, FEX-Emu's translator in place of AArchX's, applies to 64-bit
//! Intel Mac programs only: 32-bit ones and Wine need memory FEXCore cannot be given.  The app also keeps itself up to
//! date: see `update`.
#![cfg_attr(feature = "apptest", allow(dead_code))]

mod crossover;
mod locate;
mod macho;
mod ns;
mod run;
mod update;

#[cfg(feature = "apptest")]
mod apptest;

#[cfg(not(feature = "apptest"))]
mod bottles;
#[cfg(not(feature = "apptest"))]
mod delegate;
#[cfg(not(feature = "apptest"))]
mod dispatch;
#[cfg(not(feature = "apptest"))]
mod launching;
#[cfg(not(feature = "apptest"))]
mod layout;
#[cfg(not(feature = "apptest"))]
mod updating;
#[cfg(not(feature = "apptest"))]
mod views;
#[cfg(not(feature = "apptest"))]
mod window;

#[cfg(feature = "apptest")]
fn main() {
    let code = objc2::rc::autoreleasepool(|_| apptest::main());
    std::process::exit(code);
}

#[cfg(not(feature = "apptest"))]
fn main() {
    objc2::rc::autoreleasepool(|_| delegate::main());
}
