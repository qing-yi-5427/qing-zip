#![windows_subsystem = "windows"]

mod app;
mod launch_time;

use std::{cell::Cell, path::Path, process::ExitCode, rc::Rc};

use gpui::{App, Application};
use qing_desktop::instance;
use qing_zip::{
    preferences::{disposable_profile, isolated},
    ui::Assets,
};

fn main() -> ExitCode {
    qing_desktop::associations::register_icon_hashes(include!(concat!(
        env!("OUT_DIR"),
        "/icon-digests.rs"
    )));
    if isolated() {
        launch_time::begin();
        // Private UI runs do not accept installer or registration verbs.
        if std::env::args_os().skip(1).any(|s| {
            let s = s.to_string_lossy();
            s.starts_with("--")
                && !matches!(
                    s.as_ref(),
                    "--compress-folder"
                        | "--compress-files"
                        | "--smart-extract"
                        | "--extract-here"
                        | "--quick-extract"
                        | "--quick-extract-keep"
                        | "--selection-limit"
                )
        }) {
            return ExitCode::FAILURE;
        }
        // Capture only diagnostics for the disposable process. Never write a
        // crash report or archive arguments into an installed user's profile.
        std::panic::set_hook(Box::new(|info| {
            let location = info.location().map(|l| l.to_string()).unwrap_or_default();
            let message = info.payload_as_str().unwrap_or("native application panic");
            let _ = std::fs::write(
                std::env::temp_dir().join("qing-native-panic.txt"),
                format!(
                    "{location}\n{message}\n{}",
                    std::backtrace::Backtrace::force_capture()
                ),
            );
        }));
    } else if let Some(result) = qing_desktop::early_action() {
        return if result.is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let shell = instance::shell_mode();
    let (tx, rx) = async_channel::bounded(1);
    // If the profile cannot be identified, retain the standalone compact
    // window's settings review. Never fall back once a handoff has started.
    let shared_keep = shell
        && instance::shared_keep_mode()
        && can_share_profile(
            std::env::var_os("LOCALAPPDATA").as_deref().map(Path::new),
            isolated(),
        );
    let (primary, initial) = if shell && !shared_keep {
        (None, None)
    } else {
        match instance::claim_or_forward(move || {
            let _ = tx.try_send(());
        }) {
            Ok(Some((owner, initial))) => (Some(owner), Some(initial)),
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                report(&e);
                return ExitCode::FAILURE;
            }
        }
    };
    let deliveries = primary.as_ref().map(instance::Primary::deliveries);
    launch_time::mark("instance_ready");
    let app::startup::Startup {
        profile,
        admission,
        ready,
    } = app::startup::begin(shell, initial);
    launch_time::mark("startup_dispatched");
    let status = Rc::new(Cell::new(ExitCode::FAILURE));
    let opened = Rc::clone(&status);
    let app = Application::new();
    launch_time::mark("gpui_platform");
    app.with_assets(Assets).run(move |cx: &mut App| {
        launch_time::mark("gpui_run");
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let settings = match profile.join() {
            Ok(p) => p,
            Err(_) => {
                drop(admission);
                report("无法读取本机设置。");
                cx.quit();
                return;
            }
        };
        launch_time::mark("settings_joined");
        if let Err(error) = app::open(cx, settings, shell, admission, ready, rx, deliveries) {
            report(&format!("无法创建窗口。{error}"));
            cx.quit();
        } else {
            opened.set(ExitCode::SUCCESS);
        }
    });
    launch_time::finish();
    status.get()
}

fn can_share_profile(local: Option<&Path>, isolated: bool) -> bool {
    local.is_some_and(|root| root.is_absolute() && (!isolated || disposable_profile(root)))
}

#[test]
fn compact_handoff_requires_an_identifiable_profile() {
    assert!(!can_share_profile(None, false));
    assert!(!can_share_profile(Some(Path::new("relative")), false));
    let fixture = tempfile::tempdir().unwrap();
    let local = fixture.path().join("local");
    assert!(!can_share_profile(Some(&local), true));
    assert!(can_share_profile(Some(&local), false));
}

fn report(s: &str) {
    if isolated() {
        let _ = std::fs::write(std::env::temp_dir().join("qing-native-error.txt"), s);
    } else {
        rfd::MessageDialog::new()
            .set_title("qing-zip")
            .set_description(s)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
