use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
};

pub const STALE_SYNC: &str = "来源或压缩包已变化，请刷新同步预览并重新确认。";
pub const STALE_CONFLICTS: &str = "同名文件清单已变化，请重新查看并确认解压。";
#[cfg(test)]
thread_local! { pub(super) static BEFORE_REVIEWED_PUBLICATION: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) }; }

#[derive(Serialize)]
pub struct SyncPreview {
    pub removed: Vec<String>,
    pub revision: String,
}

#[derive(Serialize)]
pub struct Conflict {
    pub member: String,
    pub target: PathBuf,
    pub archive_size: Option<u64>,
    pub archive_modified: String,
    pub existing_size: Option<u64>,
    pub existing_modified_ms: Option<i64>,
    pub kind: &'static str,
}

#[derive(Serialize)]
pub struct ConflictPreview {
    pub conflicts: Vec<Conflict>,
    pub revision: String,
    #[serde(skip)]
    pub(crate) destination_revision: String,
    #[serde(skip)]
    pub(crate) replacements: HashMap<String, [u8; 32]>,
}

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

// Read attributes through one handle. ChangeTime detects edits even when a
// program restores the original modification time; access time is irrelevant.
pub(super) fn stamp(path: &Path, hash: &mut Sha256) -> Result<fs::Metadata, String> {
    let file = File::options()
        .access_mode(0x80)
        .share_mode(7)
        .custom_flags(0x02200000)
        .open(path)
        .map_err(|e| format!("{}：{e}", path.display()))?;
    stamp_open(path, &file, hash)
}

