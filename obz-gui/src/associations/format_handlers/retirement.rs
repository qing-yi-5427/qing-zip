//! Use the same ownership checks for simulated, transacted and fallback
//! uninstall readers. Unknown names and Windows choices are never returned.
use super::*;

pub(in crate::associations) struct Removal {
    pub(in crate::associations) entry: Edit,
    family: Option<Family>,
}

impl Removal {
    /// The fallback keeps the original key handles for rollback. Reconfirm
    /// this format's owner as well as the install-wide anchor at each step.
    pub(in crate::associations) fn current(
        &self,
        reg: &dyn RegistryStore,
        exe: &str,
        restoring: bool,
    ) -> Result<bool, String> {
        let Some(kind) = self.family else {
            return Ok(true);
        };
        let key = root(kind);
        let open = format!(r"{key}\shell\open");
        let command = format!(r"{open}\command");
        let owner_entry = self.entry.key == key && self.entry.name == OWNER_EXE;
        let command_entry = self.entry.key == command;
        // Order: candidates, metadata, command, owner. On rollback the
        // matching names are vacant only after those actions succeeded.
        let expected_owner = (!(owner_entry && restoring)).then(|| string_value(exe));
        let expected_command = if owner_entry || (command_entry && restoring) {
            None
        } else {
            Some(string_value(&open_command(exe)?))
        };
        Ok(reg.read(&key, OWNER_EXE)? == expected_owner
            && reg.read(&command, "")? == expected_command
            && dispatch::direct(reg, &open)?)
    }
}

/// The shared registration remains the uninstall anchor for every release.
/// An exact command string no longer proves ownership if Windows dispatches a
/// different handler. Use the very same reads before planning and on fallback.
pub(in crate::associations) fn anchor<E: From<String>>(
    exe: &str,
    removed_handler: bool,
    mut read: impl FnMut(&str, &str) -> Result<Option<RawValue>, E>,
) -> Result<bool, E> {
    let open = format!(r"Software\Classes\{PROGID}\shell\open");
    let command = if removed_handler {
        None
    } else {
        Some(string_value(&open_command(exe)?))
    };
    Ok(read(OWNER_KEY, "ManagedBy")? == Some(string_value(OWNER))
        && read(&format!(r"{open}\command"), "")? == command
        && dispatch::matches(&open, None, true, &mut read)?)
}

pub(in crate::associations) fn retire<E: From<String>>(
    exe: &str,
    mut read: impl FnMut(&str, &str) -> Result<Option<RawValue>, E>,
) -> Result<Option<Vec<Removal>>, E> {
    if !anchor(exe, false, &mut read)? {
        return Ok(None);
    }
    let mut result = Vec::new();
    for family in Family::ALL {
        let [owner, name, mut icon, command] = handler(family, exe, true)?;
        if read(&owner.key, &owner.name)? != owner.value
            || read(&command.key, "")? != command.value
            || !dispatch::matches(&format!(r"{}\shell\open", owner.key), None, true, &mut read)?
        {
            continue;
        }
        // Keep an individually customized icon or description. Only the
        // exact path beside the executable or EXE fallback can be retired.
        let current = read(&icon.key, "")?;
        if current != icon.value {
            icon = handler(family, exe, false)?[2].clone();
        }
        let mut push = |entry| {
            result.push(Removal {
                entry,
                family: Some(family),
            })
        };
        for &ext in EXTENSIONS {
            if Family::for_extension(ext) == family {
                push(link(ext, family));
                push(edit(
                    format!(r"{CAPABILITIES}\FileAssociations"),
                    ext,
                    Some(string_value(family.progid())),
                ));
            }
        }
        push(name);
        push(icon);
        push(command);
        push(owner);
    }
    let progid = format!(r"Software\Classes\{PROGID}");
    result.extend(
        owned_values(&progid, exe, &open_command(exe)?)
            .into_iter()
            .map(|entry| Removal {
                entry,
                family: None,
            }),
    );
    Ok(Some(result))
}
