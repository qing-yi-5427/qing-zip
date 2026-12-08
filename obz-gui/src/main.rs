//! qing-zip desktop app (Tauri v2): archive browser + extract/create.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(feature = "shared-app"))]
include!("app.rs");

#[cfg(feature = "shared-app")]
#[path = "../../obz-rs/src/launcher.rs"]
mod launcher;

#[cfg(feature = "shared-app")]
fn main() -> std::process::ExitCode {
    launcher::launch(true)
}
