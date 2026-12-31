use super::*;
use desktop::home_intake::{CompressionSource, Intake, missing_volume};
use std::{path::PathBuf, sync::atomic::AtomicBool};

fn recovery_group(path: &str, kind: Option<CompressionSource>) -> Option<PathBuf> {
    if kind != Some(CompressionSource::File) {
        return None;
    }
    qzip_core::rar_recovery_group(Path::new(path))
}

// Only the separator inserted by this form is a line break. Keep full paths
// in the selected detail and copied diagnostics, outside the one-line subtitle.
fn detail(reason: &str, path: &str) -> String {
    format!("{}\n{}", caption(reason), caption(path))
}

fn diagnostics(rows: &[(String, String)]) -> String {
    rows.iter()
        .flat_map(|(title, detail)| std::iter::once(title.as_str()).chain(detail.lines()))
        .collect::<Vec<_>>()
        .join("\r\n")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Suggestion {
    Browse,
    Protected,
    Pack,
    Deep,
    Skip,
}

impl Suggestion {
    fn label(self) -> &'static str {
        match self {
            Self::Browse | Self::Protected => "打开",
            Self::Pack => "压缩",
            Self::Deep => "深度解压",
            Self::Skip => "跳过",
        }
    }
}

struct Row {
    path: String,
    reason: String,
    suggestion: Suggestion,
    recovery: Option<PathBuf>,
}

impl Row {
    fn review(path: String, reason: String, source: Option<CompressionSource>) -> Self {
        let recovery = recovery_group(&path, source);
        let suggestion = match source {
            Some(_) => Suggestion::Pack,
            // Use the engine's diagnostic parser. A file name, an echoed
            // prompt or a missing volume is not a request for a credential.
            None if !missing_volume(&reason)
                && qzip_core::engine_password::password_error(&reason) =>
            {
                Suggestion::Protected
            }
            None => Suggestion::Skip,
        };
        let reason = if recovery.is_some() {
            "RAR 恢复卷。选择打开可核对同组分卷并恢复副本。".into()
        } else if suggestion == Suggestion::Protected {
            "需要密码，继续后可输入。".into()
        } else {
            reason
        };
        Self {
            path,
            reason,
            suggestion,
            recovery,
        }
    }
}

// Only a single protected archive can go straight to the normal open flow.
// In a mixed batch the user must still be able to skip it or change the action.
fn open_directly(rows: &[Row]) -> bool {
    match rows {
        [] => false,
        [row] => match row.suggestion {
            Suggestion::Protected | Suggestion::Browse => true,
            // A real failed job provides the missing-volume review and retry.
            Suggestion::Skip => missing_volume(&row.reason),
            _ => false,
        },
        _ => rows.iter().all(|row| row.suggestion == Suggestion::Browse),
    }
}

enum IntakePlan {
    Ready(String, Box<Loaded>),
    Group(Vec<Row>),
}
fn inspect(
    paths: Vec<String>,
    stop: &AtomicBool,
    allow_direct: bool,
) -> Result<IntakePlan, String> {
    let mut rows = vec![];
    let single = allow_direct && paths.len() == 1;
    for path in paths {
        if stop.load(Ordering::Acquire) {
            return Err("已停止检查。".into());
        }
        let row = match desktop::home_intake::inspect_home_archive(path)? {
            Intake::Browse {
                path,
                entries,
                details,
                archive_revision,
                legacy_names,
                multi_volume,
            } => {
                if single {
                    let listing = desktop::jobs::ArchiveListing {
                        entries: Arc::new(entries),
                        details,
                        // Home intake returned a listing with no credential.
                        // Individual members can still be encrypted.
                        header_encrypted: Some(false),
                        multi_volume,
                        archive_revision: (!archive_revision.is_empty())
                            .then_some(archive_revision),
                        matched_password_id: None,
                        legacy_names,
                    };
                    return Ok(IntakePlan::Ready(path, Box::new(Loaded::new(listing))));
                }
                Row {
                    path,
                    reason: "可浏览压缩包".into(),
                    suggestion: Suggestion::Browse,
                    recovery: None,
                }
            }
            Intake::Deep { path } => Row {
                path,
                reason: "检测到分卷、嵌套或内含归档".into(),
                suggestion: Suggestion::Deep,
                recovery: None,
            },
            Intake::Review {
                path,
                reason,
                compression_source,
            } => Row::review(path, reason, compression_source),
        };
        rows.push(row);
    }
    // The intake service has already resolved ordinary sources. Preserve
    // distinct spellings while keeping only the first copy of a repeated row.
    let mut seen = std::collections::HashSet::new();
    rows.retain(|row| seen.insert(PathBuf::from(&row.path)));
    Ok(IntakePlan::Group(rows))
}

