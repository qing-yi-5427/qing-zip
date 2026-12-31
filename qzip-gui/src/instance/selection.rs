//! Resolve each argument independently. An incomplete compression selection
//! must never enter the queue of ready-to-use groups.
use super::{canonical_compression_path, canonical_spelling, StartupMode};
use std::{collections::HashSet, path::Path, sync::Mutex};

/// A draft is never an instruction to compress. Display reason and require a
/// fresh decision before showing the remaining inputs in the create dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialCompression {
    pub inputs: Vec<String>,
    pub reason: String,
}

const EXAMPLES: usize = 3;
const REQUESTS: usize = 4;
const SHORT_NAME: usize = 48;

#[derive(Default)]
pub(super) struct Problems {
    count: usize,
    details: Vec<String>,
}

impl Problems {
    pub fn push(&mut self, n: usize, arg: &str, reason: &str) {
        self.count += 1;
        if self.details.len() >= EXAMPLES {
            return;
        }
        // Do not reflect URLs, switches, control characters or whole paths
        // into the alert. A number disambiguates repeated file names.
        let mut name = if arg.starts_with('-') || arg.contains("://") {
            String::new()
        } else {
            arg.rsplit(['\\','/']).next().unwrap_or_default()
                .chars().filter(|ch| !ch.is_control()
                    && !matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                .take(SHORT_NAME + 1).collect::<String>()
        };
        if name.chars().count() > SHORT_NAME {
            name.pop();
            name.push('…');
        }
        let mut text = format!("第 {n} 项");
        if !name.is_empty() {
            text.push_str(&format!("「{name}」"));
        }
        self.details.push(format!("{text}    {reason}"));
    }

    pub fn message(self, mode: StartupMode) -> Option<String> {
        if self.count == 0 {
            return None;
        }
        let verb = match mode {
            StartupMode::Open => "打开",
            StartupMode::CompressFolders | StartupMode::CompressFiles => "添加压缩来源",
            StartupMode::SmartExtract => "智能解压",
            StartupMode::ExtractHere => "解压到当前目录",
            StartupMode::QuickExtract | StartupMode::QuickExtractKeep => "一键解压",
            StartupMode::LimitNotice => unreachable!(),
        };
        let mut summary = format!(
            "{verb}时有 {} 项无法使用。\n{}",
            self.count,
            self.details.join("\n")
        );
        if self.count > EXAMPLES {
            summary.push_str(&format!("\n另有 {} 项未列出。", self.count - EXAMPLES));
        }
        Some(summary)
    }
}

#[derive(Default)]
struct Alerts {
    messages: Vec<String>,
    omitted: usize,
}
static ALERTS: Mutex<Alerts> = Mutex::new(Alerts {
    messages: Vec::new(),
    omitted: 0,
});

/// Bounds retained text independently of how quickly Explorer sends launches.
pub(super) fn alert(message: impl Into<String>) {
    let mut alerts = ALERTS.lock().unwrap_or_else(|e| e.into_inner());
    if alerts.messages.len() < REQUESTS {
        alerts.messages.push(message.into());
    } else {
        alerts.omitted = alerts.omitted.saturating_add(1);
    }
}

pub fn take_pending_launch_issues() -> Option<String> {
    let mut alerts = std::mem::take(&mut *ALERTS.lock().unwrap_or_else(|e| e.into_inner()));
    if alerts.messages.is_empty() {
        return None;
    }
    if alerts.omitted != 0 {
        alerts.messages.push(format!(
            "另有 {} 次请求未能完整处理。请核对来源后重试。",
            alerts.omitted
        ));
    }
    Some(alerts.messages.join("\n\n"))
}

pub(super) fn device_or_url(arg: &str) -> bool {
    arg.contains("://") || matches!(arg.as_bytes(),
        [b'\\' | b'/', b'\\' | b'/', b'.' | b'?', b'\\' | b'/', ..])
}

pub(super) fn ordinary_path(arg: &str, cwd: &Path) -> Result<std::path::PathBuf, String> {
    if arg.is_empty()
        || arg.contains('"')
        || arg.chars().any(char::is_control)
        || arg.starts_with('-')
    {
        return Err("参数为空、文件名无效或选项不受支持。".into());
    }
    if device_or_url(arg) {
        return Err("请使用普通文件路径。".into());
    }
    let path = cwd.join(arg);
    if !path.is_absolute() {
        return Err("找不到来源目录，请使用完整路径。".into());
    }
    Ok(path)
}

fn resolve(arg: &str, cwd: &Path, mode: StartupMode) -> Result<String, String> {
    let path = ordinary_path(arg, cwd)?;
    if mode == StartupMode::CompressFiles {
        return canonical_compression_path(&path);
    }
    let folders = mode == StartupMode::CompressFolders;
    if folders && path.file_name().is_none() {
        return Err("请选择普通文件夹。".into());
    }
    canonical_spelling(&path, folders)
}

pub(super) fn collect(args: &[String], cwd: &Path, mode: StartupMode) -> (Vec<String>, Problems) {
    let mut accepted = Vec::new();
    let mut issues = Problems::default();
    let mut seen = HashSet::new();
    for (i, arg) in args.iter().enumerate() {
        match resolve(arg, cwd, mode) {
            Ok(path) => {
                if seen.insert(path.clone()) {
                    accepted.push(path);
                }
            }
            Err(reason) => issues.push(i + 1, arg, &reason),
        }
    }
    (accepted, issues)
}
