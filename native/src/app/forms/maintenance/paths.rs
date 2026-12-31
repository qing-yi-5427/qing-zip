//! Copy labels as text, separately from a verified file-list export.
//! Never join a member onto a private extraction or nested working path.
use super::*;

fn path_lines<'a>(
    archive: Option<&str>,
    members: impl IntoIterator<Item = Option<&'a str>>,
) -> Result<String, String> {
    const MISSING: &str = "路径已变化，请重新选择。";
    const INVALID: &str = "路径含有换行或空字符，无法按行复制。";
    if archive.is_some_and(|p| p.contains(['\r', '\n', '\0'])) {
        return Err(INVALID.into());
    }
    let mut out = String::new();
    for name in members {
        let name = name.filter(|s| !s.is_empty()).ok_or(MISSING)?;
        if name.contains(['\r', '\n', '\0']) {
            return Err(INVALID.into());
        }
        let extra = name
            .len()
            .saturating_add(archive.map_or(0, str::len))
            .saturating_add(5);
        out.try_reserve(extra)
            .map_err(|_| "路径内容过大，请分批复制。")?;
        if !out.is_empty() {
            out.push_str("\r\n");
        }
        if let Some(archive) = archive {
            out.push_str(archive);
            out.push_str(" / ");
        }
        out.push_str(name);
    }
    if out.is_empty() {
        return archive
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| MISSING.into());
    }
    Ok(out)
}

impl Work {
    pub(super) fn copy_archive_paths(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        let source = tab.browser();
        let archive_only = action == Action::CopyArchivePath
            || (action == Action::CopyPath && source.selection_len() == 0);
        if tab.pending && action != Action::CopyArchivePath {
            return Err("目录正在更新，请稍后再复制路径。".into());
        }
        if !archive_only {
            source.check_paths()?;
            if source.selection_len() == 0 {
                return Err("请选择要复制路径的项目。".into());
            }
        }
        let prefix = if action == Action::CopyMemberPath {
            None
        } else {
            Some(tab.archive_location()?.display)
        };
        let success = if archive_only {
            "已复制压缩包路径"
        } else if prefix.is_some() {
            "已复制完整路径"
        } else {
            "已复制包内路径"
        };
        let owner = tab.target();
        let source = (!archive_only).then(|| source.clone());
        let generation = clipboard::reserve(self.hwnd, cx)?;
        self.background(
            w,
            cx,
            move || {
                let names = source
                    .iter()
                    .flat_map(|b| b.selected_indices().map(move |i| b.row(i).map(|r| r.name)));
                Ok(path_lines(prefix.as_deref(), names)
                    .and_then(|text| generation.prepare_text(text)))
            },
            move |v, prepared, _, cx| {
                if !generation.current(cx) {
                    return;
                }
                if !owner.current(v) {
                    v.announce("选区已改变，未复制路径。", cx);
                    return;
                }
                match prepared.and_then(|t| t.publish(v.hwnd, cx)) {
                    Ok(()) => v.announce(success, cx),
                    Err(error) => v.error(error, cx),
                }
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::path_lines;

    #[test]
    fn paths_distinguish_archive_member_and_full_nested_labels() {
        let archive = r"C:\资料\相册.zip";
        assert_eq!(path_lines(Some(archive), []).unwrap(), archive);
        let members = [Some("a/readme.txt"), Some("目录/")];
        assert_eq!(path_lines(None, members).unwrap(), "a/readme.txt\r\n目录/");
        let full = format!("{archive} › b/内层.7z");
        assert_eq!(
            path_lines(Some(&full), members).unwrap(),
            format!("{full} / a/readme.txt\r\n{full} / 目录/")
        );
    }

    #[test]
    fn missing_or_multiline_names_never_produce_partial_text() {
        assert!(path_lines(None, []).is_err());
        assert!(path_lines(Some("a.zip"), [Some("ok.txt"), None]).is_err());
        for bad in ["", "\n", "one\rtwo", "a\0b"] {
            assert!(path_lines(Some("a.zip"), [Some("ok"), Some(bad)]).is_err());
        }
        assert!(path_lines(Some("a.zip › b\nc"), []).is_err());
    }
}