// A single recovery sheet is only meaningful for regular files in one
// family. A folder with a matching suffix is just a compression source.
#[derive(Debug, PartialEq)]
enum Recovery {
    Ordinary,
    Single,
    Mixed,
}

fn recovery_choice(rows: &[Row]) -> Recovery {
    let mut groups = rows.iter().filter_map(|r| r.recovery.as_ref());
    let Some(first) = groups.next() else {
        return Recovery::Ordinary;
    };
    if groups.any(|group| group != first) {
        Recovery::Mixed
    } else if rows.iter().all(|r| r.recovery.is_some()) {
        Recovery::Single
    } else {
        Recovery::Ordinary
    }
}

impl Form {
    pub(super) fn intake_review(&self) -> bool {
        matches!(self.kind, FormType::Intake) && !self.rows.is_empty()
    }

    // Sources have been resolved by the intake service. Preserve the first
    // occurrence, including any action already chosen for that row.
    fn append_intake(&mut self, rows: Vec<Row>) -> usize {
        let mut seen: std::collections::HashSet<_> =
            self.sources.iter().map(PathBuf::from).collect();
        let previous = self.sources.len();
        for row in rows {
            if seen.insert(PathBuf::from(&row.path)) {
                let action = row.suggestion.label();
                self.rows.push((
                    format!("{action}    {}", caption(leaf(&row.path))),
                    detail(&row.reason, &row.path),
                ));
                self.aliases.push(action.to_owned());
                self.sources.push(row.path);
            }
        }
        self.sources.len() - previous
    }
}

impl Work {
    pub(in crate::app) fn queued_recovery(
        &mut self,
        path: String,
        family: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mixed = self.pending.offer_recovery(family);
        self.repair_sheet("rar", path, w, cx);
        if mixed && let Some(form) = &mut self.form {
            form.warn("还选中了其他组的恢复卷。这里只处理当前组，关闭后会依次核对其余组。");
        }
    }

