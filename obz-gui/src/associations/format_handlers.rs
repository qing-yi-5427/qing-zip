//! Optional format-specific candidates. The shared OpenArchive handler stays
//! valid for old Windows choices, portable copies and installs without artwork.
use super::{
    format_icons::{Family, Icons},
    *,
};

mod defaults;
mod retirement;
pub(super) use defaults::Defaults;
pub(super) use retirement::{anchor, retire};

const OWNER_EXE: &str = "QingZipExecutable";
const CONFLICT: &str = "格式图标或打开方式的归属已变化，已保留原设置。请刷新后检查。";

fn root(kind: Family) -> String {
    format!(r"Software\Classes\{}", kind.progid())
}

fn handler(kind: Family, exe: &str, image: bool) -> Result<[Edit; 4], String> {
    let key = root(kind);
    let icon = if image {
        kind.icon(exe)?
    } else {
        format!("{},0", quoted_executable(exe)?)
    };
    Ok([
        edit(&key, OWNER_EXE, Some(string_value(exe))),
        edit(&key, "", Some(string_value(kind.description()))),
        edit(format!(r"{key}\DefaultIcon"), "", Some(string_value(&icon))),
        edit(
            format!(r"{key}\shell\open\command"),
            "",
            Some(string_value(&open_command(exe)?)),
        ),
    ])
}

fn link(ext: &str, kind: Family) -> Edit {
    edit(
        format!(r"Software\Classes\{ext}\OpenWithProgids"),
        kind.progid(),
        Some(RawValue {
            kind: REG_NONE,
            data: vec![],
        }),
    )
}

/// Keep the exact icon and command in a reviewed draft, including unselected
/// families. A parallel repair must expire the old draft.
pub(super) fn watch(exe: &str) -> Result<Vec<Edit>, String> {
    let mut entries = Vec::new();
    for kind in Family::ALL {
        entries.extend(handler(kind, exe, true)?);
    }
    for ext in EXTENSIONS {
        entries.push(link(ext, Family::for_extension(ext)));
    }
    Ok(entries)
}

pub(super) fn registered(
    reg: &(impl RegistryStore + ?Sized),
    ext: &str,
    exe: &str,
) -> Result<bool, String> {
    let raw = reg.read(&format!(r"{CAPABILITIES}\FileAssociations"), ext)?;
    let kind = Family::for_extension(ext);
    let candidate = if raw == Some(string_value(PROGID)) {
        registration::candidates(ext)[0].clone()
    } else if raw == Some(string_value(kind.progid())) {
        let key = root(kind);
        if reg.read(&key, OWNER_EXE)? != Some(string_value(exe))
            || reg.read(&format!(r"{key}\shell\open\command"), "")?
                != Some(string_value(&open_command(exe)?))
            || !dispatch::direct(reg, &format!(r"{key}\shell\open"))?
        {
            return Ok(false);
        }
        link(ext, kind)
    } else {
        return Ok(false);
    };
    Ok(reg.read(&candidate.key, &candidate.name)? == candidate.value)
}

#[derive(Clone, Copy, Default)]
struct Use {
    existing: bool,
    requested: bool,
    default: bool,
}

/// Only the reviewable settings action supplies an icon inventory. Existing
/// shared candidates keep their identity until an explicit repair. Neither
/// installer provisioning nor an unrelated format edit migrates them.
pub(super) fn plan(
    reg: &dyn RegistryStore,
    selected: &BTreeSet<String>,
    defaults: &Defaults,
    old: &str,
    exe: &str,
    owns: bool,
    review: Option<(Icons, bool)>,
) -> Result<Vec<Edit>, String> {
    let mut groups = std::collections::BTreeMap::<Family, Use>::new();
    for &kind in &defaults.families {
        groups.entry(kind).or_default().default = true;
    }
    // A class retained solely as a default can outlive its last candidate.
    // Once the user selects a different default, withdraw that old class on
    // the next reviewed save, but never claim an unowned or foreign class.
    if owns && review.is_some() {
        let owner = string_value(old);
        for kind in Family::ALL {
            if reg.read(&root(kind), OWNER_EXE)?.as_ref() == Some(&owner) {
                groups.entry(kind).or_default();
            }
        }
    }
    let mut links = Vec::new();
    for &ext in EXTENSIONS {
        let family = Family::for_extension(ext);
        let [mut legacy, mut capability] = registration::candidates(ext);
        let mut typed = link(ext, family);
        let legacy_old = reg.read(&legacy.key, &legacy.name)?;
        let typed_old = reg.read(&typed.key, &typed.name)?;
        let cap_old = reg.read(&capability.key, &capability.name)?;
        let target = Some(string_value(family.progid()));
        let existing = typed_old.is_some() || (cap_old == target);
        let shared = legacy_old.is_some() || (cap_old.is_some() && cap_old == capability.value);
        if (existing && shared)
            || (!owns && (existing || shared))
            || (legacy_old.is_some() && legacy_old != legacy.value)
            || (typed_old.is_some() && typed_old != typed.value)
            || (cap_old.is_some() && cap_old != target && cap_old != capability.value)
        {
            return Err(CONFLICT.into());
        }
        let want = selected.contains(ext);
        let promote = review.is_some_and(|(icons, repair)| {
            icons.has(family) && (!shared || repair) && !defaults.legacy_or_current.contains(ext)
        });
        let specific = want && (existing || promote);
        if existing || specific {
            let group = groups.entry(family).or_default();
            group.existing |= existing;
            group.requested |= specific;
        }
        legacy.expected = Some(legacy_old);
        typed.expected = Some(typed_old);
        capability.expected = Some(cap_old);
        if !want || specific {
            legacy.value = None;
        }
        if !specific {
            typed.value = None;
        }
        capability.value = if specific {
            target
        } else if want {
            capability.value
        } else {
            None
        };
        links.extend([legacy, typed, capability]);
    }

    // Publish handlers before their candidates. Withdraw the candidates
    // before removing a handler, and never remove a current Windows choice.
    let mut entries = Vec::new();
    let mut retire = Vec::new();
    for (kind, usage) in groups {
        let key = root(kind);
        let previous = handler(kind, old, true)?;
        let fallback = handler(kind, old, false)?;
        let current = previous
            .iter()
            .map(|e| reg.read(&e.key, &e.name))
            .collect::<Result<Vec<_>, _>>()?;
        let occupied = current.iter().any(Option::is_some);
        if !occupied && usage.default && !usage.requested && !usage.existing {
            continue;
        }
        if !dispatch::direct(reg, &format!(r"{key}\shell\open"))?
            || ((occupied || usage.existing)
                && (!owns || current[0] != previous[0].value || current[3] != previous[3].value))
        {
            return Err(CONFLICT.into());
        }
        let image = review.map_or(current[2] == previous[2].value, |(icons, _)| {
            icons.has(kind)
        });
        let keep = usage.requested || usage.default;
        let mut pending = Vec::new();
        for (i, mut entry) in handler(kind, exe, image)?.into_iter().enumerate() {
            if current[i].is_some()
                && current[i] != previous[i].value
                && current[i] != fallback[i].value
            {
                return Err(CONFLICT.into());
            }
            entry.expected = Some(current[i].clone());
            if !keep {
                entry.value = None;
            }
            pending.push(entry);
        }
        if keep {
            entries.extend(pending);
        } else {
            retire.extend(pending.into_iter().rev());
        }
    }
    entries.extend(links);
    entries.extend(retire);
    Ok(entries)
}
