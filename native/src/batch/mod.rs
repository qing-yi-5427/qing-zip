//! Batch admission, review, durable continuation and per-archive outcomes.
//! Disk/codec work runs off the UI thread. No callback needs a window handle.
mod deep;
pub mod holds;
pub mod limits;
mod plan;
mod recovery;
mod report;
mod run;
#[cfg(test)]
mod tests;
pub mod window;

pub use deep::{DeepAction, DeepAttempt, DeepMember, DeepOptions, DeepReceipt};
pub use plan::{Conflict, Plan, Reviewed, common_folder, projected_destination};
pub use qing_desktop::batch_resume::{Overwrite as Policy, Status};
pub use recovery::{Recovery, backup_damaged, load};
pub use report::{DeepPause, Entry, Report, Summary};
pub use run::{Control, Event, cancel_active};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Test,
    Extract,
    Smart,
    Deep,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Test => "检查完整性",
            Self::Extract => "批量解压",
            Self::Smart => "智能解压",
            Self::Deep => "深度解压",
        }
    }
}

impl Entry {
    pub fn label(&self) -> &'static str {
        match self.status {
            Status::Complete if self.skipped > 0 && self.written == Some(0) => "整包跳过",
            Status::Complete if self.skipped > 0 => "部分跳过",
            Status::Complete => "已完成",
            Status::Partial if self.deep.is_some() => "待处理",
            Status::Partial => "部分完成",
            Status::Failed if self.awaiting_review => "待确认",
            Status::Failed => "失败",
            Status::Cancelled => "已取消",
            Status::Interrupted => "曾中断",
            Status::Pending => "未开始",
        }
    }
}
