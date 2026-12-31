//! Read both owner roots and plan a file-compression verb update. An absent
//! key is different from an existing key without our owner value. The caller
//! supplies a single read view and executes the edits only after this returns.
use super::*;

pub(in crate::associations) struct Plan {
    pub(in crate::associations) edits: Vec<Edit>,
    // Child first. On enable only newly created keys can be cleaned up on
    // fallback failure. On disable inspect all four keys after applying edits.
    pub(in crate::associations) cleanup: Vec<String>,
}

pub(in crate::associations) fn prepare<K>(
    exe: &str,
    enable: bool,
    fallback: bool,
    open: impl Fn(&str) -> Result<Option<K>, String>,
    query: impl Fn(&K, &str) -> Result<Option<RawValue>, String>,
) -> Result<Option<Plan>, String> {
    let server = format!(r"{CLASS}\LocalServer32");
    let command = format!(r"{VERB}\command");
    let read = |path: &str, name: &str| match open(path)? {
        Some(key) => query(&key, name),
        None => Ok(None),
    };
    if !dispatch::matches(VERB, Some(CLASS), false, read)? {
        return Err("文件压缩入口使用其他处理程序，已保留原注册。".into());
    }

    let mut previous = None;
    for root in [CLASS, VERB] {
        if let Some(key) = open(root)? {
            let raw = query(&key, OWNER_VALUE)?;
            let owner = string_data(raw.clone()).filter(|s| raw == Some(string_value(s)));
            if !enable && owner.as_deref() != Some(exe) {
                return Ok(None);
            }
            let owner = owner.ok_or("此右键入口已有其他注册")?;
            if previous.as_ref().is_some_and(|path| path != &owner) {
                return Err("右键入口的注册来自不同安装目录".into());
            }
            previous = Some(owner);
        } else if !enable {
            return Ok(None);
        }
    }
    let old = previous.as_deref().unwrap_or(exe);
    if !enable {
        for (path, name, expected) in [
            (server.as_str(), "", server_command(exe)?),
            (command.as_str(), "DelegateExecute", CLSID.into()),
        ] {
            if read(path, name)? != Some(string_value(&expected)) {
                return Ok(None);
            }
        }
    }

    let label = "用 qing-zip 压缩…";
    let values = [
        (CLASS, OWNER_VALUE, old.to_owned(), exe.to_owned()),
        (
            server.as_str(),
            "",
            server_command(old)?,
            server_command(exe)?,
        ),
        (VERB, OWNER_VALUE, old.to_owned(), exe.to_owned()),
        (VERB, "MUIVerb", label.into(), label.into()),
        (
            VERB,
            "Icon",
            format!("{},0", quoted_executable(old)?),
            format!("{},0", quoted_executable(exe)?),
        ),
        (VERB, "MultiSelectModel", "Player".into(), "Player".into()),
        (
            command.as_str(),
            "DelegateExecute",
            CLSID.into(),
            CLSID.into(),
        ),
    ];
    let mut cleanup = Vec::new();
    for path in [server.as_str(), CLASS, command.as_str(), VERB] {
        if !enable || (fallback && open(path)?.is_none()) {
            cleanup.push(path.to_owned());
        }
    }
    let mut edits = Vec::new();
    for (path, name, before, after) in values {
        let value = read(path, name)?;
        let legacy_single = enable
            && previous.as_deref() == Some(exe)
            && name == "MultiSelectModel"
            && value == Some(string_value("Single"));
        if value.is_some() && value != Some(string_value(&before)) && !legacy_single {
            if enable {
                return Err("已有其他程序或用户修改过此右键入口".into());
            }
            continue;
        }
        let desired = enable.then(|| string_value(&after));
        if value != desired {
            let mut change = edit(path, name, desired);
            change.expected = Some(value);
            edits.push(change);
        }
    }
    if !enable {
        edits.reverse();
    }
    Ok(Some(Plan { edits, cleanup }))
}

/// The ordinary writer cannot depend on a consistent transaction snapshot.
/// Verify unchanged servicing fields and the selected dispatch path before
/// the paired folder edit is allowed to complete.
pub(in crate::associations) fn apply_fallback(
    reg: &dyn RegistryStore,
    exe: &str,
    enable: bool,
    edits: Vec<Edit>,
    fail_after: Option<usize>,
) -> Result<(), String> {
    apply_then(reg, edits, fail_after, || {
        let consistent = if enable {
            enabled_for(reg, exe)?
        } else {
            dispatch::matches(VERB, Some(CLASS), false, |key, name| reg.read(key, name))?
        };
        if !consistent {
            return Err("文件压缩设置已变化，请刷新后核对。".into());
        }
        Ok(())
    })
}
