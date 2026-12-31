//! Read only the previous application's own localStorage. LevelDB recovery and
//! manifest writes happen in a bounded memory environment, never in the original.
use super::*;
use rusty_leveldb::{DB, Options};
mod snapshot;

fn decode(data: &[u8]) -> Option<String> {
    match data.split_first()? {
        (1, rest) => Some(rest.iter().map(|b| char::from(*b)).collect()),
        (0, rest) if rest.len() % 2 == 0 => String::from_utf16(
            &rest
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect::<Vec<_>>(),
        )
        .ok(),
        _ => None,
    }
}

const NAMES: &[&str] = &[
    "qing-preferences",
    "qing-recent",
    "qing-profiles",
    "qing-columns",
    "qing-fit-columns",
    "qing-menu-layout",
    "qing-editor-path",
    "qing-add-preserve-atime",
    "qing-remember-extraction-passwords",
    "qing-compression-times",
];

fn transfer(db: &mut DB) -> anyhow::Result<Preferences> {
    // Never fall back from a corrupt value to a missing key or mix two
    // origins. A whole origin with an explicit preferences record wins.
    let view = db.get_snapshot();
    let mut source = BTreeMap::new();
    for origin in ["http://tauri.localhost", "https://tauri.localhost"] {
        let mut values = BTreeMap::new();
        for &name in NAMES {
            let key = format!("_{origin}\0\u{1}{name}");
            if let Some(bytes) = db.get_at(&view, key.as_bytes())? {
                let text =
                    decode(&bytes).ok_or_else(|| anyhow::anyhow!("旧配置编码异常（{name}）"))?;
                values.insert(name, text);
            }
        }
        if values.contains_key("qing-preferences") {
            source = values;
            break;
        }
        if source.is_empty() {
            source = values;
        }
    }
    let mut take = |name: &str| source.remove(name);
    let mut p: Preferences = take("qing-preferences")
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    if let Some(s) = take("qing-recent") {
        p.recent = serde_json::from_str(&s)?;
    }
    if let Some(s) = take("qing-profiles") {
        p.profiles = serde_json::from_str(&s)?;
    }
    if let Some(s) = take("qing-columns") {
        p.columns = serde_json::from_str(&s)?;
    }
    p.fit_columns = take("qing-fit-columns").map_or(!p.columns.is_array(), |s| s == "true");
    if let Some(s) = take("qing-menu-layout") {
        let v: Value = serde_json::from_str(&s)?;
        p.tree = v["tree"] != "hidden";
        p.status = v["status"] != "hidden";
        if let Some(t @ ("hidden" | "small" | "large" | "standard")) = v["toolbar"].as_str() {
            p.toolbar = t.to_string();
        }
    }
    p.editor = take("qing-editor-path").unwrap_or_default();
    p.add_preserve = take("qing-add-preserve-atime").as_deref() == Some("true");
    p.remember = take("qing-remember-extraction-passwords").as_deref() == Some("on");
    if let Some(s) = take("qing-compression-times") {
        p.compression_times = serde_json::from_str(&s)?;
    }
    p.normalize();
    Ok(p)
}
fn import_file(name: &str) -> bool {
    if name == "CURRENT" {
        return true;
    }
    if let Some(s) = name.strip_prefix("MANIFEST-") {
        return !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    }
    name.split_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && stem.bytes().all(|b| b.is_ascii_digit())
            && matches!(ext, "ldb" | "sst" | "log")
    })
}

pub(super) fn import(root: &Path) -> anyhow::Result<Option<Preferences>> {
    let opts = Options {
        create_if_missing: false,
        paranoid_checks: true,
        ..rusty_leveldb::in_memory()
    };
    let memory = Path::new("snapshot");
    if !snapshot::copy(root, &opts, memory)? {
        return Ok(None);
    }
    // A damaged third-party database must not take down application startup.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        transfer(&mut DB::open(memory, opts)?).map(Some)
    }))
    .map_err(|_| anyhow::anyhow!("旧配置格式异常"))?
}

#[cfg(test)]
mod tests;
