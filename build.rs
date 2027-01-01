// Embeds the icon. Needs `windres` (ships with MinGW / LLVM-MinGW).
use std::{env, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/harfflip.ico");
    let out = format!("{}/icon.o", env::var("OUT_DIR").unwrap());
    let status = Command::new("windres").args(["app.rc", "-O", "coff", "-o", &out]).status();
    assert!(status.expect("windres not found on PATH").success(), "windres failed");
    println!("cargo:rustc-link-arg-bins={out}");
}
