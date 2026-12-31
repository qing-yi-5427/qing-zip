//! The workspace owns general settings. Explorer windows publish only named
//! preset edits, submitted compression timestamps and confirmed removals.
//! Synchronize on a stable sidecar since persisting the JSON replaces its inode.
use super::*;
use std::{
    fs::OpenOptions,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

mod merge;
use merge::Recent;

type Times = BTreeMap<String, Value>;

#[derive(Clone)]
pub struct SharedSettings {
    path: PathBuf,
    initial: Arc<Preferences>,
    // This is monotonic across workspace and tool-window handles. Once we
    // have observed a native profile, a missing file is not a fresh start.
    seen: Arc<AtomicBool>,
    source: SettingsSource,
}

pub enum ProfileEdit {
    Set {
        expected: Option<Preset>,
        next: Preset,
    },
    Remove(Preset),
}

pub struct ProfileUpdate {
    pub profiles: Vec<Preset>,
    pub applied: bool,
}

impl SharedSettings {
    fn existing(&self) -> anyhow::Result<Option<Snapshot>> {
        let current = Snapshot::load(&self.path).map_err(read_error)?;
        if current.is_some() {
            self.seen.store(true, Ordering::Release);
        }
        Ok(current)
    }

    fn current(&self) -> anyhow::Result<Snapshot> {
        let mut snapshot = match self.existing()? {
            Some(snapshot) => snapshot,
            None if self.seen.load(Ordering::Acquire) => {
                anyhow::bail!("设置文件已移走。为避免恢复旧内容，请重新打开应用。")
            }
            None => {
                // An older application can change its history or settings after
                // startup. Rebase the first native write on a fresh copy, never
                // on our stale UI. Once native settings exist they always win.
                let SettingsSource::Legacy { root, present } = &self.source else {
                    return Ok(Snapshot::fresh((*self.initial).clone()));
                };
                let latest = legacy::import(root).map_err(read_error)?;
                anyhow::ensure!(
                    !*present || latest.is_some(),
                    "旧配置已移走。为避免恢复旧内容，请核对后重新打开应用。"
                );
                Snapshot::fresh(latest.unwrap_or_default())
            }
        };
        snapshot.value.normalize();
        Ok(snapshot)
    }

    fn save(&self, snapshot: Snapshot) -> anyhow::Result<()> {
        snapshot.save(&self.path)?;
        self.seen.store(true, Ordering::Release);
        Ok(())
    }

    pub fn compression(&self) -> Result<(Vec<Preset>, Times), String> {
        self.current()
            .map(|s| (s.value.profiles, s.value.compression_times))
            .map_err(|e| format!("无法读取压缩设置。{e}"))
    }

    // Background workers only. Drop the file on every return to release the
    // Windows lock, including failures in parsing, serialization or persist().
    fn lock(&self) -> anyhow::Result<fs::File> {
        fs::create_dir_all(
            self.path
                .parent()
                .ok_or_else(|| anyhow::anyhow!("没有上级目录"))?,
        )?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(2) => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(fs::TryLockError::WouldBlock) => {
                    anyhow::bail!("其他窗口仍在保存设置，请稍后重试。")
                }
                Err(fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    pub fn edit(&self, edit: ProfileEdit) -> Result<ProfileUpdate, String> {
        self.commit(edit).map_err(|e| format!("未能更改预设。{e}"))
    }

    /// Return the actual editor under the settings lock. A concurrent change
    /// is reported to the editor window without replacing the newer value.
    pub(crate) fn save_editor(&self, expected: &str, next: &str) -> Result<String, String> {
        self.commit_editor(expected, next, |_, disk| self.save(disk))
            .map_err(|e| format!("未能保存外部编辑器。{e}"))
    }

    fn commit_editor(
        &self,
        expected: &str,
        next: &str,
        persist: impl FnOnce(&Path, Snapshot) -> anyhow::Result<()>,
    ) -> anyhow::Result<String> {
        let _lock = self.lock()?;
        let mut snapshot = self.current()?;
        let current = &mut snapshot.value;
        if current.editor != expected || current.editor == next {
            return Ok(snapshot.value.editor);
        }
        current.editor = next.to_owned();
        persist(&self.path, snapshot)?;
        Ok(next.to_owned())
    }

    fn commit(&self, edit: ProfileEdit) -> anyhow::Result<ProfileUpdate> {
        let _lock = self.lock()?;
        let mut snapshot = self.current()?;
        let p = &mut snapshot.value;
        let (expected, next) = match edit {
            ProfileEdit::Set { expected, next } => (expected, Some(next)),
            ProfileEdit::Remove(old) => (Some(old), None),
        };
        let name = &next
            .as_ref()
            .or(expected.as_ref())
            .expect("profile edit")
            .name;
        let mut same = p
            .profiles
            .iter()
            .enumerate()
            .filter(|(_, v)| &v.name == name);
        let found = same.next();
        // A stale confirmation may never overwrite a newer edit or delete an
        // unrelated item at the same array position.
        if found.map(|(_, v)| v) != expected.as_ref() || same.next().is_some() {
            return Ok(ProfileUpdate {
                profiles: snapshot.value.profiles,
                applied: false,
            });
        }
        match (found.map(|(i, _)| i), next) {
            (Some(i), Some(next)) => p.profiles[i] = next,
            (None, Some(next)) => p.profiles.push(next),
            (Some(i), None) => {
                p.profiles.remove(i);
            }
            _ => anyhow::bail!("未选择预设。"),
        }
        let profiles = p.profiles.clone();
        p.normalize();
        anyhow::ensure!(p.profiles == profiles, "预设名称或参数无效。");
        self.save(snapshot)?;
        Ok(ProfileUpdate {
            profiles,
            applied: true,
        })
    }

    fn publish(&self, previous: &Preferences, update: &Update) -> anyhow::Result<()> {
        let retirement = update.workspace.is_none()
            && update.times.is_empty()
            && update.time_defaults.is_empty()
            && !update.recent.is_empty()
            && update
                .recent
                .iter()
                .all(|a| matches!(a, Recent::Recycled(_)));
        // Avoid creating even a lock directory on a fresh quick extraction.
        let native_only = retirement
            && (self.seen.load(Ordering::Acquire)
                || !matches!(self.source, SettingsSource::Legacy { present: true, .. })
                || !self.affects_import(&update.recent));
        if native_only && !self.path.try_exists()? {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut snapshot = if native_only {
            let Some(snapshot) = self.existing()? else {
                return Ok(());
            };
            snapshot
        } else {
            self.current()?
        };
        let disk = &mut snapshot.value;
        let before = disk.recent.len();
        if let Some(p) = &update.workspace {
            merge::workspace(previous, p, disk)?;
        }
        // A second window can submit a draft opened before our last
        // change. Seed missing controls without restoring stale settings.
        for (key, value) in &update.time_defaults {
            disk.compression_times
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
        disk.compression_times.extend(update.times.clone());
        for action in &update.recent {
            action.apply(disk);
        }
        if retirement && before == disk.recent.len() {
            return Ok(());
        }
        self.save(snapshot)
    }

    fn affects_import(&self, actions: &[Recent]) -> bool {
        actions.iter().any(|action| {
            matches!(action, Recent::Recycled(path) if self.initial.recent.iter()
                .any(|p| qing_desktop::instance::same_resolved_path(p, path)))
        })
    }
}

#[derive(Default)]
struct Update {
    workspace: Option<Box<Preferences>>,
    time_defaults: Times,
    times: Times,
    recent: Vec<Recent>,
}
impl Update {
    fn merge(&mut self, newer: Self) {
        self.workspace = newer.workspace.or_else(|| self.workspace.take());
        // Match serial publication. Keep the earliest initial value for
        // each key, then apply all explicit edits in submission order.
        for (key, value) in newer.time_defaults {
            self.time_defaults.entry(key).or_insert(value);
        }
        self.times.extend(newer.times);
        self.recent.extend(newer.recent);
    }
}
struct Writer {
    tx: mpsc::Sender<Update>,
    thread: thread::JoinHandle<()>,
}
impl Writer {
    fn start(file: SharedSettings, errors: async_channel::Sender<String>) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<Update>();
        let thread = thread::Builder::new()
            .name("preferences".into())
            .spawn(move || {
                let mut saved: Option<Box<Preferences>> = None;
                while let Ok(mut pending) = rx.recv() {
                    for newer in rx.try_iter() {
                        pending.merge(newer);
                    }
                    let previous = saved.as_deref().unwrap_or(&file.initial);
                    match file.publish(previous, &pending) {
                        Ok(()) => saved = pending.workspace.or(saved),
                        Err(e) => {
                            let _ = errors.try_send(format!("无法保存设置。{e}"));
                        }
                    }
                }
            })
            .map_err(|e| format!("无法启动设置保存任务。{e}"))?;
        Ok(Self { tx, thread })
    }
}

// A settings file can also become unreadable after startup. Sanitize at
// the read boundary, before the writer or any tool formats the error.
fn read_error(error: anyhow::Error) -> anyhow::Error {
    anyhow::Error::msg(load_problem(&error))
}

/// The parser may quote values from a private document. Keep useful
/// locations without copying those values into notices or UI Automation.
fn load_problem(error: &anyhow::Error) -> String {
    if let Some(version) = error.downcast_ref::<document::UnsupportedSchema>() {
        return version.to_string();
    }
    if let Some(json) = error.downcast_ref::<serde_json::Error>() {
        let fault = if json.is_eof() {
            "配置内容不完整"
        } else {
            "配置格式有误"
        };
        return format!(
            "{fault}（第 {} 行，第 {} 列）。原文件已保留。",
            json.line(),
            json.column()
        );
    }
    if let Some(io) = error.downcast_ref::<std::io::Error>() {
        return match io.kind() {
            std::io::ErrorKind::PermissionDenied => {
                "没有读取配置的权限。请检查配置目录的访问权限。".into()
            }
            _ => "无法读取配置文件。请检查文件是否被占用，关闭后重试。".into(),
        };
    }
    "无法载入设置。原配置已保留，请关闭旧版并检查配置后重试。".into()
}

pub struct Store {
    writer: OnceLock<Result<Writer, String>>,
    shared: Option<SharedSettings>,
    shell: bool,
    history_version: std::sync::atomic::AtomicU64,
    error_tx: async_channel::Sender<String>,
    pub errors: async_channel::Receiver<String>,
    pub loaded: bool,
}

impl Store {
    /// Launching a quick extraction starts neither a writer nor a settings
    /// directory. A confirmed removal can subsequently retire a stale record.
    pub fn open(shell: bool) -> (Self, Preferences, Option<String>) {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && (!isolated() || disposable_profile(p)));
        Self::open_at(local, shell, true)
    }
    pub(super) fn open_at(
        local: Option<PathBuf>,
        shell: bool,
        migrate: bool,
    ) -> (Self, Preferences, Option<String>) {
        let (error_tx, errors) = async_channel::bounded(1);
        let mut store = Self {
            writer: OnceLock::new(),
            shared: None,
            shell,
            history_version: 0.into(),
            error_tx,
            loaded: false,
            errors,
        };
        let Some(root) = local else {
            return (
                store,
                Preferences::default(),
                Some("找不到配置目录，本次更改不会保存。".into()),
            );
        };
        let path = root
            .join("qing-zip")
            .join("native")
            .join("settings-v1.json");
        let (mut p, source) = match read(&path, migrate.then_some(&root)) {
            Ok(p) => p,
            Err(e) => {
                return (store, Preferences::default(), Some(load_problem(&e)));
            }
        };
        p.normalize();
        store.loaded = true;
        store.shared = Some(SharedSettings {
            path,
            initial: Arc::new(p.clone()),
            seen: Arc::new(AtomicBool::new(matches!(&source, SettingsSource::Native))),
            source,
        });
        (store, p, None)
    }
    pub fn shared(&self) -> Result<SharedSettings, String> {
        self.shared
            .clone()
            .ok_or_else(|| "当前配置只读，无法更改预设。".into())
    }
    fn queue(&self, update: Update) {
        let Some(shared) = &self.shared else { return };
        let writer = self
            .writer
            .get_or_init(|| Writer::start(shared.clone(), self.error_tx.clone()));
        let result = match writer {
            Ok(writer) => writer
                .tx
                .send(update)
                .map_err(|_| "无法保存设置，后台任务已退出。".to_owned()),
            Err(e) => Err(e.clone()),
        };
        if let Err(e) = result {
            let _ = self.error_tx.try_send(e);
        }
    }
    pub fn history_version(&self) -> u64 {
        self.history_version
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    fn recent(&self, prefs: &mut Preferences, action: Recent) {
        // Even reopening the first row invalidates commands from the old list.
        self.history_version
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        action.apply(prefs);
        if !self.shell || matches!(action, Recent::Recycled(_)) {
            self.queue(Update {
                recent: vec![action],
                ..Default::default()
            });
        }
    }
    pub fn remember(&self, prefs: &mut Preferences, path: &str) {
        self.recent(prefs, Recent::Open(path.to_owned()));
    }
    pub fn forget(&self, prefs: &mut Preferences, path: &str) {
        let request = Recent::forget_visible(&prefs.recent, path);
        self.recent(prefs, request);
    }
    pub fn forget_resolved(&self, prefs: &mut Preferences, path: &str) {
        self.recent(prefs, Recent::Recycled(path.to_owned()));
    }
    pub fn clear_history(&self, prefs: &mut Preferences) {
        self.recent(prefs, Recent::Clear);
    }
    /// Save changed workspace fields only. Editor, history, presets and
    /// compression timestamps have their own update paths.
    pub fn save(&self, p: &Preferences) {
        if !self.shell {
            self.queue(Update {
                workspace: Some(Box::new(p.clone())),
                ..Default::default()
            });
        }
    }
    pub fn save_times(&self, values: &Times, chosen: impl Fn(&str) -> bool) {
        let (times, time_defaults) = values.clone().into_iter().partition(|(key, _)| chosen(key));
        self.queue(Update {
            times,
            time_defaults,
            ..Default::default()
        });
    }
}
impl Drop for Store {
    fn drop(&mut self) {
        if let Some(Ok(writer)) = self.writer.take() {
            drop(writer.tx);
            let _ = writer.thread.join();
        }
    }
}

#[cfg(test)]
mod tests;
