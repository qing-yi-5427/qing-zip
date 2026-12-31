//! User-owned settings. Writes replace only a version we have successfully
//! read. Credentials and input/output lists are intentionally absent.
mod document;
mod legacy;
use document::Snapshot;
mod store;
pub use store::{ProfileEdit, ProfileUpdate, SharedSettings, Store};

use qzip_core::engine::deep_extract::Settings as Limits;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preset {
    pub name: String,
    pub format: String,
    #[serde(deserialize_with = "level")]
    pub level: Option<u8>,
    pub level_version: u8,
    pub parameters: BTreeMap<String, Value>,
}

fn level<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(v.as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| v.as_u64()?.try_into().ok()))
}

pub const TIME_KEYS: [&str; 5] = [
    "oa-store-mtime",
    "oa-store-ctime",
    "oa-store-atime",
    "oa-archive-time",
    "oa-preserve-atime",
];
pub const PRESET_KEYS: [&str; 8] = [
    "method",
    "qa-volume",
    "qa-threads",
    "oa-dictionary",
    "oa-solid",
    "oa-solid-block",
    "oa-word-size",
    "oa-test-after",
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub theme: Scheme,
    pub material: String,
    pub density: String,
    pub overwrite: String,
    pub same_folder: bool,
    pub open_after: bool,
    pub close_after: bool,
    pub deep_extract: bool,
    pub deep_limits: Limits,
    pub list_style: String,
    pub icon_size: u16,
    pub columns: Value,
    pub fit_columns: bool,
    pub tree: bool,
    pub status: bool,
    pub toolbar: String,
    pub recent: Vec<String>,
    pub profiles: Vec<Preset>,
    pub editor: String,
    pub add_preserve: bool,
    pub remember: bool,
    pub compression_times: BTreeMap<String, Value>,
    pub reduce_motion: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Scheme::System,
            material: "solid".into(),
            density: "relaxed".into(),
            overwrite: "error".into(),
            same_folder: true,
            open_after: false,
            close_after: false,
            deep_extract: false,
            deep_limits: Limits::default(),
            list_style: "details".into(),
            icon_size: 128,
            columns: Value::Null,
            fit_columns: true,
            tree: true,
            status: true,
            toolbar: "standard".into(),
            recent: vec![],
            profiles: vec![],
            editor: String::new(),
            add_preserve: false,
            remember: false,
            compression_times: BTreeMap::new(),
            reduce_motion: false,
        }
    }
}

impl Preferences {
    pub fn remember_path(&mut self, path: &str) {
        self.recent
            .retain(|p| !qing_desktop::instance::same_resolved_path(p, path));
        self.recent.insert(0, path.to_string());
        self.recent.truncate(12);
    }

    fn normalize(&mut self) {
        if !matches!(self.overwrite.as_str(), "skip" | "rename") {
            self.overwrite = "error".into();
        }
        if !matches!(self.material.as_str(), "mica" | "acrylic" | "solid") {
            self.material = "solid".into();
        }
        self.icon_size = self.icon_size.clamp(80, 256);
        // Legacy lists can contain the same path with different separators.
        // Keep the first occurrence, without folding case-sensitive names.
        for path in std::mem::take(&mut self.recent) {
            if Path::new(&path).is_absolute()
                && !path.chars().any(char::is_control)
                && !self
                    .recent
                    .iter()
                    .any(|p| qing_desktop::instance::same_resolved_path(p, &path))
            {
                self.recent.push(path);
                if self.recent.len() == 12 {
                    break;
                }
            }
        }
        self.deep_limits.dedicated_output = false;
        self.compression_times
            .retain(|key, v| TIME_KEYS.contains(&key.as_str()) && scalar(v));
        self.profiles.retain_mut(|p| {
            p.parameters.retain(|k, v| {
                (PRESET_KEYS.contains(&k.as_str()) || TIME_KEYS.contains(&k.as_str())) && scalar(v)
            });
            !p.name.trim().is_empty() && p.name.chars().count() <= 80
        });
    }
}
fn scalar(v: &Value) -> bool {
    v.is_boolean() || v.is_number() || v.as_str().is_some_and(|s| s.len() <= 48)
}

#[derive(Serialize, Deserialize)]
struct Disk {
    schema: u32,
    preferences: Preferences,
}

pub fn isolated() -> bool {
    std::env::var_os("QING_ZIP_ISOLATED").is_some()
}

pub fn disposable_profile(root: &Path) -> bool {
    let Some(profile) = root.parent() else {
        return false;
    };
    root == profile.join("local")
        && std::env::temp_dir() == profile.join("temp")
        && fs::read(profile.join(".qing-bench")).is_ok_and(|v| v == b"isolated-v1")
}

#[derive(Clone)]
enum SettingsSource {
    Native,
    Legacy { root: PathBuf, present: bool },
    New,
}

fn read(path: &Path, old_root: Option<&Path>) -> anyhow::Result<(Preferences, SettingsSource)> {
    if let Some(p) = Snapshot::load(path)? {
        return Ok((p.value, SettingsSource::Native));
    }
    match old_root {
        Some(root) => {
            let imported = legacy::import(root)?;
            let source = SettingsSource::Legacy {
                root: root.to_owned(),
                present: imported.is_some(),
            };
            Ok((imported.unwrap_or_default(), source))
        }
        None => Ok((Preferences::default(), SettingsSource::New)),
    }
}

#[cfg(test)]
fn save(path: &Path, value: Preferences) -> anyhow::Result<()> {
    let mut disk = Snapshot::load(path)?.unwrap_or_else(|| Snapshot::fresh(Preferences::default()));
    disk.value = value;
    disk.save(path)
}

pub struct AccessTime(pub bool);
impl gpui::Global for AccessTime {}
pub fn add_preserve(cx: &gpui::App) -> bool {
    cx.try_global::<AccessTime>().is_some_and(|p| p.0)
}
pub fn set_add_preserve(value: bool, cx: &mut gpui::App) {
    cx.set_global(AccessTime(value));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overwrite_and_credentials_are_never_persisted() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("prefs.json");
        let mut pref = Preferences {
            overwrite: "overwrite".into(),
            ..Default::default()
        };
        pref.profiles.push(serde_json::from_str(r#"{"name":"媒体","format":"7z","level":"9","parameters":{"password":"SECRET","dest":"SECRET","method":"LZMA2"}}"#).unwrap());
        save(&dest, pref).unwrap();
        let (saved, _) = read(&dest, None).unwrap();
        assert_eq!(saved.overwrite, "error");
        assert_eq!(saved.profiles[0].level, Some(9));
        assert_eq!(saved.profiles[0].parameters.len(), 1);
        assert!(!fs::read_to_string(&dest).unwrap().contains("SECRET"));
        save(&dest, saved).unwrap();
        assert!(read(&dest, None).is_ok());
        fs::write(&dest, b"broken").unwrap();
        assert!(read(&dest, None).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"broken");
    }
}
