//! Check the launch routes which can supersede an otherwise exact command.
//! A menu may carry unrelated metadata. We leave that untouched, but never
//! claim or enable a verb with an alternate executable handler.
use super::*;

pub(super) fn direct(reg: &(impl RegistryStore + ?Sized), root: &str) -> Result<bool, String> {
    matches(root, None, true, |key, name| reg.read(key, name))
}

pub(super) fn matches<E>(
    root: &str,
    delegate_class: Option<&str>,
    command: bool,
    mut read: impl FnMut(&str, &str) -> Result<Option<RawValue>, E>,
) -> Result<bool, E> {
    for name in [
        "ExplorerCommandHandler",
        "SubCommands",
        "ExtendedSubCommandsKey",
        "CommandStateHandler",
    ] {
        if read(root, name)?.is_some() {
            return Ok(false);
        }
    }
    let path = format!(r"{root}\command");
    if delegate_class.is_none() && read(&path, "DelegateExecute")?.is_some() {
        return Ok(false);
    }
    if !command && read(&path, "")?.is_some() {
        return Ok(false);
    }
    if let Some(class) = delegate_class {
        for suffix in [
            "InprocServer32",
            "InprocHandler32",
            "TreatAs",
            "AutoTreatAs",
        ] {
            if read(&format!(r"{class}\{suffix}"), "")?.is_some() {
                return Ok(false);
            }
        }
        if read(&format!(r"{class}\LocalServer32"), "ServerExecutable")?.is_some()
            || read(class, "AppID")?.is_some()
        {
            return Ok(false);
        }
    }
    Ok(true)
}
