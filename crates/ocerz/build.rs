//! Link setup for the two `ocerz` binaries, and the optional FEXCore shim.
//!
//! `ocerz` imports libSystem's sub-libraries weakly, ahead of libSystem itself, so that dyld binds each import
//! where it lives and a symbol a macOS lacks loads as null instead of failing the launch (see `src/syslink.rs`).
//! `ocerz-umbrella` links through libSystem alone and is what `ocerz` re-executes when that weak binding cannot
//! work.

use std::env;
use std::path::PathBuf;
use std::process::Command;

const SYSLIBS: [&str; 12] = [
    "system_c",
    "system_kernel",
    "system_pthread",
    "system_malloc",
    "system_platform",
    "dyld",
    "system_m",
    "system_info",
    "dispatch",
    "system_blocks",
    "compiler_rt",
    "launch",
];

fn sdk_path() -> PathBuf {
    let out = Command::new("xcrun")
        .args(["--show-sdk-path"])
        .output()
        .expect("xcrun --show-sdk-path (install the Xcode Command Line Tools)");
    assert!(out.status.success(), "xcrun --show-sdk-path failed");
    PathBuf::from(String::from_utf8(out.stdout).expect("SDK path is UTF-8").trim())
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/asm");
    println!("cargo::rerun-if-env-changed=FEX_DIR");

    let target = env::var("TARGET").unwrap_or_default();
    if target != "aarch64-apple-darwin" {
        panic!("ocerz runs only on Apple silicon macOS (aarch64-apple-darwin), not {target}");
    }

    let sysdir = sdk_path().join("usr/lib/system");
    for lib in SYSLIBS {
        let tbd = sysdir.join(format!("lib{lib}.tbd"));
        println!("cargo::rustc-link-arg-bin=ocerz=-Wl,-weak_library,{}", tbd.display());
    }
    println!("cargo::rustc-link-lib=dylib=compression");
    println!("cargo::rustc-link-lib=dylib=objc");
    println!("cargo::rustc-link-lib=dylib=z");

    #[cfg(feature = "fex")]
    fex::build();
}

#[cfg(feature = "fex")]
mod fex {
    //! Compiles `fex/shim.cpp`, the C++ glue FEXCore's API requires, and links FEXCore's static libraries.
    use std::env;
    use std::path::PathBuf;
    use std::process::Command;

    pub fn build() {
        let dir =
            PathBuf::from(env::var("FEX_DIR").expect("--features fex needs FEX_DIR=<dir from tools/fex-build.sh>"));
        let src = dir.join("FEX");
        let bld = dir.join("build");
        println!("cargo::rerun-if-changed=fex/shim.cpp");
        let mut shim = cc::Build::new();
        if env::var_os("MACOSX_DEPLOYMENT_TARGET").is_none() {
            shim.flag("-mmacosx-version-min=12.0"); // what the app and a FEXCore of tools/fex-build.sh ask for
        }
        shim.cpp(true)
            .std("c++20")
            .file("fex/shim.cpp")
            .include(src.join("FEXCore/include"))
            .include(bld.join("include"))
            .include(src.join("External/fmt/include"))
            .include(src.join("External/unordered_dense/include"))
            .define("ARCHITECTURE_arm64", "1")
            .define("JIT_ARM64", None)
            .define("FEX_DISABLE_TELEMETRY", "1")
            .define("FEXCORE_HAS_PRESERVE_ALL_ATTR", "1")
            .define("FEX_HAS_PRESERVE_ALL_ATTR", "1")
            .define("FEXCORE_PRESERVE_ALL_ATTR", "__attribute__((preserve_all))")
            .define("FEX_PRESERVE_ALL_ATTR", "__attribute__((preserve_all))")
            .flag("-Wno-unused-parameter")
            .compile("ocerz_fex_shim");
        for (sub, lib) in [
            ("FEXCore/Source", "FEXCore"),
            ("FEXCore/Source", "FEXCore_Base"),
            ("FEXCore/Source", "JemallocDummy"),
            ("External/fmt", "fmt"),
            ("External/xxhash/cmake_unofficial", "xxhash"),
            ("External/SoftFloat-3e", "softfloat_3e"),
            ("External/cephes", "cephes_128bit"),
        ] {
            println!("cargo::rustc-link-search=native={}", bld.join(sub).display());
            println!("cargo::rustc-link-lib=static={lib}");
        }
        println!("cargo::rustc-link-lib=dylib=c++");
        // FEXCore asks clang's runtime which macOS this is, and rustc links without that library.
        let out = Command::new("clang")
            .arg("-print-resource-dir")
            .output()
            .expect("clang -print-resource-dir (install the Xcode Command Line Tools)");
        let resources = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        println!(
            "cargo::rustc-link-search=native={}",
            resources.join("lib/darwin").display()
        );
        println!("cargo::rustc-link-lib=static:-bundle=clang_rt.osx");
    }
}
