//! All three Windows sources are read-only. A UserChoice can mask a
//! classic extension default. Removing its handler would still break
//! opening files once that choice changes.
use super::*;

#[derive(Default, Eq, PartialEq)]
pub(in crate::associations) struct Defaults {
    values: Vec<(Option<RawValue>, Option<RawValue>, Option<String>)>,
    visible: std::collections::BTreeMap<&'static str, String>,
    pub(super) legacy_or_current: BTreeSet<&'static str>,
    pub(super) families: BTreeSet<Family>,
}

impl Defaults {
    pub(in crate::associations) fn read(
        reg: &(impl RegistryStore + ?Sized),
    ) -> Result<Self, String> {
        let mut result = Self::default();
        for &ext in EXTENSIONS {
            let choice = format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice"
            );
            let user = reg.read(&choice, "ProgId")?;
            let direct = reg.read(&format!(r"Software\Classes\{ext}"), "")?;
            let merged = reg.classes_default(ext)?;
            for value in [
                string_data(user.clone()),
                string_data(direct.clone()),
                merged.clone(),
            ]
            .into_iter()
            .flatten()
            {
                if open_with::is_handler(&value) {
                    result.legacy_or_current.insert(ext);
                }
                if let Some(kind) = Family::ALL
                    .into_iter()
                    .find(|family| value.eq_ignore_ascii_case(family.progid()))
                {
                    result.families.insert(kind);
                }
                result.visible.entry(ext).or_insert(value);
            }
            result.values.push((user, direct, merged));
        }
        Ok(result)
    }

    pub(in crate::associations) fn current(&self, ext: &str) -> Option<String> {
        self.visible.get(ext).cloned()
    }

    pub(in crate::associations) fn any(&self) -> bool {
        !self.legacy_or_current.is_empty()
    }
}
