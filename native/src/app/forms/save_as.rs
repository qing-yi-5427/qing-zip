//! The choice of source fixes the checks required at publication. An open
//! archive, a live working file and a retained recovery record are distinct.
use super::*;
use qzip_core::engine::{JobControl, ReviewedInput};

mod target;
mod working;

const STALE: &str = "压缩包已变化，请刷新后重新确认。";
const SPLIT: &str = "分卷压缩包不能单独另存一卷。";

#[derive(Clone)]
pub(in crate::app) enum CopySource {
    Archive {
        path: String,
        revision: String,
    },
    Session {
        id: u64,
        path: String,
        revision: String,
    },
    Retained {
        selection: String,
    },
}

impl CopySource {
    fn publish(
        self,
        dest: String,
        password: Option<String>,
    ) -> Result<desktop::edit_copies::RetainedSave, String> {
        let path = match self {
            Self::Archive { path, revision } => {
                // Hold the reviewed family until the engine has checked the
                // single-volume input and submitted the copy without replacing.
                let pin =
                    ReviewedInput::checked(Path::new(&path), Some(&revision), &JobControl::new())?
                        .ok_or(STALE)?;
                if pin.is_multi_volume() {
                    return Err(SPLIT.into());
                }
                let output = desktop::desktop::save_archive_file_as(path, dest, password);
                drop(pin);
                output?
            }
            Self::Session { id, path, revision } => working::publish(id, path, &revision, dest)?,
            Self::Retained { selection } => {
                return desktop::edit_copies::save_retained_file(selection, dest);
            }
        };
        Ok(desktop::edit_copies::RetainedSave {
            path,
            cleanup_warning: false,
        })
    }
}

impl Work {
    pub(super) fn save_as_sheet(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        if tab.data.listing.multi_volume {
            self.announce(SPLIT, cx);
            return Ok(());
        }
        let source = CopySource::Archive {
            path: tab.path.clone(),
            revision: tab.review()?.reviewed_archive.ok_or(STALE)?,
        };
        let proposal = if tab.nested.is_none() {
            target::suggested(&tab.path)
        } else {
            None
        };
        self.copy_form(source, tab.name.clone(), proposal, None, w, cx);
        Ok(())
    }

    pub(super) fn save_session_copy(
        &mut self,
        id: u64,
        path: String,
        member: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog_task(
            w,
            cx,
            move || {
                let revision = working::revision(id, &path)?;
                Ok(CopySource::Session { id, path, revision })
            },
            move |v, source, w, cx| v.copy_form(source, member, None, None, w, cx),
        );
    }

    pub(super) fn save_retained_copy(
        &mut self,
        selection: String,
        filename: String,
        version: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_form(
            CopySource::Retained { selection },
            filename,
            None,
            Some(version),
            w,
            cx,
        );
    }

    fn copy_form(
        &mut self,
        source: CopySource,
        name: String,
        proposal: Option<(String, String)>,
        version: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (label, note) = match &source {
            CopySource::Archive { .. } => ("压缩包", "复制完整压缩包。已有的同名文件将保留。"),
            CopySource::Session { .. } => (
                "工作副本",
                "只复制当前磁盘上的内容。编辑会话和原包保持不变。",
            ),
            CopySource::Retained { .. } => {
                ("保留的副本", "另存为新文件。内容变化或目标已存在时会停止。")
            }
        };
        let mut f = self.form(FormType::SaveCopy(Box::new(source)), "另存为", "保存副本");
        f.width = 616.;
        let (directory, filename) = proposal.unwrap_or_else(|| (String::new(), leaf(&name).into()));
        let select_name = !directory.is_empty();
        let end = target::stem_end(&filename);
        f.pair(label, caption(&name));
        if let Some(version) = version {
            f.pair("所选版本", version);
        }
        f.field(
            "directory",
            "保存位置",
            directory,
            "选择或拖入保存文件夹",
            Some(Picker::Directory),
            cx,
        );
        f.field(
            "filename",
            "文件名",
            filename,
            "文件名或完整路径",
            Some(Picker::Copy),
            cx,
        );
        f.focus = Some(if select_name { "filename" } else { "directory" });
        f.note(note);
        let id = f.id;
        self.show(f, w, cx);
        if select_name
            && let Some(f) = self.form.as_ref().filter(|f| f.id == id)
            && let Some(field) = f.fields.get("filename")
        {
            field.update(cx, |f, c| f.select_prefix(end, c));
        }
    }

    pub(super) fn submit_save_as(
        &mut self,
        source: CopySource,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        let password = if let CopySource::Archive { path, revision } = &source {
            let tab = self
                .tab()
                .filter(|tab| Some(tab.id) == f.tab && &tab.path == path)
                .ok_or(STALE)?;
            let options = tab.review()?;
            if tab.data.listing.multi_volume || options.reviewed_archive.as_ref() != Some(revision)
            {
                return Err(STALE.into());
            }
            options.password
        } else {
            None
        };
        let dest = match target::destination(&f.value("directory", cx), &f.value("filename", cx)) {
            Ok(dest) => dest,
            Err((key, reason)) => {
                self.field_focus(key, w, cx);
                return Err(reason.into());
            }
        };
        let session = matches!(source, CopySource::Session { .. });
        self.commit_dialog(
            w,
            cx,
            move || source.publish(dest, password),
            move |v, saved, w, cx| {
                if session {
                    // Closing an archive can be waiting for an independent
                    // save/discard decision. Exporting must resolve neither.
                    v.dismiss(w, cx);
                    if let Some(f) = &mut v.form {
                        f.lines.retain(
                            |line| !matches!(&line.part, Part::Pair(key, _) if key == "已另存"),
                        );
                        f.pair("已另存", caption(&saved.path));
                    }
                    v.announce_form("副本已保存，编辑会话仍然打开。", cx);
                } else {
                    v.done(w, cx);
                    let notice = if saved.cleanup_warning {
                        // save_retained_file reports failure to remove the
                        // recovery index entry after a successful export.
                        "已另存，恢复登记未能清除。保存位置"
                    } else {
                        "已另存到"
                    };
                    v.notify(format!("{notice} {}", caption(&saved.path)), cx);
                }
            },
        );
        Ok(())
    }
}
