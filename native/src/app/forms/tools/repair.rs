//! ZIP repair starts a new operation. Carry only the source interpretation
//! reviewed by the user. A password, selection, overwrite choice or recycle
//! permission cannot cross this boundary.
use super::*;
use windows::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};

mod inner;

struct RepairSource {
    path: String,
    codepage: Option<u32>,
    revision: Option<String>,
    destination: Option<String>,
    member: Option<inner::Member>,
}

fn reviewed_revision(prior: &str, current: Option<&str>) -> Result<Option<String>, String> {
    if prior.is_empty() {
        return Ok(current.map(str::to_owned));
    }
    if current.is_some_and(|now| prior != now) {
        return Err(qzip_core::engine::ReviewedInput::STALE.into());
    }
    Ok(Some(prior.into()))
}

fn filename_page(selected: &str, other: &str) -> Result<Option<u32>, String> {
    if selected == "auto" {
        return Ok(None);
    }
    let code = if selected == "custom" {
        other.trim()
    } else {
        selected
    };
    let cp = code
        .parse::<u32>()
        .ok()
        .filter(|cp| (4..=65535).contains(cp))
        .ok_or("请填写有效的 Windows 文件名代码页，如 936。")?;
    // Same strict conversion flag as the repair service. Do not let an
    // unknown page cause every untagged name to be reported as corrupt.
    if unsafe { MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, b"A", None) } <= 0 {
        return Err("此系统不支持用该代码页严格转换文件名。".into());
    }
    Ok(Some(cp))
}

impl Form {
    fn repair_names(
        &mut self,
        path: &str,
        cp: Option<u32>,
        revision: Option<String>,
        cx: &mut App,
    ) {
        if !path.is_empty() {
            self.values.insert("repair-source", path.to_owned());
            if let Some(value) = revision {
                self.values.insert("repair-revision", value);
            }
        }
        let mut pages = maintenance::name_encodings("ZIP 默认值（CP437）");
        let selected = cp.map_or_else(|| "auto".to_string(), |n| n.to_string());
        let known = pages.iter().any(|(value, _)| value == &selected);
        pages.push(("custom".into(), "其他代码页…".into()));
        self.choice(
            "repair-codepage",
            "未标记的文件名",
            pages,
            if known { selected.as_str() } else { "custom" },
        );
        self.field(
            "repair-custom",
            "代码页编号",
            if known { "" } else { &selected },
            "输入 Windows 代码页编号",
            None,
            cx,
        );
    }

    pub(super) fn reset_repair_source(&mut self, cx: &mut App) {
        self.values.remove("repair-source");
        self.values.remove("repair-revision");
        self.set("repair-codepage", "auto", cx);
        self.set("repair-custom", "", cx);
    }
}

impl Work {
    fn recovery_source_tab(&self, path: &str) -> Option<&Tab> {
        self.tabs
            .iter()
            .find(|tab| instance::same_resolved_path(&tab.path, path))
    }

    pub(super) fn review_recovery_input(
        &self,
        key: Key,
        form: &Form,
        r: &mut Request,
        cx: &App,
    ) -> Result<(), String> {
        let tab = self.recovery_source_tab(&r.path);
        if let Some(tab) = tab {
            if tab.numbered() {
                return Err("归档含重名条目，请先编号解压并核对文件。".into());
            }
            if tab.nested.is_some() || tab.pending || tab.stale {
                return Err("请先另存内层归档，或刷新已变化的压缩包。".into());
            }
            if key == "repair" && tab.data.listing.multi_volume {
                return Err("修复 ZIP 仅支持单卷归档。".into());
            }
        }
        if key == "rar" {
            r.options.codepage = tab.and_then(|tab| tab.codepage);
            return Ok(());
        }
        let source = form.get("repair-source");
        if !source.is_empty() && !instance::same_resolved_path(&recovery_path(source)?, &r.path) {
            return Err("来源已更换，请重新选择文件并核对编码。".into());
        }
        r.options.codepage = filename_page(
            form.get("repair-codepage"),
            &form.value("repair-custom", cx),
        )?;
        let prior = form.get("repair-revision");
        let current = tab.and_then(|tab| tab.data.listing.archive_revision.as_deref());
        r.options.reviewed_archive = reviewed_revision(prior, current)?;
        Ok(())
    }

