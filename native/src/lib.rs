//! Native desktop presentation and operation policy. Engine requests are
//! always built from the tab or dialog that the user actually reviewed.

pub const PRODUCT: &str = "qing-zip";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub mod batch;
pub mod compression;
pub mod dispatch;
pub mod files;
pub mod integration;
pub mod preferences;
pub mod ui;
