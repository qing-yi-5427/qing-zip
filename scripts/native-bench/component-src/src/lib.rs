//! A single in-process CLI invocation. The caller owns no DLL allocations.
use std::io::{self, Write};

#[unsafe(export_name = concat!("qing_zip_cli_v1_", env!("CARGO_PKG_VERSION")))]
pub extern "system" fn run() -> u32 {
    std::panic::catch_unwind(|| {
        let status = qzip_core::cli::run_cli();
        // The DLL and the launcher have distinct Rust standard I/O buffers.
        let stdout = io::stdout().flush();
        let stderr = io::stderr().flush();
        if status == 0 && (stdout.is_err() || stderr.is_err()) {
            return 1;
        }
        u32::from(status)
    })
    .unwrap_or(1)
}