    pub(in crate::app::forms) fn repair_from_job(
        &mut self,
        key: Key,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let job = self.job(id).ok_or("任务已清除。")?;
        let draft = job.retry.as_ref().map(|(ticket, _)| &ticket.request);
        match job.recovery_source {
            jobs::RecoverySource::InnerZip { session, .. } if key == "repair" => {
                let prior = draft.ok_or("内层归档会话已结束。")?;
                let tab = self
                    .tabs
                    .iter()
                    .find(|t| {
                        t.path == prior.path && t.nested.as_ref().is_some_and(|n| n.0 == session)
                    })
                    .ok_or("请重新打开内层压缩包。")?;
                let seed = inner::source(tab, Some(prior))?;
                self.done(w, cx);
                self.open_repair("repair-inner", seed, w, cx);
                return Ok(());
            }
            jobs::RecoverySource::Archive => {}
            _ => return Err("请先另存内层归档或核对重名条目。".into()),
        }
        let seed = RepairSource {
            member: None,
            path: job.path.clone(),
            codepage: draft.and_then(|r| r.options.codepage),
            revision: draft.and_then(|r| r.options.reviewed_archive.clone()),
            destination: draft
                .filter(|r| matches!(r.operation.as_str(), "repair" | "repair-rar"))
                .map(|r| r.dest.clone()),
        };
        self.done(w, cx);
        self.open_repair(key, seed, w, cx);
        Ok(())
    }

    pub(in crate::app::forms) fn repair_sheet(
        &mut self,
        key: Key,
        path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.recovery_source_tab(&path);
        let seed = RepairSource {
            member: None,
            path,
            codepage: tab.and_then(|t| t.codepage),
            revision: tab.and_then(|t| t.data.listing.archive_revision.clone()),
            destination: None,
        };
        self.open_repair(key, seed, w, cx);
    }

    fn open_repair(
        &mut self,
        key: Key,
        seed: RepairSource,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let RepairSource {
            member,
            path,
            codepage,
            revision,
            destination,
        } = seed;
        let rar = key == "rar";
        let mut f = self.form(
            FormType::Tool(key),
            if rar {
                "使用 RAR 恢复记录或恢复卷"
            } else {
                "修复 ZIP 或 ZIPX"
            },
            "开始恢复",
        );
        f.width = 610.;
        let dest = if let Some(member) = member {
            f.tab = Some(member.tab);
            f.pair("内层归档", caption(&member.display));
            member.suggestion
        } else {
            f.field(
                "path",
                if rar {
                    "RAR 或 REV"
                } else {
                    "损坏的压缩包"
                },
                &path,
                "选择原文件",
                Some(Picker::File),
                cx,
            );
            suggested(&path, key)
        };
        f.values.insert("suggestion", dest.clone());
        f.field(
            "dest",
            if rar {
                "全新目录"
            } else {
                "修复后保存为"
            },
            dest,
            "选择保存位置",
            Some(if rar {
                Picker::NewParent
            } else {
                Picker::Repair
            }),
            cx,
        );
        if let Some(value) = destination {
            f.set("dest", value, cx);
        }
        if !rar {
            f.repair_names(&path, codepage, revision, cx);
        }
        f.password(String::new(), false, cx);
        f.note(if rar {
            "恢复卷和原有分卷应放在同一文件夹。将结果写入新目录，保留全部来源。"
        } else if key == "repair-inner" {
            "修复结果另存为新文件，不改动外层包。内容可能未加密，请核对保存位置。"
        } else {
            "只把能确认内容的条目写入新归档，恢复过程中不会修改原件。"
        });
        f.focus = Some(if path.is_empty() { "path" } else { "dest" });
        self.show(f, w, cx);
        if rar {
            self.vacant_folder(cx);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{filename_page, reviewed_revision};

    #[test]
    fn a_review_survives_tab_closure_and_never_switches_to_another_version() {
        assert_eq!(reviewed_revision("", None), Ok(None));
        assert_eq!(reviewed_revision("", Some("A")), Ok(Some("A".into())));
        assert_eq!(reviewed_revision("A", Some("A")), Ok(Some("A".into())));
        assert_eq!(reviewed_revision("A", None), Ok(Some("A".into())));
        assert!(reviewed_revision("A", Some("B")).is_err());
    }

    #[test]
    fn default_and_named_choices_ignore_hidden_custom_text() {
        assert_eq!(filename_page("auto", "950"), Ok(None));
        for page in [437, 65001, 936, 950, 949, 932, 866] {
            assert_eq!(filename_page(&page.to_string(), "invalid"), Ok(Some(page)));
        }
        assert_eq!(filename_page("custom", " 1251 "), Ok(Some(1251)));
    }

    #[test]
    fn neither_implicit_nor_unsupported_pages_can_hide_name_errors() {
        for invalid in ["", "0", "1", "2", "3", "65000", "65536", "936a", "CP950"] {
            assert!(filename_page("custom", invalid).is_err(), "{invalid}");
        }
    }
}
