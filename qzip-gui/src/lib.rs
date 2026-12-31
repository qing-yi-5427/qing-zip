//! Native Windows shell, archive services and task ownership for qing-zip.
//! Call blocking services on a worker. See ../MIGRATION.md for the contract.

mod app;
mod dialogs;
pub use app::*;
pub use dialogs::*;

pub mod appearance;
pub mod associations;
pub mod batch_resume;
pub mod deep_extract;
pub mod desktop;
pub mod drag;
pub mod edit_copies;
pub mod editor_process;
pub mod home_intake;
pub mod instance;
pub mod jobs;
pub mod nested;
pub mod password_book;
pub mod preview;
mod shell_compress;
pub mod startup_listing;
pub mod updates;
pub mod verification;
