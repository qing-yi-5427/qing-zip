#[cfg(not(feature = "shared-app"))]
fn main() -> std::process::ExitCode {
    qzip_core::cli::run_cli().into()
}

#[cfg(feature = "shared-app")]
mod launcher;

#[cfg(feature = "shared-app")]
fn main() -> std::process::ExitCode {
    launcher::launch(false)
}
