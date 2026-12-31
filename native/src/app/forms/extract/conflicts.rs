//! Conflict approval is scoped to a single reviewed source and destination.
//! Prepare display rows on the worker so large collisions never block GPUI.
use super::*;
use qzip_core::engine::{JobControl, ReviewedInput, operation_preview::Conflict};

struct Review {
    ticket: Ticket,
    rows: Rows,
    blocked: bool,
}

enum Rows {
    One(Comparison),
    List(Vec<Comparison>),
}

mod rows;

pub(in crate::app::forms) struct Comparison {
    kind: &'static str,
    pub(in crate::app::forms) member: String,
    blocked: bool,
    target: String,
    archive: Version,
    existing: Version,
}

struct Version {
    bytes: Option<u64>,
    date: String,
}

impl Version {
    fn size(&self) -> String {
        self.bytes.map(bytes).unwrap_or_else(|| "未知".into())
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}    ·    {}", self.size(), self.date)
    }
}

impl Rows {
    fn is_empty(&self) -> bool {
        matches!(self, Self::List(rows) if rows.is_empty())
    }

    fn show(self, form: &mut Form) {
        match self {
            Self::One(row) => {
                form.pair(row.kind, row.member);
                form.pair("目标位置", row.target);
                form.pair("包内版本", row.archive.to_string());
                form.pair("已有版本", row.existing.to_string());
            }
            Self::List(rows) => {
                form.note(format!(
                    "共 {} 项冲突。选择条目可核对完整位置、大小和时间。",
                    rows.len()
                ));
                form.conflicts = rows.into_boxed_slice();
                form.add(Part::Table(RowText::Report));
                form.selected = Some(0);
            }
        }
    }
}

fn compare(c: Conflict) -> Comparison {
    let kind = match c.kind {
        "type" => "类型不符",
        "parent-file" => "父级被文件阻挡",
        _ => "文件重名",
    };
    let existing = c
        .existing_modified_ms
        .and_then(qing_model::display_timestamp_millis)
        .unwrap_or_else(|| "未知".into());
    let archive = if c.archive_modified.is_empty() {
        "未知".into()
    } else {
        caption(&qing_model::display_time(&c.archive_modified))
    };
    Comparison {
        kind,
        blocked: c.kind != "file",
        member: caption(&c.member),
        target: caption(&c.target.to_string_lossy()),
        archive: Version {
            bytes: c.archive_size,
            date: archive,
        },
        existing: Version {
            bytes: c.existing_size,
            date: existing,
        },
    }
}

fn inspect(mut ticket: Ticket, ctl: JobControl) -> Result<Review, String> {
    let req = &mut ticket.request;
    if req.operation != "extract" || req.require_new_folder {
        return Err("此任务要求独立目录，不支持替换。".into());
    }
    let source = Path::new(&req.path);
    let pin = match ReviewedInput::checked(source, req.options.reviewed_archive.as_deref(), &ctl)? {
        Some(pin) => pin,
        None => ReviewedInput::capture(source, &ctl)?,
    };
    let mut options = req.options.clone();
    options.control = Some(ctl.clone());
    options.reviewed_conflicts = None;
    let preview =
        desktop::preview_extract_conflicts(req.path.clone(), req.dest.clone(), req.smart, options)?;
    req.options.reviewed_archive = Some(pin.revision().to_owned());
    req.options.reviewed_conflicts = Some(preview.revision);
    drop(pin);
    let mut conflicts = preview.conflicts;
    let mut blocked = false;
    let rows = if conflicts.len() == 1 {
        let item = conflicts.pop().unwrap();
        blocked = item.kind != "file";
        Rows::One(compare(item))
    } else {
        let mut rows = Vec::with_capacity(conflicts.len());
        for item in conflicts {
            if ctl.cancelled.load(Ordering::Acquire) {
                return Err("已停止核对。".into());
            }
            blocked |= item.kind != "file";
            rows.push(compare(item));
        }
        Rows::List(rows)
    };
    if ctl.cancelled.load(Ordering::Acquire) {
        return Err("已停止核对。".into());
    }
    Ok(Review {
        ticket,
        rows,
        blocked,
    })
}

#[derive(Debug, PartialEq)]
enum Decision {
    Show,
    Start,
    Confirm(&'static str, bool),
}
fn decision(policy: &str, submit: bool, empty: bool, blocked: bool, changed: bool) -> Decision {
    if !submit || blocked {
        return Decision::Show;
    }
    if empty {
        return if changed {
            Decision::Confirm("确认解压", false)
        } else {
            Decision::Start
        };
    }
    match policy {
        "overwrite" => Decision::Confirm("确认替换", true),
        "skip" => Decision::Confirm("跳过已有文件", false),
        "rename" => Decision::Confirm("为新文件改名", false),
        _ => Decision::Show,
    }
}

impl Form {
    /// Confirmation replaces the source form, including its fixed footer.
    /// The final click must still state every effect on existing files. An
    /// implicit Enter is never consent to recycling, even if all conflicts
    /// disappeared between the preview and submission.
    fn conflict_effects(&mut self, replacing: bool, empty: bool) {
        self.destructive = replacing;
        let FormType::Confirm(plan) = &self.kind else {
            return;
        };
        if !plan.0.recycle {
            return;
        }
        let source = caption(&plan.0.request.path);
        self.submit = if replacing {
            "替换并回收原包"
        } else if !empty && plan.0.request.options.overwrite == "rename" {
            "改名解压并回收原包"
        } else {
            "解压并回收原包"
        }
        .into();
        self.destructive = true;
        self.pair("回收原包", source);
        self.warn("全部文件解压并通过检查后，才会将原包移到回收站。");
    }
}

impl Work {
    pub(in crate::app::forms) fn review_conflicts(
        &mut self,
        committing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (ticket, intent) = match self.form.as_ref().map(|f| &f.kind) {
            Some(FormType::Job(id)) => self.retry_ticket(*id, cx)?,
            Some(FormType::Extract) => self.extract_ticket(cx)?,
            _ => return Err("请重新打开解压面板。".into()),
        };
        self.review_ticket_conflicts(ticket, intent, committing, w, cx)
    }

