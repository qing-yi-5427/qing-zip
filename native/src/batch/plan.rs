use super::{Control, Entry, Mode, Policy, Report, Status};
use qzip_core::{engine::EngineOptions, operations::Request};
use std::{collections::HashMap, path::Path, sync::Arc};

/// Match the original Windows projection. Preserve case: separate source
/// folders can have names that differ only by case on a case-sensitive share.
pub fn common_folder(paths: &[String]) -> Option<String> {
    let mut folder = None;
    for raw in paths {
        let path = raw.replace('/', "\\");
        if !ordinary(&path)
            || path.ends_with('\\')
            || path.split('\\').any(|s| matches!(s, "." | ".."))
        {
            return None;
        }
        let end = path.rfind('\\')?;
        let parent = &path[..if end == 2 { 3 } else { end }];
        if !Path::new(parent).is_absolute()
            || Path::new(&path).file_name().is_none()
            || folder.as_deref().is_some_and(|prev| prev != parent)
        {
            return None;
        }
        folder.get_or_insert_with(|| parent.to_string());
    }
    folder
}

fn ordinary(path: &str) -> bool {
    !path.trim().is_empty()
        && !path.contains(['\0', '\n', '\r'])
        && !path.starts_with(r"\\?\")
        && !path.starts_with(r"\\.\")
}

fn absolute(raw: &str) -> Result<String, String> {
    let path = raw.replace('/', "\\");
    if !ordinary(&path) {
        return Err("请使用有效的 Windows 文件路径。".into());
    }
    std::path::absolute(path)
        .map_err(|e| e.to_string())?
        .into_os_string()
        .into_string()
        .map_err(|_| "路径包含无效的 Unicode 字符。".into())
}

/// A regular extraction reserves one numbered directory per input. Smart and
/// deep extraction choose their own final folder from the verified inventory.
pub fn projected_destination(base: &str, path: &str, index: usize, mode: Mode) -> String {
    match mode {
        Mode::Test => String::new(),
        Mode::Smart | Mode::Deep => base.into(),
        Mode::Extract => {
            let leaf = path.rsplit(['/', '\\']).next().unwrap_or(path);
            let stem = leaf
                .rsplit_once('.')
                .filter(|(_, ext)| !ext.is_empty())
                .map_or(leaf, |(s, _)| s);
            Path::new(base)
                .join(format!("{}-{stem}", index + 1))
                .to_string_lossy()
                .into_owned()
        }
    }
}

pub(super) enum DeepDraftIssue {
    RootCount(String),
    Recovery(String),
}

pub struct Plan {
    pub(super) report: Report,
    // Only entered or user-selected passwords, indexed by original row.
    // This map is never included in a report, log, event or saved plan.
    passwords: HashMap<usize, String>,
    pub(super) deep: super::DeepOptions,
    pub(super) deep_password: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub index: usize,
    pub source: Arc<str>,
    pub target: String,
    pub member: String,
    pub archive_size: Option<u64>,
    pub existing_size: Option<u64>,
}

pub struct Reviewed {
    pub(super) plan: Plan,
    conflicts: Vec<Conflict>,
    checks: HashMap<usize, Result<String, String>>,
    pub(super) sources: Option<qing_desktop::deep_extract::ReviewedSources>,
}

impl Plan {
    pub fn new(
        inputs: Vec<String>,
        destination: String,
        mode: Mode,
        policy: Policy,
    ) -> Result<Self, String> {
        if inputs.is_empty() {
            return Err("请先添加压缩包。".into());
        }
        let destination =
            if mode == Mode::Test || mode == Mode::Deep && destination.trim().is_empty() {
                String::new()
            } else if destination.trim().is_empty() {
                common_folder(&inputs).ok_or("请为这批压缩包选择保存位置。")?
            } else {
                absolute(destination.trim())?
            };
        let mut entries = Vec::with_capacity(inputs.len());
        for (index, path) in inputs.into_iter().enumerate() {
            if path.ends_with(['\\', '/']) || Path::new(&path).file_name().is_none() {
                return Err(format!("第 {} 项不是文件路径。", index + 1));
            }
            let path = absolute(&path)?;
            let dest = if mode == Mode::Deep && destination.is_empty() {
                Path::new(&path)
                    .parent()
                    .and_then(Path::to_str)
                    .ok_or("无法确定源文件夹。")?
                    .to_owned()
            } else {
                projected_destination(&destination, &path, index, mode)
            };
            entries.push(Entry::new(path, dest));
        }
        let mut plan = Self::from_report(Report::new(entries, destination, mode, policy));
        plan.set_policy(policy)?;
        Ok(plan)
    }

    pub(super) fn from_report(report: Report) -> Self {
        Self {
            report,
            passwords: HashMap::new(),
            deep: Default::default(),
            deep_password: None,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.report.entries
    }
    pub fn destination(&self) -> &str {
        &self.report.destination
    }
    pub fn mode(&self) -> Mode {
        self.report.mode
    }
    pub fn policy(&self) -> Policy {
        self.report.policy
    }
    pub fn set_policy(&mut self, value: Policy) -> Result<(), String> {
        if self.report.revision.is_some() && value != self.policy() {
            return Err("继续上次批次时须沿用原有同名文件策略。".into());
        }
        self.report.policy = if self.mode() == Mode::Test {
            Policy::Error
        } else {
            value
        };
        Ok(())
    }
    /// Use the user's current profile limits. The batch always publishes into
    /// a fresh dedicated directory, even if single-archive preferences differ.
    pub fn set_deep_limits(&mut self, mut limits: qzip_core::engine::deep_extract::Settings) {
        limits.dedicated_output = true;
        self.deep.limits = limits;
    }
    pub fn set_deep_options(&mut self, mut opts: super::DeepOptions) -> Result<(), String> {
        opts.check(self.policy())?;
        opts.limits.dedicated_output = true;
        self.deep = opts;
        Ok(())
    }
    /// Preserve the editable batch when an option cannot possibly work.
    /// This runs in review, before a journal or staging directory exists.
    /// The engine remains authoritative if files change meanwhile.
    pub(super) fn check_deep_draft(&self, ctl: &Control) -> Result<Option<DeepDraftIssue>, String> {
        use qzip_core::engine::deep_extract::{review_recovery_base, review_root_limit};
        let limits = &self.deep.limits;
        if self.report.summary.pending > limits.archives {
            let pending = self
                .entries()
                .iter()
                .filter(|e| e.status == Status::Pending)
                .map(|entry| entry.path.as_str());
            if let Some(message) =
                review_root_limit(pending, limits.archives, &ctl.review_control())?
            {
                return Ok(Some(DeepDraftIssue::RootCount(message)));
            }
        }
        if let Some(folder) = limits
            .recovery_directory
            .as_deref()
            .filter(|s| !s.is_empty())
            && let Err(message) = review_recovery_base(Path::new(folder))
        {
            return Ok(Some(DeepDraftIssue::Recovery(message)));
        }
        Ok(None)
    }

    /// Apply a single explicitly entered password to this selected group.
    pub fn set_deep_password(&mut self, password: String) -> Result<(), String> {
        if self.mode() != Mode::Deep {
            return Err("只有深度解压可使用整组密码。".into());
        }
        self.deep_password = (!password.is_empty()).then_some(password);
        Ok(())
    }
    pub fn set_password(&mut self, index: usize, password: String) -> Result<(), String> {
        if !self
            .entries()
            .get(index)
            .is_some_and(|e| e.status == Status::Pending)
        {
            return Err("请选择一个待处理的压缩包。".into());
        }
        if self.mode() == Mode::Deep {
            if self.report.summary.pending != 1 {
                return Err("请选择整组密码，或在节点暂停后单独输入。".into());
            }
            return self.set_deep_password(password);
        }
        if password.is_empty() {
            self.passwords.remove(&index);
        } else {
            self.passwords.insert(index, password);
        }
        Ok(())
    }

    pub fn review(self, control: &Control) -> Result<Reviewed, String> {
        self.review_with_progress(control, |_, _| {})
    }

    pub fn review_with_progress(
        self,
        control: &Control,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<Reviewed, String> {
        if self.report.summary.pending == 0 {
            return Err("没有未开始的项目。".into());
        }
        let mut checked = Reviewed {
            plan: self,
            conflicts: Vec::new(),
            checks: HashMap::new(),
            sources: None,
        };
        if checked.plan.mode() == Mode::Deep {
            checked.plan.deep.check(checked.plan.policy())?;
            if checked.plan.deep.recycle_after {
                let total = checked.plan.report.summary.pending;
                let paths = checked
                    .plan
                    .entries()
                    .iter()
                    .filter(|e| e.status == Status::Pending)
                    .enumerate()
                    .map(|(i, e)| {
                        progress(i + 1, total);
                        e.path.as_str()
                    });
                checked.sources = Some(qing_desktop::deep_extract::ReviewedSources::capture(
                    paths,
                    &control.review_control(),
                )?);
            }
            return Ok(checked);
        }
        if checked.plan.policy() == Policy::Overwrite {
            let total = checked.plan.report.summary.pending;
            for (index, entry) in checked.plan.entries().iter().enumerate() {
                if entry.status != Status::Pending {
                    continue;
                }
                if control.stopping() {
                    return Err("已取消核对同名文件。".into());
                }
                progress(checked.checks.len() + 1, total);
                let password = checked.plan.passwords.get(&index).cloned();
                let result = review_one(
                    entry,
                    index,
                    checked.plan.mode(),
                    password,
                    control,
                    &mut checked.conflicts,
                );
                checked.checks.insert(index, result);
            }
            if control.stopping() {
                return Err("已取消核对同名文件。".into());
            }
        }
        Ok(checked)
    }
}

fn review_one(
    entry: &Entry,
    index: usize,
    mode: Mode,
    password: Option<String>,
    control: &Control,
    conflicts: &mut Vec<Conflict>,
) -> Result<String, String> {
    let mut request = request(entry, mode, Policy::Overwrite, password)?;
    request.options.control = Some(control.review_control());
    let preview = qing_desktop::preview_extract_conflicts(
        request.path,
        request.dest,
        request.smart,
        request.options,
    )?;
    if preview.revision.is_empty() {
        return Err("无法核对输出目录，请重试。".into());
    }
    if preview.conflicts.iter().any(|item| item.kind != "file") {
        return Err("文件与文件夹同名，请选择其他输出目录。".into());
    }
    let source: Arc<str> = Arc::from(entry.path.as_str());
    for item in preview.conflicts {
        conflicts.push(Conflict {
            index,
            source: source.clone(),
            member: item.member,
            target: item.target.to_string_lossy().into_owned(),
            archive_size: item.archive_size,
            existing_size: item.existing_size,
        });
    }
    Ok(preview.revision)
}

fn request(
    entry: &Entry,
    mode: Mode,
    policy: Policy,
    password: Option<String>,
) -> Result<Request, String> {
    let overwrite = match policy {
        Policy::Error => "error",
        Policy::Rename => "rename",
        Policy::Skip => "skip",
        Policy::Overwrite => "overwrite",
    };
    let mut req = Request {
        operation: match mode {
            Mode::Test => "test",
            Mode::Deep => "deep-extract",
            _ => "extract",
        }
        .into(),
        path: entry.path.clone(),
        dest: entry.dest.clone(),
        smart: matches!(mode, Mode::Smart | Mode::Deep),
        capture_revision: policy == Policy::Skip,
        options: EngineOptions {
            overwrite: overwrite.into(),
            password,
            ..Default::default()
        },
        ..Default::default()
    };
    if mode == Mode::Deep {
        return Err("深度解压必须以整组会话派发。".into());
    }
    if let Some(selection) = &entry.selected {
        if selection.names.is_empty()
            || selection.revision.is_empty()
            || selection.destination.is_empty()
            || !matches!(mode, Mode::Extract | Mode::Smart)
        {
            return Err("选中项目或压缩包版本已失效。".into());
        }
        // Smart layout depends on the *whole* original selection. Reusing
        // its resolved destination prevents a retry from choosing a new root.
        req.smart = false;
        req.dest.clone_from(&selection.destination);
        req.require_selection = true;
        req.options.selected = selection.names.to_vec();
        req.options.reviewed_archive = Some(selection.revision.clone());
    }
    Ok(req)
}

impl Reviewed {
    pub(super) fn release_review(&mut self) {
        self.conflicts = Vec::new();
    }
    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }
    pub fn entries(&self) -> &[Entry] {
        self.plan.entries()
    }
    pub(super) fn take_request(&mut self, index: usize) -> Result<Request, String> {
        let password = self.plan.passwords.remove(&index);
        let mut req = request(
            &self.plan.entries()[index],
            self.plan.mode(),
            self.plan.policy(),
            password,
        )?;
        if self.plan.policy() == Policy::Overwrite {
            // Empty initial conflict sets also require a revision. A file
            // arriving after the review must never gain implicit approval.
            req.options.reviewed_conflicts =
                Some(self.checks.remove(&index).ok_or("请重新确认同名文件。")??);
        }
        Ok(req)
    }
}