pub(super) fn stamp_open(path: &Path, file: &File, hash: &mut Sha256) -> Result<fs::Metadata, String> {
    #[repr(C)]
    #[derive(Default)]
    struct BasicInfo {
        created: i64,
        accessed: i64,
        written: i64,
        changed: i64,
        attributes: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: *mut std::ffi::c_void,
            class: i32,
            info: *mut u32,
            size: u32,
        ) -> i32;
    }
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if meta.file_attributes() & 0x400 != 0 {
        return Err(format!("不能检查链接：{}", path.display()));
    }
    let (volume, index) = directory_identity(file)?;
    let mut basic = BasicInfo::default();
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            0,
            (&mut basic as *mut BasicInfo).cast(),
            std::mem::size_of::<BasicInfo>() as u32,
        )
    } == 0
    {
        return Err(format!(
            "{}：{}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    hash.update(volume.to_le_bytes());
    hash.update(index.to_le_bytes());
    hash.update(meta.len().to_le_bytes());
    hash.update(basic.written.to_le_bytes());
    hash.update(basic.changed.to_le_bytes());
    hash.update(basic.attributes.to_le_bytes());
    Ok(meta)
}

// An empty approval never grants a blanket replace. Late arrivals are
// published with no-clobber semantics, including in format-specific adapters.
pub(super) fn reviewed_replace(
    target: &Path,
    approved: &HashMap<String, [u8; 32]>,
) -> Result<bool, String> {
    if approved.is_empty() {
        return Ok(false);
    }
    let path = std::path::absolute(target).map_err(|e| e.to_string())?;
    let key = path_key(&path);
    let Some(fingerprint) = approved.get(&key) else {
        return Ok(false);
    };
    let mut hash = Sha256::new();
    field(&mut hash, key.as_bytes());
    field(&mut hash, b"file");
    stamp(&path, &mut hash).map_err(|_| STALE_CONFLICTS.to_owned())?;
    if <[u8; 32]>::from(hash.finalize()) != *fingerprint {
        return Err(STALE_CONFLICTS.into());
    }
    Ok(true)
}

fn member_key(name: &str) -> String {
    validate_name(name)
        .map(|member| path_key(&member))
        .unwrap_or_else(|_| name.replace('\\', "/").trim_end_matches('/').to_lowercase())
}

fn source_tree(
    path: &Path,
    name: String,
    members: &mut HashMap<String, bool>,
    hash: &mut Sha256,
    ctl: &JobControl,
) -> Result<(), String> {
    ctl.check()?;
    validate_new_member_name(&name)?;
    field(hash, name.as_bytes());
    let is_dir = stamp(path, hash)?.is_dir();
    if members.insert(member_key(&name), is_dir).is_some() {
        return Err(format!("来源中有重名项目：{name}"));
    }
    if is_dir {
        let mut children = fs::read_dir(path)
            .map_err(|e| e.to_string())?
            .map(|entry| entry.map(|item| item.file_name()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        children.sort();
        for child in children {
            let leaf = child.to_str().ok_or("来源文件名无法显示")?;
            source_tree(
                &path.join(leaf),
                format!("{name}/{leaf}"),
                members,
                hash,
                ctl,
            )?;
        }
    }
    Ok(())
}

pub fn sync(
    path: &str,
    folder: &str,
    inputs: &[String],
    opts: &EngineOptions,
) -> Result<SyncPreview, String> {
    let path = absolute(path)?;
    no_links(&path)?;
    let sources = SyncSources::read(folder, inputs, opts)?;
    // The deletion list is a review of the tab the user opened. A replacement
    // must not contribute names or encoding hints to that confirmation.
    // Keep the checked input alive through both listing and plan stamping.
    let reviewed = ReviewedInput::checked(&path, opts.reviewed_archive.as_deref(), &control(opts))?;
    let _pin = reviewed
        .is_none()
        .then(|| crate::engine_stream::pin(&path))
        .transpose()?;
    let options =
        crate::operations::with_name_codepage(path.to_str().ok_or("invalid archive path")?, opts);
    let options = options.as_ref().unwrap_or(opts);
    let entries = list(path.to_str().ok_or("invalid archive path")?, options)?;
    sync_inventory(&path, &sources, options, &entries)
}

pub(super) struct SyncSources {
    members: HashMap<String, bool>,
    roots: HashSet<String>,
    pub(super) revision: [u8; 32],
}

impl SyncSources {
    pub(super) fn read(
        folder: &str,
        inputs: &[String],
        opts: &EngineOptions,
    ) -> Result<Self, String> {
        if inputs.is_empty() {
            return Err("请选择同步来源。".into());
        }
        let folder = folder.replace('\\', "/");
        let folder = folder.trim_end_matches('/');
        if !folder.is_empty() {
            validate_new_member_name(folder)?;
        }
        let mut hash = Sha256::new();
        let mut members = HashMap::new();
        let mut roots = HashSet::new();
        let ctl = control(opts);
        for source in inputs {
            let path = absolute(source)?;
            no_links(&path)?;
            let leaf = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or("无效的来源文件名")?;
            let name = if folder.is_empty() {
                leaf.to_owned()
            } else {
                format!("{folder}/{leaf}")
            };
            roots.insert(member_key(&name));
            field(&mut hash, source.as_bytes());
            source_tree(&path, name, &mut members, &mut hash, &ctl)?;
        }
        Ok(Self {
            members,
            roots,
            revision: hash.finalize().into(),
        })
    }
}

pub(super) fn sync_inventory(
    path: &Path,
    sources: &SyncSources,
    opts: &EngineOptions,
    entries: &[Entry],
) -> Result<SyncPreview, String> {
    let mut hash = Sha256::new();
    field(
        &mut hash,
        path.to_str().ok_or("invalid archive path")?.as_bytes(),
    );
    stamp(path, &mut hash)?;
    hash.update(sources.revision);
    let ctl = control(opts);
    let mut removed = Vec::new();
    for entry in entries {
        ctl.check()?;
        let key = member_key(&entry.name);
        if let Some(is_dir) = sources.members.get(&key) {
            if *is_dir != entry.is_dir {
                return Err(format!("文件与文件夹同名，无法同步：{}", entry.name));
            }
            continue;
        }
        let mut in_scope = false;
        for ancestor in Path::new(&key).ancestors().skip(1) {
            let name = ancestor.to_str().unwrap_or("");
            if sources.members.get(name) == Some(&false) {
                return Err(format!("包内目录与来源文件同名，无法同步：{name}"));
            }
            in_scope |= sources.roots.contains(name);
        }
        if in_scope {
            removed.push(
                entry
                    .name
                    .replace('\\', "/")
                    .trim_end_matches('/')
                    .to_owned(),
            );
        }
    }
    removed.sort();
    for name in &removed {
        field(&mut hash, name.as_bytes());
    }
    Ok(SyncPreview {
        removed,
        revision: crate::checksum::hex(&hash.finalize()),
    })
}

pub(super) fn verify_candidate(
    before: &[Entry],
    staged: &Path,
    expected: &SyncPreview,
    opts: &EngineOptions,
) -> Result<(), String> {
    let after = list_as_named(staged.to_str().ok_or("invalid archive path")?, opts)?;
    let members: BTreeSet<_> = after
        .iter()
        .map(|entry| (member_key(&entry.name), entry.is_dir))
        .collect();
    let mut removed: Vec<_> = before
        .iter()
        .filter(|entry| !members.contains(&(member_key(&entry.name), entry.is_dir)))
        .map(|entry| {
            entry
                .name
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_owned()
        })
        .collect();
    removed.sort();
    if removed != expected.removed {
        return Err(STALE_SYNC.into());
    }
    Ok(())
}

pub fn conflicts(
    path: &str,
    dest: &str,
    smart: bool,
    opts: &EngineOptions,
) -> Result<ConflictPreview, String> {
    if dest.trim().is_empty() {
        return Err("请选择目标文件夹。".into());
    }
    // Keep the approved destination bound to the same projected names the user saw.
    let (entries, _) = super::browse::list(path, opts, false, false)?;
    let dest = if smart {
        crate::smart_extract::destination(path, dest, &entries, opts)?
    } else {
        dest.to_owned()
    };
    conflict_inventory(&absolute(&dest)?, &entries, opts)
}

pub(super) fn conflict_inventory(
    dest: &Path,
    entries: &[Entry],
    opts: &EngineOptions,
) -> Result<ConflictPreview, String> {
    #[derive(Clone)]
    enum Parent {
        Present,
        Missing,
        Blocked(PathBuf),
    }
    let mut hash = Sha256::new();
    field(&mut hash, path_key(dest).as_bytes());
    let mut conflicts = Vec::new();
    let mut targets = Vec::new();
    let mut replacements = HashMap::new();
    let mut parents = HashMap::<PathBuf, Parent>::new();
    let selection = Selection::new(&opts.selected);
    selection.ensure_complete(entries)?;
    let ctl = control(opts);
    for entry in entries
        .iter()
        .filter(|entry| selection.contains_entry(entry))
    {
        ctl.check()?;
        let relative = validate_name(&entry.name)?;
        let target = dest.join(relative);
        let parent = target.parent().ok_or("无效的输出路径")?;
        if !parents.contains_key(parent) {
            // Walk from the root to distinguish a blocked descendant from a
            // missing file. Never follow a reparse point for a preview.
            for part in parent.ancestors().collect::<Vec<_>>().into_iter().rev() {
                if parents.contains_key(part) {
                    continue;
                }
                let ancestor = part.parent().and_then(|p| parents.get(p));
                let state = match ancestor {
                    Some(Parent::Missing) => Parent::Missing,
                    Some(Parent::Blocked(path)) => Parent::Blocked(path.clone()),
                    _ => match fs::symlink_metadata(part) {
                        Ok(m) if m.file_attributes() & 0x400 != 0 => {
                            return Err(format!("不能检查链接：{}", part.display()))
                        }
                        Ok(m) if !m.is_dir() => Parent::Blocked(part.to_owned()),
                        Ok(_) => Parent::Present,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Parent::Missing,
                        Err(e) => return Err(format!("{}：{e}", part.display())),
                    },
                };
                parents.insert(part.to_owned(), state);
            }
        }
        let barrier = match parents.get(parent) {
            Some(Parent::Missing) => continue,
            Some(Parent::Blocked(path)) => Some(path),
            _ => None,
        };
        let existing = barrier.unwrap_or(&target);
        let kind = match fs::symlink_metadata(existing) {
            Ok(m) if m.file_attributes() & 0x400 != 0 => {
                return Err(format!("不能检查链接：{}", existing.display()))
            }
            Ok(_) if barrier.is_some() => "parent-file",
            Ok(m) if m.is_dir() && entry.is_dir => continue,
            Ok(m) if m.is_dir() != entry.is_dir => "type",
            Ok(_) => "file",
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}：{e}", existing.display())),
        };
        field(&mut hash, entry.name.as_bytes());
        field(&mut hash, kind.as_bytes());
        field(&mut hash, entry.modified.as_bytes());
        field(&mut hash, entry.crc.as_bytes());
        hash.update(entry.size.to_le_bytes());
        let mut target_hash = Sha256::new();
        field(&mut target_hash, path_key(existing).as_bytes());
        field(&mut target_hash, kind.as_bytes());
        let m = stamp(existing, &mut target_hash)?;
        let fingerprint: [u8; 32] = target_hash.finalize().into();
        hash.update(fingerprint);
        if kind == "file" && opts.overwrite == "overwrite" && opts.reviewed_conflicts.is_some() {
            replacements.insert(path_key(&target), fingerprint);
        }
        targets.push((path_key(&target), fingerprint));
        let millis = (m.last_write_time() as i128 / 10_000) - 11_644_473_600_000;
        conflicts.push(Conflict {
            member: entry.name.clone(),
            target: existing.clone(),
            kind,
            archive_size: (entry.size_known && !entry.is_dir).then_some(entry.size),
            existing_size: m.is_file().then_some(m.len()),
            archive_modified: entry.modified.clone(),
            existing_modified_ms: (m.last_write_time() != 0).then_some(millis as i64),
        });
    }
    targets.sort_unstable();
    let mut output_hash = Sha256::new();
    for (name, fingerprint) in targets {
        field(&mut output_hash, name.as_bytes());
        output_hash.update(fingerprint);
    }
    Ok(ConflictPreview {
        conflicts,
        revision: crate::checksum::hex(&hash.finalize()),
        destination_revision: crate::checksum::hex(&output_hash.finalize()),
        replacements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operations::{execute, Request};

    #[test]
    fn reviewed_extraction_uses_smart_scope_and_rejects_changed_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("input");
        let source = root.join("资料");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("new.txt"), b"new").unwrap();
        fs::write(source.join("same.txt"), b"incoming").unwrap();
        let path = tmp.path().join("bundle.zip").display().to_string();
        let dest = tmp.path().join("out");
        let target = dest.join("bundle/资料");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("same.txt"), b"old").unwrap();
        let selected = vec!["资料/".to_owned()];
        let mut opts = EngineOptions {
            selected,
            overwrite: "overwrite".into(),
            ..Default::default()
        };
        create(
            &path,
            &[source.display().to_string()],
            "zip",
            &Default::default(),
        )
        .unwrap();
        let preview = conflicts(&path, dest.to_str().unwrap(), true, &opts).unwrap();
        assert_eq!(preview.conflicts.len(), 1);
        let mut reviewed = opts.clone();
        reviewed.reviewed_conflicts = Some(preview.revision.clone());
        let approval = conflicts(&path, dest.to_str().unwrap(), true, &reviewed).unwrap();
        assert!(reviewed_replace(&target.join("same.txt"), &approval.replacements).unwrap());
        let late_arrival = target.join("new.txt");
        fs::write(&late_arrival, b"arrived later").unwrap();
        assert!(!reviewed_replace(&late_arrival, &approval.replacements).unwrap());
        assert!(!reviewed_replace(&late_arrival, &HashMap::new()).unwrap());
        fs::remove_file(&late_arrival).unwrap();
        let item = &preview.conflicts[0];
        assert_eq!(item.archive_size, Some(8));
        assert_eq!(item.existing_size, Some(3));
        assert!(item.existing_modified_ms.is_some());
        assert_eq!(item.target, target.join("same.txt"));
        assert!(!target.join("new.txt").exists());
        opts.reviewed_conflicts = Some(preview.revision);
        fs::write(target.join("same.txt"), b"changed").unwrap();
        let request = |options| Request {
            operation: "extract".into(),
            path: path.clone(),
            dest: dest.display().to_string(),
            smart: true,
            options,
            ..Default::default()
        };
        assert!(execute(request(opts.clone()))
            .unwrap_err()
            .contains(STALE_CONFLICTS));
        assert_eq!(fs::read(target.join("same.txt")).unwrap(), b"changed");
        assert!(!target.join("new.txt").exists());
        opts.reviewed_conflicts = Some(
            conflicts(&path, dest.to_str().unwrap(), true, &opts)
                .unwrap()
                .revision,
        );
        let late = target.join("same.txt");
        BEFORE_REVIEWED_PUBLICATION.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || fs::write(late, b"late").unwrap()))
        });
        assert!(execute(request(opts.clone()))
            .unwrap_err()
            .contains(STALE_CONFLICTS));
        assert_eq!(fs::read(target.join("same.txt")).unwrap(), b"late");
        assert!(!target.join("new.txt").exists());
        opts.reviewed_conflicts = Some(
            conflicts(&path, dest.to_str().unwrap(), true, &opts)
                .unwrap()
                .revision,
        );
        execute(request(opts)).unwrap();
        assert_eq!(fs::read(target.join("same.txt")).unwrap(), b"incoming");
    }

    #[test]
    fn sync_file_and_directory_replacements_explicitly_name_the_collision() {
        for file_first in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let input = tmp.path().join("project");
            fs::create_dir(&input).unwrap();
            let conflict = input.join("same");
            if file_first {
                fs::write(&conflict, b"old").unwrap();
            } else {
                fs::create_dir(&conflict).unwrap();
                fs::write(conflict.join("old"), b"old").unwrap();
            }
            let archive = tmp.path().join("archive.zip").display().to_string();
            let roots = vec![input.display().to_string()];
            create(&archive, &roots, "zip", &Default::default()).unwrap();
            if file_first {
                fs::remove_file(&conflict).unwrap();
                fs::create_dir(&conflict).unwrap();
            } else {
                fs::remove_file(conflict.join("old")).unwrap();
                fs::remove_dir(&conflict).unwrap();
                fs::write(&conflict, b"file").unwrap();
            }
            let original = fs::read(&archive).unwrap();
            let issue = sync(&archive, "", &roots, &Default::default())
                .err()
                .unwrap();
            assert!(issue.contains("同名") && issue.contains("same"), "{issue}");
            assert_eq!(fs::read(&archive).unwrap(), original);
        }
    }

    #[test]
    fn sync_preview_requires_the_reviewed_archive_before_disclosing_deletions() {
        let root = tempfile::tempdir().unwrap();
        let docs = root.path().join("docs");
        fs::create_dir(&docs).unwrap();
        fs::write(docs.join("keep"), b"new").unwrap();
        let inputs = [docs.display().to_string()];
        let path = root.path().join("review.zip");
        let make = |leaf: &str| {
            let mut writer = zip::ZipWriter::new(File::create_new(&path).unwrap());
            writer
                .start_file(
                    format!("docs/{leaf}"),
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            writer.finish().unwrap();
        };
        let options = || EngineOptions {
            reviewed_archive: Some(
                ReviewedInput::capture(&path, &JobControl::new())
                    .unwrap()
                    .revision()
                    .to_owned(),
            ),
            update_mode: UpdateMode::Sync,
            ..Default::default()
        };
        make("A");
        let initial = options();
        let name = path.to_str().unwrap();
        assert_eq!(
            sync(name, "", &inputs, &initial).unwrap().removed,
            ["docs/A"]
        );
        fs::rename(&path, root.path().join("original.zip")).unwrap();
        make("B");
        let before = fs::read(&path).unwrap();
        assert_eq!(
            sync(name, "", &inputs, &initial).err().as_deref(),
            Some(ReviewedInput::STALE)
        );
        assert_eq!(
            sync(name, "", &inputs, &options()).unwrap().removed,
            ["docs/B"]
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn reviewed_sync_lists_scoped_deletions_and_rejects_source_or_archive_changes() {
        for nested in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let inputs = tmp.path().join("input");
            let folder = if nested { "target" } else { "" };
            let scoped = inputs.join(folder).join("资料");
            fs::create_dir_all(scoped.join("children")).unwrap();
            fs::write(scoped.join("children/old.txt"), b"old").unwrap();
            fs::write(scoped.join("keep.txt"), b"keep").unwrap();
            let separate = inputs.join("outside.txt");
            fs::write(&separate, b"outside").unwrap();
            let path = tmp.path().join("archive.zip").display().to_string();
            let root = if nested {
                inputs.join(folder)
            } else {
                scoped.clone()
            };
            create(
                &path,
                &[root.display().to_string(), separate.display().to_string()],
                "zip",
                &Default::default(),
            )
            .unwrap();
            fs::remove_file(scoped.join("children/old.txt")).unwrap();
            let names = vec![scoped.display().to_string()];
            let mut opts = EngineOptions {
                update_mode: UpdateMode::Sync,
                ..Default::default()
            };
            let plan = sync(&path, folder, &names, &opts).unwrap();
            let prefix = if nested { "target/" } else { "" };
            assert_eq!(plan.removed, vec![format!("{prefix}资料/children/old.txt")]);
            opts.reviewed_sync = Some(plan.revision);
            let original = fs::read(&path).unwrap();
            fs::write(scoped.join("keep.txt"), b"updated content").unwrap();
            assert!(update_in_folder(&path, &names, folder, &opts)
                .unwrap_err()
                .contains(STALE_SYNC));
            assert_eq!(fs::read(&path).unwrap(), original);
            opts.reviewed_sync = Some(sync(&path, folder, &names, &opts).unwrap().revision);
            let extra = inputs.join("new-other.txt");
            fs::write(&extra, b"another").unwrap();
            update(
                &path,
                "add",
                &[extra.display().to_string()],
                &Default::default(),
            )
            .unwrap();
            let changed = fs::read(&path).unwrap();
            assert!(update_in_folder(&path, &names, folder, &opts)
                .unwrap_err()
                .contains(STALE_SYNC));
            assert_eq!(fs::read(&path).unwrap(), changed);
            opts.reviewed_sync = Some(sync(&path, folder, &names, &opts).unwrap().revision);
            let late = scoped.join("late.txt");
            update_modes_tests::AFTER_ENGINE.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move |_| {
                    fs::write(late, b"late").unwrap();
                }));
            });
            assert!(update_in_folder(&path, &names, folder, &opts)
                .unwrap_err()
                .contains(STALE_SYNC));
            assert_eq!(fs::read(&path).unwrap(), changed);
            opts.reviewed_sync = Some(sync(&path, folder, &names, &opts).unwrap().revision);
            update_in_folder(&path, &names, folder, &opts).unwrap();
            let members = list(&path, &Default::default()).unwrap();
            assert!(members.iter().any(|e| e.name == "outside.txt"));
            assert!(members.iter().any(|e| e.name == "new-other.txt"));
            assert!(!members.iter().any(|e| e.name.ends_with("old.txt")));
        }
    }
}