    pub(in crate::app::forms) fn review_ticket_conflicts(
        &mut self,
        ticket: Ticket,
        intent: Intent,
        committing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let req = &ticket.request;
        if req.operation != "extract" || req.require_new_folder {
            return Err("此任务要求独立目录，不支持替换。".into());
        }
        let form = self.form.as_mut().ok_or("解压面板已关闭。")?;
        let ctl = JobControl::new();
        if let Some(previous) = form.cancel_task.replace(ctl.cancelled.clone()) {
            previous.store(true, Ordering::Release);
        }
        form.flags.insert("reviewed-conflicts", true);
        self.dialog_task(
            w,
            cx,
            move || {
                inspect(ticket, ctl)
                    .map_err(|e| messages::guidance(&e).unwrap_or_else(|| messages::diagnostic(&e)))
            },
            move |v, review, w, cx| {
                let Review {
                    ticket,
                    rows,
                    blocked,
                } = review;
                let Some(original) = v.form.as_mut() else {
                    return;
                };
                let mut changed = false;
                let opts = &ticket.request.options;
                for (key, current) in [
                    ("conflict-revision", &opts.reviewed_conflicts),
                    ("conflict-archive", &opts.reviewed_archive),
                ] {
                    if let Some(revision) = current {
                        changed |= original
                            .values
                            .insert(key, revision.clone())
                            .is_some_and(|prior| prior != *revision);
                    }
                }
                let policy = opts.overwrite.as_str();
                let stop = policy == "error";
                let (kind, submit, destructive) =
                    match decision(policy, committing, rows.is_empty(), blocked, changed) {
                        Decision::Start => {
                            v.commit_extraction(ticket, intent, w, cx);
                            return;
                        }
                        Decision::Show => (FormType::Message, "", false),
                        Decision::Confirm(label, danger) => {
                            (FormType::Confirm(Box::new((ticket, intent))), label, danger)
                        }
                    };
                let mut f = v.form(kind, "同名文件核对", submit);
                f.width = 686.;
                f.conflict_effects(destructive, rows.is_empty());
                if changed {
                    f.warn("上次核对后清单已变化，请以此次结果为准。");
                }
                if rows.is_empty() {
                    f.text("没有发现同名目标。");
                } else {
                    if blocked {
                        f.warn("有目录、文件类型或父级路径冲突，请更换输出位置。");
                    } else if destructive {
                        f.warn(
                            "将替换清单中的已有文件。此授权只对当前操作有效，写入前会重新核对。",
                        );
                    } else if stop {
                        f.note("请返回更换目标目录，或改用跳过、改名或核对后替换。");
                    }
                    rows.show(&mut f);
                }
                v.show(f, w, cx);
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Decision, Form, FormType, Intent, Palette, Part, Scheme, Ticket, WindowAppearance,
        decision, request,
    };

    #[test]
    fn second_confirmation_discloses_both_effects_and_guards_enter() {
        let palette = Palette::resolve(Scheme::Light, WindowAppearance::Light);
        let path = r"G:\样本\报告.zip";
        for (policy, empty, expected) in [
            ("overwrite", false, "替换并回收原包"),
            ("rename", false, "改名解压并回收原包"),
            ("rename", true, "解压并回收原包"),
            ("overwrite", true, "解压并回收原包"),
            ("error", true, "解压并回收原包"),
        ] {
            let Decision::Confirm(label, replaces) = decision(policy, true, empty, false, true)
            else {
                panic!("missing review");
            };
            for recycle in [true, false] {
                let mut ticket = Ticket::from(request("extract", path));
                ticket.recycle = recycle;
                ticket.request.options.overwrite = policy.to_owned();
                let plan = FormType::Confirm(Box::new((ticket, Intent::Details)));
                let mut form = Form::new(1, None, palette, plan, "核对", label);
                form.conflict_effects(replaces, empty);
                assert_eq!(form.destructive, recycle || replaces);
                assert_eq!(form.submit, if recycle { expected } else { label });
                assert_eq!(form.lines.iter().any(|row|
                    matches!(&row.part, Part::Pair(key, value) if key=="回收原包" && value==path)
                ), recycle);
            }
        }
    }

    #[test]
    fn replacements_always_require_current_confirmation_and_cannot_cross_a_barrier() {
        assert_eq!(
            decision("overwrite", true, false, false, false),
            Decision::Confirm("确认替换", true)
        );
        assert_eq!(
            decision("overwrite", false, false, false, false),
            Decision::Show
        );
        assert_eq!(
            decision("overwrite", true, false, true, false),
            Decision::Show
        );
        assert_eq!(decision("error", true, false, false, false), Decision::Show);
    }
    #[test]
    fn changed_lists_must_be_reviewed_even_after_the_last_conflict_disappears() {
        assert_eq!(
            decision("overwrite", true, true, false, true),
            Decision::Confirm("确认解压", false)
        );
        assert_eq!(
            decision("overwrite", true, true, false, false),
            Decision::Start
        );
        for policy in ["skip", "rename"] {
            assert!(matches!(
                decision(policy, true, false, false, false),
                Decision::Confirm(_, false)
            ));
        }
    }
}
