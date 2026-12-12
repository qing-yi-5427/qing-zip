//! Review additions by the Windows path they will actually occupy. A valid
//! codec stream alone is insufficient proof of the requested edit.
use super::*;

struct Input {
    directory: bool,
    size: u64,
    path: PathBuf,
}

struct Expected {
    directory: bool,
    // Update/Fresh/Sync may keep the old bytes according to the engine's
    // format-specific time precision. A plain Add must use the new bytes.
    old_size: Option<u64>,
    new_size: Option<u64>,
    crc: String,
    retained: Option<(String, String, bool)>,
}

pub(super) struct Plan {
    renames: Vec<String>,
    expected: HashMap<String, Expected>,
    ancestors: HashSet<String>,
    zip_comment: Option<Vec<u8>>,
}

fn tree(entries: &[Entry], ctl: &JobControl) -> Result<BTreeMap<String, (bool, u64)>, String> {
    let mut tree = BTreeMap::new();
    for item in entries {
        ctl.check()?;
        register_tree_member(
            &mut tree,
            &validate_name(&item.name)?,
            item.is_dir,
            item.size,
        )
        .map_err(|_| format!("文件和目录占用同一路径，未修改压缩包：{}", item.name))?;
    }
    Ok(tree)
}

fn source_inventory(
    names: &[String],
    cwd: Option<&Path>,
    ctl: &JobControl,
) -> Result<(HashMap<String, Input>, HashSet<String>), String> {
    let mut inputs = HashMap::new();
    let mut roots = HashSet::new();
    let mut pending = Vec::new();
    for name in names {
        let p = Path::new(name);
        let (member, source) = match cwd {
            Some(folder) => (validate_new_member_name(name)?, folder.join(p)),
            None => (
                PathBuf::from(p.file_name().ok_or("missing input name")?),
                p.to_owned(),
            ),
        };
        roots.insert(path_key(&member));
        pending.push((member, source));
    }
    while let Some((member, source)) = pending.pop() {
        ctl.check()?;
        let key = path_key(&member);
        let metadata = fs::symlink_metadata(&source).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let reparse = std::os::windows::fs::MetadataExt::file_attributes(&metadata) & 0x400 != 0;
        #[cfg(not(windows))]
        let reparse = metadata.file_type().is_symlink();
        if reparse || !(metadata.is_dir() || metadata.is_file()) {
            return Err(format!("无法核对来源，未修改压缩包：{}", member.display()));
        }
        if metadata.is_dir() {
            no_links(&source)?;
            for entry in fs::read_dir(&source).map_err(|e| e.to_string())? {
                ctl.check()?;
                let entry = entry.map_err(|e| e.to_string())?;
                pending.push((member.join(entry.file_name()), entry.path()));
            }
        }
        let item = Input {
            directory: metadata.is_dir(),
            size: metadata.len(),
            path: source,
        };
        if inputs.insert(key, item).is_some() {
            return Err(format!("多个来源同名，未修改压缩包：{}", member.display()));
        }
    }
    Ok((inputs, roots))
}

fn input_crc(path: &Path, ctl: &JobControl) -> Result<String, String> {
    no_links(path)?;
    let mut file = crate::engine_stream::pin(path)?;
    let mut hash = crc32fast::Hasher::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        ctl.check()?;
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:08X}", hash.finalize()))
}

