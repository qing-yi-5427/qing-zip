//! A workspace writes a change relative to its own last successful save.
//! Other processes can use the same profile. Replaying a full stale snapshot
//! would undo unrelated choices or restore another window's cleared history.
use super::*;
use qing_desktop::instance::same_resolved_path;

/// History is an ordered log of user actions, not a list to union. In
/// particular, re-opening the first item is still a new action, even when
/// this instance sees no local change in order.
pub(super) enum Recent {
    Open(String),
    Forget(String),
    Recycled(String),
    Clear,
}

impl Recent {
    // Accommodate a unique case alias of a visible record only at the
    // point of the user's action. Never resolve it again against a later
    // writer's snapshot, or for an already identified recycled archive.
    pub(super) fn forget_visible(visible: &[String], path: &str) -> Self {
        if !visible.iter().any(|s| same_resolved_path(s, path)) {
            let mut aliases = visible.iter().filter(|s| s.eq_ignore_ascii_case(path));
            if let (Some(item), None) = (aliases.next(), aliases.next()) {
                return Self::Forget(item.clone());
            }
        }
        Self::Forget(path.to_owned())
    }

    pub(super) fn apply(&self, p: &mut Preferences) {
        match self {
            Self::Open(path) => p.remember_path(path),
            Self::Forget(path) | Self::Recycled(path) => {
                p.recent.retain(|p| !same_resolved_path(p, path))
            }
            Self::Clear => p.recent.clear(),
        }
    }
}

#[test]
fn recents_keep_distinct_names_and_bind_a_unique_manual_alias_to_the_visible_item() {
    let mut prefs = Preferences::default();
    let upper = r"G:\资料\Book.zip";
    let lower = r"G:\资料\book.zip";
    let spelling = "g:/资料/Book.zip";
    for path in [upper, lower, spelling] {
        Recent::Open(path.to_string()).apply(&mut prefs);
    }
    assert_eq!(prefs.recent, [spelling, lower]);
    Recent::Forget(upper.to_owned()).apply(&mut prefs);
    assert_eq!(prefs.recent, [lower]);
    let manual = Recent::forget_visible(&prefs.recent, upper);
    Recent::Forget(upper.to_owned()).apply(&mut prefs);
    assert_eq!(prefs.recent, [lower]);
    Recent::Open(upper.to_string()).apply(&mut prefs);
    Recent::forget_visible(&prefs.recent, r"g:\资料\BOOK.ZIP").apply(&mut prefs);
    assert_eq!(prefs.recent, [upper, lower]);
    manual.apply(&mut prefs);
    assert_eq!(prefs.recent, [upper]);
    for path in ["G:\\资料\\İ.zip", "G:\\资料\\i\u{307}.zip"] {
        Recent::Open(path.into()).apply(&mut prefs);
    }
    assert_eq!(prefs.recent.len(), 3);
}

// Column order is one choice. A drag changes only a width, even if a
// different workspace reordered or hid that column in the meantime.
fn columns(previous: &Value, next: &Value, disk: &mut Value) -> anyhow::Result<()> {
    if previous == next {
        return Ok(());
    }
    if previous == disk {
        disk.clone_from(next);
        return Ok(());
    }
    // The view normalizes legacy, incomplete and current layouts to one
    // spec per known column. Compare those identities, never row indices.
    let before = qing_model::columns(previous);
    let after = qing_model::columns(next);
    if before == after {
        return Ok(());
    }
    let mut merged = qing_model::columns(disk);
    if before.iter().map(|c| c.id).ne(after.iter().map(|c| c.id)) {
        merged.sort_by_key(|item| after.iter().position(|c| c.id == item.id));
    }
    for item in &mut merged {
        let old = before.iter().find(|c| c.id == item.id);
        let new = after.iter().find(|c| c.id == item.id);
        let Some((old, new)) = old.zip(new) else {
            anyhow::bail!("列设置不完整，请重新打开应用后再试。");
        };
        if old.width != new.width {
            item.width = new.width;
        }
        if old.visible != new.visible {
            item.visible = new.visible;
        }
    }
    *disk = serde_json::to_value(merged)?;
    Ok(())
}

pub(super) fn workspace(
    previous: &Preferences,
    next: &Preferences,
    disk: &mut Preferences,
) -> anyhow::Result<()> {
    // Destructure exhaustively so a new setting requires choosing an owner.
    macro_rules! changed {
        ($($key:ident),+ $(,)?) => {
            let Preferences {
                recent: _, profiles: _, compression_times: _, deep_limits: _, editor: _, columns: _, $($key,)+
            } = next;
            $(if previous.$key != *$key {
                disk.$key.clone_from($key);
            })+
        };
    }
    changed!(
        theme,
        material,
        density,
        overwrite,
        same_folder,
        open_after,
        close_after,
        deep_extract,
        list_style,
        icon_size,
        fit_columns,
        tree,
        status,
        toolbar,
        add_preserve,
        remember,
        reduce_motion,
    );
    columns(&previous.columns, &next.columns, &mut disk.columns)?;

    // Limits can come from either the batch or extraction window. Do not
    // reset a safety limit just because the recovery directory changed.
    macro_rules! limits {
        ($($key:ident),+ $(,)?) => {
            let Limits { dedicated_output: _, $($key,)+ } = &next.deep_limits;
            $(if previous.deep_limits.$key != *$key {
                disk.deep_limits.$key.clone_from($key);
            })+
        };
    }
    limits!(
        depth,
        archives,
        files,
        bytes,
        reserve_bytes,
        recovery_directory
    );
    Ok(())
}
