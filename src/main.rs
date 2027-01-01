//! HarfFlip: one shortcut flips what you just typed between Arabic and English.
//! Win+Space on Windows, Globe+Space on a Mac.
#![windows_subsystem = "windows"]

#[cfg_attr(windows, path = "windows/app.rs")]
#[cfg_attr(target_os = "macos", path = "mac/app.rs")]
mod app;
#[cfg_attr(windows, path = "windows/clipboard.rs")]
#[cfg_attr(target_os = "macos", path = "mac/clipboard.rs")]
mod clipboard;
mod convert;
#[cfg(target_os = "macos")]
#[path = "mac/field.rs"]
mod field;
#[cfg_attr(windows, path = "windows/layout.rs")]
#[cfg_attr(target_os = "macos", path = "mac/layout.rs")]
mod layout;
mod typed;

fn main() {
    app::main();
}