fn comment(path: &Path) -> Result<Vec<u8>, String> {
    let mut file = crate::engine_stream::pin(path)?;
    let record = zip_volume_view::single_disk_record(&mut file)?.ok_or("无法核对 ZIP 注释")?;
    file.seek(SeekFrom::Start(record.end_record + 22))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    (&mut *file)
        .take(65536)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

impl Plan {
    pub(super) fn new(
        before: &[Entry],
        names: &[String],
        cwd: Option<&Path>,
        zip: Option<&Path>,
        opts: &EngineOptions,
    ) -> Result<Self, String> {
        let ctl = control(opts);
        let mut paths = tree(before, &ctl)?;
        let (inputs, roots) = source_inventory(names, cwd, &ctl)?;
        let mut expected = HashMap::new();
        let mut ancestors = HashSet::new();
        for (key, input) in &inputs {
            ctl.check()?;
            let member = Path::new(key);
            register_tree_member_for_add(&mut paths, member, input)?;
            for parent in member.ancestors().skip(1) {
                if !parent.as_os_str().is_empty() {
                    ancestors.insert(path_key(parent));
                }
            }
            if opts.update_mode != UpdateMode::Fresh {
                expected.insert(
                    key.clone(),
                    Expected {
                        directory: input.directory,
                        new_size: Some(input.size),
                        old_size: None,
                        crc: String::new(),
                        retained: None,
                    },
                );
            }
        }
        let mut aliases = Vec::new();
        for item in before {
            ctl.check()?;
            let member = validate_name(&item.name)?;
            let key = path_key(&member);
            if let Some(input) = inputs.get(&key) {
                let raw = item.name.replace('\\', "/");
                let raw = raw.trim_end_matches('/');
                let normalized = normalized_member_name(raw)?;
                // Do not treat an illegal-character substitution as permission
                // to replace a differently spelled raw archive member.
                if path_key(Path::new(&*normalized)) != key {
                    return Err(format!("包内名称有歧义，未修改压缩包：{}", item.name));
                }
                if raw != normalized {
                    aliases.push((raw.to_owned(), normalized.into_owned()));
                }
                let always = opts.update_mode == UpdateMode::Add;
                // Distinguish unchanged yet valid proposals from a replacement
                // with the same length. Never open a preservation-mode source
                // with a reader that would change its access time.
                let crc = if always
                    && !input.directory
                    && item.size == input.size
                    && !item.crc.is_empty()
                    && opts.password.is_none()
                    && (!opts.preserve_input_atime || cwd.is_some())
                {
                    input_crc(&input.path, &ctl)?
                } else {
                    String::new()
                };
                expected.insert(
                    key,
                    Expected {
                        directory: item.is_dir,
                        old_size: (!always && item.size_known).then_some(item.size),
                        new_size: Some(input.size),
                        crc,
                        retained: None,
                    },
                );
            } else if opts.update_mode != UpdateMode::Sync
                || !member.ancestors().any(|p| roots.contains(&path_key(p)))
            {
                expected.insert(
                    key,
                    Expected {
                        directory: item.is_dir,
                        old_size: item.size_known.then_some(item.size),
                        new_size: None,
                        crc: item.crc.clone(),
                        retained: Some((
                            item.comment.clone(),
                            item.attributes.clone(),
                            item.encrypted,
                        )),
                    },
                );
            }
        }
        // The console recognizes the first matching prefix. Handle specific
        // descendants before their visible directory, in one private rewrite.
        aliases.sort_by_key(|(raw, _)| std::cmp::Reverse(raw.len()));
        let renames = aliases
            .into_iter()
            .flat_map(|(raw, target)| [raw, target])
            .collect();
        Ok(Self {
            renames,
            expected,
            ancestors,
            zip_comment: zip.map(comment).transpose()?,
        })
    }

    pub(super) fn needs_private_copy(&self) -> bool {
        !self.renames.is_empty()
    }

    pub(super) fn prepare(&self, staged: &Path, opts: &EngineOptions) -> Result<(), String> {
        if self.renames.is_empty() {
            return Ok(());
        }
        control(opts).check()?;
        // Match literal original names. Never delete a directory as a way of
        // normalizing it, since that would discard its unselected descendants.
        let mut args = base("rn", opts)?;
        args.push("-spf".into());
        #[cfg(windows)]
        let _list = update_list::append(&mut args, staged, self.renames.clone())?;
        #[cfg(not(windows))]
        {
            args.extend(["--".to_owned(), staged.display().to_string()]);
            args.extend(self.renames.iter().cloned());
        }
        let (log, _) = run_program_log_with_directory(
            executable()?,
            &args,
            None,
            opts,
            None,
            false,
            false,
            None,
            None,
            EngineLifetime::Ordinary,
        )?;
        read_engine_output(log)?;
        Ok(())
    }

    pub(super) fn verify(
        &self,
        staged: &Path,
        tar_source: Option<&Path>,
        opts: &EngineOptions,
    ) -> Result<(), String> {
        let ctl = control(opts);
        if let Some(original) = &self.zip_comment {
            if &comment(staged)? != original {
                return Err("更新会丢失 ZIP 注释，未修改压缩包".into());
            }
        }
        let entries = list_as_named(staged.to_str().ok_or("invalid archive path")?, opts)?;
        tree(&entries, &ctl)?;
        let mut seen = HashSet::new();
        for item in entries {
            ctl.check()?;
            let key = path_key(&validate_name(&item.name)?);
            if let Some(expected) = self.expected.get(&key) {
                let sizes = [expected.old_size, expected.new_size];
                if item.is_dir != expected.directory
                    || !item.is_dir
                        && sizes.iter().any(Option::is_some)
                        && (!item.size_known || !sizes.contains(&Some(item.size)))
                    || !expected.crc.is_empty() && !expected.crc.eq_ignore_ascii_case(&item.crc)
                    || expected
                        .retained
                        .as_ref()
                        .is_some_and(|(notes, attr, encrypted)| {
                            // 7-Zip exposes the TAR extension record's own path
                            // (e.g. ././@PaxHeader_) as a comment. It changes
                            // when portable headers are rebuilt. tar_paths
                            // independently checks actual PAX metadata and
                            // rejects extensions it cannot preserve.
                            (tar_source.is_none() && notes != &item.comment)
                                || attr != &item.attributes
                                || *encrypted != item.encrypted
                        })
                    || !seen.insert(key)
                {
                    return Err(format!(
                        "更新后的内容与预期不符，未修改压缩包：{}",
                        item.name
                    ));
                }
            } else if !item.is_dir || !self.ancestors.contains(&key) {
                return Err(format!(
                    "更新结果含未选择的项目，未修改压缩包：{}",
                    item.name
                ));
            }
        }
        if let Some(missing) = self.expected.keys().find(|key| !seen.contains(*key)) {
            return Err(format!("更新结果缺少项目，未修改压缩包：{missing}"));
        }
        if let Some(source) = tar_source {
            edit_members::verify_tar_payloads(
                source,
                staged,
                &HashMap::new(),
                Some(self),
                opts,
                &ctl,
            )?;
        }
        Ok(())
    }

    pub(super) fn retained(&self, key: &str) -> bool {
        self.expected
            .get(key)
            .is_some_and(|member| member.retained.is_some())
    }
}

fn register_tree_member_for_add(
    tree: &mut BTreeMap<String, (bool, u64)>,
    path: &Path,
    input: &Input,
) -> Result<(), String> {
    let key = path_key(path);
    if tree
        .get(&key)
        .is_some_and(|&(dir, _)| dir != input.directory)
        || path
            .ancestors()
            .skip(1)
            .any(|parent| tree.get(&path_key(parent)).is_some_and(|v| !v.0))
    {
        return Err(format!("文件和目录同名，未修改压缩包：{}", path.display()));
    }
    tree.insert(key, (input.directory, input.size));
    Ok(())
}
