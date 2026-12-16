//! The resources Windows reads before the program runs: what it is called, what version it is, and
//! the manifest that says it never asks for elevation.
//!
//! Without them the exe has no product name, no version line and no manifest at all, which is what
//! an unsigned binary looks like when nobody said what it was. Endpoint protection scores that
//! worse than the same file with them, and a person looking at the file's properties sees nothing.
//!
//! windres comes with mingw. When it is not there the build still succeeds and says so in a
//! warning, because a missing version line is better than a build that will not run.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=resources/runapkpc.rc");
    println!("cargo:rerun-if-changed=resources/runapkpc.manifest");
    println!("cargo:rerun-if-env-changed=WINDRES");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Some(windres) = find_windres() else {
        println!(
            "cargo:warning=windres was not found, so the exe has no version information and no manifest. Set WINDRES to the full path of windres to fix that."
        );
        return;
    };

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let crate_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let resources = crate_dir.join("resources");
    let rc = resources.join("runapkpc.rc");
    let object = out_dir.join("resources.o");

    let run = Command::new(&windres)
        .arg("-I")
        .arg(&resources)
        .arg("-i")
        .arg(&rc)
        .arg("-o")
        .arg(&object)
        .arg("-O")
        .arg("coff")
        .status();

    match run {
        Ok(status) if status.success() => println!("cargo:rustc-link-arg={}", object.display()),
        Ok(status) => println!(
            "cargo:warning=windres failed ({status}), so the exe has no version information and no manifest"
        ),
        Err(why) => println!(
            "cargo:warning=windres could not be run ({why}), so the exe has no version information and no manifest"
        ),
    }
}

/// Where windres is. The environment first, because a build machine that has several toolchains
/// needs to say which one; then whatever is on the path; then the usual mingw folders.
fn find_windres() -> Option<PathBuf> {
    if let Ok(named) = std::env::var("WINDRES") {
        let path = PathBuf::from(named);
        if path.exists() {
            return Some(path);
        }
    }

    let path = std::env::var_os("PATH").unwrap_or_default();
    for folder in std::env::split_paths(&path) {
        for name in ["x86_64-w64-mingw32-windres", "windres"] {
            for suffix in ["", ".exe"] {
                let candidate = folder.join(format!("{name}{suffix}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    for folder in [r"C:\msys64\mingw64\bin", r"C:\mingw64\bin", r"C:\Program Files\mingw64\bin"] {
        for name in ["windres.exe", "x86_64-w64-mingw32-windres.exe"] {
            let candidate = PathBuf::from(folder).join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}
