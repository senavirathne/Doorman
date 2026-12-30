//! Gives the programs for Windows an icon, a name and a dialog. The other systems need nothing from here.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const FOLDER: &str = "App/Windows";

fn main() {
    println!("cargo:rerun-if-changed={FOLDER}");
    let variable = |name: &str| env::var(name).unwrap_or_default();
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let numbers = ["MAJOR", "MINOR", "PATCH"].map(|part| variable(&format!("CARGO_PKG_VERSION_{part}"))).join(",");
    let text = fs::read_to_string(Path::new(FOLDER).join("doorman.rc")).expect("it is there");
    let text = text.replace("VERSION_NUMBERS", &format!("{numbers},0"));
    let output = PathBuf::from(variable("OUT_DIR"));
    let (source, result) = (output.join("doorman.rc"), output.join("doorman.res"));
    fs::write(&source, text.replace("VERSION_TEXT", &variable("CARGO_PKG_VERSION"))).expect("the folder is there");

    let mut compiler = if variable("CARGO_CFG_TARGET_ENV") == "gnu" {
        let mut compiler = Command::new(format!("{}-w64-mingw32-windres", variable("CARGO_CFG_TARGET_ARCH")));
        compiler.args(["--output-format=coff", "--include-dir", FOLDER]).arg(&source).arg(&result);
        compiler
    } else {
        let mut compiler = Command::new(resource_compiler());
        compiler.args(["/nologo", "/i", FOLDER, "/fo"]).arg(&result).arg(&source);
        compiler
    };
    let is_done = compiler.status().is_ok_and(|status| status.success());
    assert!(is_done, "{compiler:?} doesn't work");
    println!("cargo:rustc-link-arg-bins={}", result.display());
}

/// The latest one of Microsoft, which is in no search path. Other systems have the one of LLVM.
fn resource_compiler() -> PathBuf {
    let versions = fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin").into_iter().flatten().flatten();
    let host = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let programs = versions.map(|version| version.path().join(host).join("rc.exe"));
    programs.filter(|program| program.exists()).max().unwrap_or_else(|| "llvm-rc".into())
}
