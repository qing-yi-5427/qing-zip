// One application image for the x64 distribution. Both launchers keep their
// own subsystem, argv, inherited handles and lifetime, including CLI workers.
#![cfg(feature = "shared-app")]

include!("app.rs");

#[export_name = concat!("qing_zip_dispatch_v1_", env!("CARGO_PKG_VERSION"))]
pub extern "system" fn qing_zip_dispatch_v1(mode: u32) -> u32 {
    use std::io::Write;
    let code = std::panic::catch_unwind(|| match mode {
        0 => obz_core::cli::run_cli(),
        1 => { main(); 0 }
        _ => 1,
    }).unwrap_or(101);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    code.into()
}
