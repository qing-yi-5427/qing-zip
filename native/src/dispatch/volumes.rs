//! Rebuild the review for a newly supplied set of volumes. Paths come
//! exclusively from user input and the original file name.
use super::{Control, Output, Ticket, execute};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

pub fn first_file(name: &str) -> String {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return name.into();
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if ext.len() >= 3 && digits(ext) {
        let width = if ext.starts_with('0') { ext.len() } else { 3 };
        return format!("{stem}.{:0width$}", 1);
    }
    let lower = ext.to_ascii_lowercase();
    if lower.len() == 3 && lower.starts_with('z') && digits(&lower[1..]) {
        return format!("{stem}.zip");
    }
    if lower.len() == 3 && lower.starts_with('r') && digits(&lower[1..]) {
        return format!("{stem}.rar");
    }
    if lower == "rar"
        && let Some(i) = stem.to_ascii_lowercase().rfind(".part")
    {
        let suffix = &stem[i + 5..];
        if digits(suffix) {
            let width = if suffix.starts_with('0') {
                suffix.len()
            } else {
                1
            };
            return format!("{}{:0width$}.{ext}", &stem[..i + 5], 1);
        }
    }
    name.to_owned()
}

fn ensure_selected(selected: &[String], browser: &qing_model::Browser) -> Result<(), String> {
    browser.check_paths()?;
    let mut missing = selected
        .iter()
        .map(|s| s.replace('\\', "/"))
        .collect::<HashSet<_>>();
    if missing.is_empty() {
        return Ok(());
    }
    if missing.contains("") || missing.contains("/") {
        return Err("原选择已失效，请重新选择文件。".into());
    }
    // The model includes a trailing slash for every directory, including
    // entries whose raw name has none. A selected file must never match a
    // new subtree with the same stem, even when that directory is implicit.
    for (path, _) in browser.archive_members() {
        missing.remove(path);
        for (end, _) in path.match_indices('/') {
            missing.remove(&path[..=end]);
        }
        if missing.is_empty() {
            return Ok(());
        }
    }
    Err("新分卷中找不到部分选中项。请重新打开压缩包核对。".into())
}

/// Supplying a new set of volumes can never extend replacement consent.
pub fn retry_policy(ticket: &Ticket) -> &'static str {
    match ticket.request.options.overwrite.as_str() {
        "skip" if !ticket.request.require_new_folder => "skip",
        "rename" if !ticket.request.require_new_folder => "rename",
        _ => "error",
    }
}

fn bind_revision(ticket: &mut Ticket, revision: String) {
    let policy = retry_policy(ticket);
    let options = &mut ticket.request.options;
    options.overwrite = policy.into();
    options.reviewed_archive = Some(revision);
    options.reviewed_conflicts = None;
    options.verified_replacements = None;
    options.publication_conflicts = None;
    ticket.recycle = false;
    ticket.remember = false;
}