    pub(crate) fn intake(&mut self, paths: Vec<String>, w: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        // The review stays underneath a cancellable child sheet. Esc discards
        // only this delivery. A single new archive must not bypass review.
        let review = self
            .form
            .as_ref()
            .filter(|f| f.intake_review())
            .map(|f| f.id);
        let title = if review.is_some() {
            "正在识别追加的文件"
        } else {
            "正在识别文件"
        };
        let mut f = self.form(FormType::Intake, title, "");
        f.text(format!("检查 {} 个来源…", paths.len()));
        let stop = Arc::new(AtomicBool::new(false));
        f.cancel_task = Some(stop.clone());
        self.show(f, w, cx);
        self.dialog_task(
            w,
            cx,
            move || inspect(paths, &stop, review.is_none()),
            move |v, plan, w, cx| {
                if let Some(id) = review {
                    v.dismiss(w, cx);
                    if let Some(parent) = v.form.as_mut().filter(|f| f.id == id && f.intake_review())
                        && let IntakePlan::Group(rows) = plan
                    {
                        let count = parent.append_intake(rows);
                        if count == 0 {
                            v.announce_form("这些来源已在清单中，未重复添加。", cx);
                        } else {
                            v.announce_form("新来源已追加到清单末尾，请核对处理方式。", cx);
                        }
                    }
                    return;
                }
                v.done(w, cx);
                match plan {
                    IntakePlan::Ready(path, loaded) => {
                        v.loaded(path, Default::default(), loaded, w, cx)
                    }
                    IntakePlan::Group(rows) => {
                        let sources: Vec<_> = rows.iter().map(|r| r.path.clone()).collect();
                        let recovery = recovery_choice(&rows);
                        if recovery == Recovery::Single {
                            v.repair_sheet("rar", sources[0].clone(), w, cx);
                            return;
                        }
                        if recovery != Recovery::Mixed && rows.iter().all(|r| r.suggestion == Suggestion::Pack) {
                            v.show_create(sources, w, cx);
                            return;
                        }
                        if open_directly(&rows) {
                            v.enqueue(sources, w, cx);
                            return;
                        }
                        let mut f = v.form(FormType::Intake, "选择处理方式", "继续");
                        f.width = 656.;
                        if recovery == Recovery::Mixed {
                            f.warn("恢复卷来自不同组，不能合并恢复。选择尝试打开可按组核对，也可直接压缩这些文件。");
                        }
                        f.note("可继续拖入文件。重复来源保留原来的处理方式。");
                        f.append_intake(rows);
                        f.add(Part::Table(RowText::Report));
                        f.selected = Some(0);
                        f.shortcuts([
                            (Action::Dialog("intake-skip"), "跳过", ""),
                            (Action::Dialog("intake-open"), "尝试打开", "open"),
                            (Action::Dialog("intake-pack"), "压缩", "create"),
                            (Action::Dialog("intake-deep"), "深度解压", "extract"),
                        ]);
                        f.shortcuts([
                            (Action::Dialog("pack-drop"), "全部一起压缩", "archive"),
                            (Action::Dialog("paste"), "粘贴文件", "paste"),
                            (Action::Dialog("copy-intake"), "复制诊断", "copy"),
                        ]);
                        v.show(f, w, cx);
                    }
                }
            },
        );
    }
    pub(crate) fn drop_on_archive(
        &mut self,
        paths: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut f = self.form(FormType::Intake, format!("处理 {} 个来源", paths.len()), "");
        f.sources = paths;
        f.button(Action::Dialog("open-drop"), "智能识别并打开", "open");
        if let Some(tab) = self.tab().filter(|t| t.editable()) {
            f.button(
                Action::Dialog("add-drop"),
                format!("添加到 {}", caption(&tab.name)),
                "plus",
            );
        }
        f.button(Action::Dialog("pack-drop"), "创建新的压缩包", "create");
        self.show(f, w, cx);
    }
    pub(crate) fn intake_action(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_mut().ok_or("未选择来源。")?;
        match key {
            "copy-intake" => {
                clipboard::write_text(diagnostics(&f.rows), self.hwnd, cx)?;
                self.announce_form("已复制诊断", cx);
            }
            "intake-skip" | "intake-open" | "intake-pack" | "intake-deep" => {
                let i = f.index()?;
                let mode = match key {
                    "intake-skip" => "跳过",
                    "intake-open" => "打开",
                    "intake-deep" => "深度解压",
                    _ => "压缩",
                };
                f.aliases[i] = mode.into();
                f.rows[i].0 = format!("{mode}    {}", caption(leaf(&f.sources[i])));
            }
            _ => {
                let reviewed = !f.rows.is_empty();
                let paths = std::mem::take(&mut f.sources);
                self.done(w, cx);
                match key {
                    "open-drop" => self.intake(paths, w, cx),
                    "pack-drop" if reviewed => self.show_create(paths, w, cx),
                    "pack-drop" => self.dropped_sources(paths, false, w, cx)?,
                    "add-drop" => self.dropped_sources(paths, true, w, cx)?,
                    _ => return Err("未知来源操作。".into()),
                }
            }
        }
        Ok(())
    }
    pub(super) fn accept_intake(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().unwrap();
        let mut open = vec![];
        let mut deep = vec![];
        let mut pack = vec![];
        for (file, mode) in f.sources.iter().zip(&f.aliases) {
            match mode.as_str() {
                "打开" => open.push(file.clone()),
                "深度解压" => deep.push(file.clone()),
                "压缩" => pack.push(file.clone()),
                _ => {}
            }
        }
        if !deep.is_empty() {
            qing_zip::batch::window::open_deep(deep, self.t, &self.prefs, cx)
                .map_err(|e| e.to_string())?;
        }
        self.done(w, cx);
        if !pack.is_empty() {
            self.show_create(pack, w, cx);
        }
        self.enqueue(open, w, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompressionSource, Recovery, Row, Suggestion, missing_volume, open_directly,
        recovery_choice, recovery_group,
    };

    #[test]
    fn subtitles_hide_paths_but_selected_details_and_diagnostics_keep_them() {
        let detail = super::detail("可浏览压缩包", r"C:\资料\手册.zip");
        assert_eq!(super::RowText::Report.subtitle(&detail), "可浏览压缩包");
        assert_eq!(detail, "可浏览压缩包\nC:\\资料\\手册.zip");
        let second = super::detail("普通\n文件", r"C:\资料\说明.txt");
        assert_eq!(super::RowText::Report.subtitle(&second), "普通�文件");
        let rows = [
            ("打开    手册.zip".into(), detail),
            ("压缩    说明.txt".into(), second),
        ];
        assert_eq!(
            super::diagnostics(&rows),
            "打开    手册.zip\r\n可浏览压缩包\r\nC:\\资料\\手册.zip\r\n压缩    说明.txt\r\n普通�文件\r\nC:\\资料\\说明.txt"
        );
    }

    fn row(path: &str) -> Row {
        Row {
            path: path.into(),
            reason: String::new(),
            suggestion: Suggestion::Pack,
            recovery: recovery_group(path, Some(CompressionSource::File)),
        }
    }

    #[test]
    fn appending_keeps_the_selected_row_and_its_explicit_action() {
        use crate::app::forms::{Form, FormType, Palette, Scheme, WindowAppearance};
        let theme = Palette::resolve(Scheme::Light, WindowAppearance::Light);
        let mut f = Form::new(1, None, theme, FormType::Intake, "选择处理方式", "继续");
        assert!(!f.intake_review());
        let first = r"C:\图片\封面.png";
        let second = r"C:\资料\清单.txt";
        assert_eq!(f.append_intake(vec![row(first), row(second)]), 2);
        assert!(f.intake_review());
        f.selected = Some(1);
        f.aliases[1] = "跳过".into();
        f.rows[1].0 = "跳过    清单.txt".into();
        let old = f.rows.clone();
        let third = r"C:\图片\清单.txt";
        assert_eq!(
            f.append_intake(vec![row(second), row(third), row(first), row(third)]),
            1
        );
        assert_eq!(f.append_intake(vec![row(first)]), 0);
        assert_eq!(f.rows[..2], old);
        assert_eq!(f.sources, [first, second, third]);
        assert_eq!(f.aliases, ["压缩", "跳过", "压缩"]);
        assert_eq!(f.index(), Ok(1));
    }

    #[test]
    fn only_regular_recovery_parts_in_one_directory_and_family_open_one_sheet() {
        let first = r"C:\中文 路径\Book.part01.rev";
        let same = r"C:\中文 路径\book.PART02.REV";
        let old = r"C:\中文 路径\book.part2_1_1.rev";
        assert_eq!(
            recovery_choice(&[row(first), row(same), row(old)]),
            Recovery::Single
        );
        for other in [
            r"C:\中文 路径\other.part01.rev",
            r"D:\中文 路径\Book.part01.rev",
        ] {
            assert_eq!(recovery_choice(&[row(first), row(other)]), Recovery::Mixed);
        }
        assert_eq!(
            recovery_choice(&[row(first), row("plain.txt")]),
            Recovery::Ordinary
        );
        for file in [
            "wrong.rev",
            "part123.rev",
            "a.part0.rev",
            "a.part1_1_2.rev",
            "a.part1.rar",
        ] {
            assert!(row(file).recovery.is_none());
        }
        assert!(recovery_group(first, None).is_none());
        assert!(recovery_group(first, Some(CompressionSource::Directory)).is_none());
    }

    #[test]
    fn header_encryption_offers_open_without_overriding_batch_choices() {
        let protected = || {
            Row::review(
                "清单.7z".into(),
                "password required for encrypted archive".into(),
                None,
            )
        };
        let plain = || Row {
            suggestion: Suggestion::Browse,
            ..row("手册.zip")
        };
        assert_eq!(protected().suggestion.label(), "打开");
        assert!(open_directly(&[protected()]));
        assert!(open_directly(&[plain(), plain()]));
        assert!(!open_directly(&[plain(), protected()]));
        assert!(!open_directly(&[protected(), protected()]));
        assert!(!open_directly(&[protected(), row("文件.txt")]));
        assert!(!open_directly(&[]));
    }

    #[test]
    fn skip_bad_archives_but_send_missing_parts_to_the_normal_retry_flow() {
        let file = "wrong password.7z";
        for reason in [
            "unsupported archive",
            "cannot read wrong password.7z",
            "archive engine failed (2): Enter password (will not be echoed):\nCRC failed",
        ] {
            let bad = Row::review(file.into(), reason.into(), None);
            assert_eq!(bad.suggestion, Suggestion::Skip);
            assert!(!open_directly(&[bad]));
        }
        let missing = Row::review(
            file.into(),
            "missing archive volume: wrong password.002".into(),
            None,
        );
        assert_eq!(missing.suggestion, Suggestion::Skip);
        assert!(open_directly(&[missing]));
        let ordinary = Row::review(
            file.into(),
            "password required".into(),
            Some(CompressionSource::File),
        );
        assert_eq!(ordinary.suggestion, Suggestion::Pack);
    }

    #[test]
    fn automatic_volume_review_is_limited_to_a_missing_member() {
        for reason in [
            "missing archive volume: a.part02.rar",
            "archive volumes may be incomplete after: a.002",
            "RAR archive is missing a required volume",
        ] {
            assert!(missing_volume(reason));
        }
        assert!(!missing_volume("unsupported archive"));
        assert!(!missing_volume(
            "the file name contains missing archive volume: a.part02.rar"
        ));
    }
}
