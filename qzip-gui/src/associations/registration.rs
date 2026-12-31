//! Exact, reviewable candidate registration. The shared ManagedBy marker is
//! insufficient proof for individual fields after a manual or portable edit.
use super::*;

pub(super) fn handler(reg: &(impl RegistryStore + ?Sized)) -> Result<Option<String>, String> {
    let root = format!(r"Software\Classes\{PROGID}\shell\open");
    if !dispatch::direct(reg, &root)? {
        return Ok(None);
    }
    let key = format!(r"{root}\command");
    let Some(raw) = reg.read(&key, "")? else {
        return Ok(None);
    };
    let Some(command) = string_data(Some(raw.clone())) else {
        return Ok(None);
    };
    let Some(exe) = command
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix("\" \"%1\""))
    else {
        return Ok(None);
    };
    Ok(open_command(exe)
        .ok()
        .filter(|s| raw == string_value(s))
        .map(|_| exe.into()))
}

/// Accept a portable takeover only for a coherent previous installation of
/// this product. Deselecting formats never takes ownership of another copy.
pub(super) fn registration_edits(
    reg: &dyn RegistryStore,
    selected: &BTreeSet<String>,
    exe: &str,
) -> Result<Vec<Edit>, String> {
    plan(reg, selected, exe, None)
}

pub(super) fn plan(
    reg: &dyn RegistryStore,
    selected: &BTreeSet<String>,
    exe: &str,
    review: Option<(format_icons::Icons, bool)>,
) -> Result<Vec<Edit>, String> {
    let marker = reg.read(OWNER_KEY, "ManagedBy")?;
    let owns = marker == Some(string_value(OWNER));
    if !owns && selected.is_empty() {
        return Ok(Vec::new());
    }
    if !dispatch::direct(reg, &format!(r"Software\Classes\{PROGID}\shell\open"))? {
        return Err("此文件类型使用其他打开程序，未修改关联。".into());
    }
    let previous = open_with::owner(reg)?;
    let old = previous.as_deref().unwrap_or(exe);
    if old != exe
        && (selected.is_empty()
            || !owns
            || !Path::new(old)
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("qing-zip.exe"))
            || handler(reg)?.as_deref() != Some(old))
    {
        return Err("打开方式来自另一份程序，请用原来的程序管理或先刷新状态。".into());
    }
    let command = open_command(exe)?;
    let progid = format!(r"Software\Classes\{PROGID}");
    let defaults = format_handlers::Defaults::read(reg)?;
    let keep_handler = !selected.is_empty() || defaults.any();
    let mut edits = format_handlers::plan(reg, selected, &defaults, old, exe, owns, review)?;
    let mut plan = |mut entry: Edit, known: Option<RawValue>, keep: bool| -> Result<(), String> {
        let current = reg.read(&entry.key, &entry.name)?;
        if current.is_some() && (!owns || current != known) {
            return Err("同名文件关联已由其他程序更改，已保留原设置，请刷新后检查。".into());
        }
        if !keep {
            entry.value = None;
        }
        entry.expected = Some(current);
        // Recheck even unchanged values. apply_edits skips redundant writes.
        edits.push(entry);
        Ok(())
    };
    for (entry, old) in capability_values(exe)
        .into_iter()
        .zip(capability_values(old))
    {
        plan(entry, old.value, !selected.is_empty())?;
    }
    for (entry, previous) in handler_values(&progid, exe, &command)
        .into_iter()
        .zip(handler_values(&progid, old, &open_command(old)?))
    {
        let keep = keep_handler || entry.key == OWNER_KEY;
        plan(entry, previous.value, keep)?;
    }
    edits.extend(open_with::application_edits(
        reg,
        selected,
        exe,
        keep_handler,
    )?);
    Ok(edits)
}

pub(super) fn candidates(ext: &str) -> [Edit; 2] {
    [
        edit(
            format!(r"Software\Classes\{ext}\OpenWithProgids"),
            PROGID,
            Some(RawValue {
                kind: REG_NONE,
                data: vec![],
            }),
        ),
        edit(
            format!(r"{CAPABILITIES}\FileAssociations"),
            ext,
            Some(string_value(PROGID)),
        ),
    ]
}

/// An unrelated process may change an already-written entry while the next
/// candidate is being published. Re-read the complete plan and launch routes
/// before reporting success. Rollback only touches values still equal to ours.
pub(super) fn apply_reviewed(
    reg: &dyn RegistryStore,
    entries: Vec<Edit>,
    defaults: &format_handlers::Defaults,
) -> Result<(), String> {
    apply_borrowed(reg, &entries, None, || {
        for entry in &entries {
            if let Some(verb) = entry.key.strip_suffix(r"\command") {
                if !dispatch::direct(reg, verb)? {
                    return Err("打开命令已被其他程序接管，请刷新状态。".into());
                }
            }
        }
        if &format_handlers::Defaults::read(reg)? != defaults {
            return Err("默认应用已变化，请刷新状态并核对。".into());
        }
        Ok(())
    })
}