pub fn review(mut ticket: Ticket, stop: Arc<AtomicBool>) -> Result<(Ticket, String), String> {
    let req = &mut ticket.request;
    req.path = qing_desktop::instance::canonical_archive_path(std::mem::take(&mut req.path))?;
    let inspect = Ticket::listing(
        &req.path,
        req.options.password.clone(),
        req.options.codepage,
        false,
    );
    let ctl = Control {
        cancel: stop,
        ..Default::default()
    };
    let (send, _receive) = async_channel::bounded(1);
    let Output::Directory(data) =
        execute(inspect, &ctl, &send, None).map_err(|failure| failure.message)?
    else {
        return Err("未取得分卷目录。".into());
    };
    if ctl.cancelling() {
        return Err("已取消检查。".into());
    }
    let revision = data
        .listing
        .archive_revision
        .filter(|s| !s.is_empty())
        .ok_or("无法确认分卷版本。")?;
    if !req.options.selected.is_empty() {
        ensure_selected(&req.options.selected, &data.browser)?;
    } else if req.require_selection {
        return Err("原选择已失效，请重新选择文件。".into());
    }
    let relative = qzip_core::operations::projected_listing_output(
        &req.path,
        &data.listing.entries,
        req.options.selected.clone(),
        req.smart,
    )?;
    let target = Path::new(&req.dest).join(relative);
    bind_revision(&mut ticket, revision);
    Ok((ticket, target.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use qing_model::{Browser, Entry};

    fn listing(entries: &[(&str, bool)]) -> Browser {
        Browser::new(Arc::new(
            entries
                .iter()
                .map(|&(name, is_dir)| Entry {
                    name: name.into(),
                    size: 0,
                    packed_size: 0,
                    size_known: true,
                    is_dir,
                    crc: String::new(),
                    encrypted: false,
                    modified: String::new(),
                    created: String::new(),
                    accessed: String::new(),
                    method: String::new(),
                    comment: String::new(),
                    attributes: String::new(),
                })
                .collect(),
        ))
    }

    #[test]
    fn new_volumes_keep_only_non_destructive_collision_choices() {
        for (old, expected) in [
            ("error", "error"),
            ("skip", "skip"),
            ("rename", "rename"),
            ("overwrite", "error"),
            ("", "error"),
            ("unknown", "error"),
        ] {
            let mut ticket = Ticket {
                request: super::super::request("extract", "样本.7z.001"),
                recycle: true,
                remember: true,
                ..Default::default()
            };
            ticket.request.dest = r"C:\新目录".into();
            ticket.request.require_selection = true;
            let options = &mut ticket.request.options;
            options.overwrite = old.into();
            options.selected = vec!["报告.txt".into()];
            options.codepage = Some(936);
            options.reviewed_archive = Some("old".into());
            options.reviewed_conflicts = Some("old".into());
            options.verified_replacements = Some(Arc::default());
            options.publication_conflicts = Some("old".into());
            bind_revision(&mut ticket, "fresh".into());
            let options = &ticket.request.options;
            assert_eq!(options.overwrite, expected);
            assert_eq!(options.reviewed_archive.as_deref(), Some("fresh"));
            assert!(options.reviewed_conflicts.is_none());
            assert!(options.verified_replacements.is_none());
            assert!(options.publication_conflicts.is_none());
            assert!(!ticket.recycle && !ticket.remember);
            assert_eq!(ticket.request.dest, r"C:\新目录");
            assert!(ticket.request.require_selection);
            assert_eq!(options.selected, ["报告.txt"]);
            assert_eq!(options.codepage, Some(936));
            ticket.request.require_new_folder = true;
            assert_eq!(retry_policy(&ticket), "error");
        }
    }

    #[test]
    fn derives_first_path_from_own_name_and_preserves_width() {
        for (name, first) in [
            ("你好.7z.004", "你好.7z.001"),
            ("data.zip.00012", "data.zip.00001"),
            ("data.part42.rar", "data.part1.rar"),
            ("part03.rar", "part03.rar"),
            ("a.PART03.RAR", "a.PART01.RAR"),
            ("b.r22", "b.rar"),
            ("x.z02", "x.zip"),
            ("plain.bin", "plain.bin"),
        ] {
            assert_eq!(first_file(name), first);
        }
    }
    #[test]
    fn exact_members_and_implied_folders_must_still_exist() {
        let browser = listing(&[(r"目录\a", false), ("b", false), ("./空目录", true)]);
        let selected = ["b".into(), "空目录/".into(), "目录/".into()];
        assert!(ensure_selected(&selected, &browser).is_ok());
        assert_eq!(selected, ["b", "空目录/", "目录/"]);
        assert!(ensure_selected(&["目录/a".into(), "b".into()], &browser).is_ok());
        assert!(ensure_selected(&["目/".into()], &browser).is_err());
        assert!(ensure_selected(&["B".into()], &browser).is_err());
        assert!(ensure_selected(&[String::new()], &browser).is_err());
        assert!(ensure_selected(&["b".into(), "missing".into()], &browser).is_err());
    }

    #[test]
    fn replacement_volumes_cannot_change_a_selected_file_into_a_folder_or_back() {
        for browser in [
            listing(&[("a/b", false)]),
            listing(&[("a", true)]),
            listing(&[("a/", true), ("a/b", false)]),
        ] {
            assert!(ensure_selected(&["a".into()], &browser).is_err());
            assert!(ensure_selected(&["a/".into()], &browser).is_ok());
        }
        let file = listing(&[("a", false)]);
        assert!(ensure_selected(&["a/".into()], &file).is_err());
        assert!(ensure_selected(&["a".into()], &file).is_ok());
    }
}
