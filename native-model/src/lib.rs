//! UI-independent archive and local file navigation.
//!
//! Build and re-sort snapshots on a background executor. Cloning a browser
//! shares its listing, projections and selection until the next mutation.
//! Window owners must discard late work after changing the tab or request.

pub use qzip_core::engine::file_workspace::LocalEntry;
pub use qzip_core::engine::Entry;

mod archive;
mod columns;
mod history;
mod index;
mod listing;
mod local;
mod local_tree;
mod selection;
mod sorting;

pub use archive::{ArchiveMembers, Browser, SelectionImpact, TreeRow};
pub use columns::{columns, display_time, display_timestamp_millis, Column, ColumnSpec};
pub use index::Summary;
pub use listing::{shared_compression, CheckRange, Row, Scope};
pub use local::{LocalArrival, LocalBrowser, LocalDestination};
pub use selection::Move;
pub mod workspace;
