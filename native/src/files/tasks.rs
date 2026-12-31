use super::*;
use receipt::{Outcome, summarize};

pub(super) struct Running {
    pub id: u64,
    pub control: Control,
    pub label: &'static str,
    pub progress: Progress,
    metadata_only: bool,
}

impl Running {
    pub(super) fn tracked(label: &'static str, control: Control) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            control,
            label,
            progress: Progress::default(),
            metadata_only: false,
        }
    }

    pub(super) fn metadata(label: &'static str, control: Control) -> Self {
        Self {
            metadata_only: true,
            ..Self::tracked(label, control)
        }
    }

    // Metadata reads may block in the provider. Dismissing one only retires
    // its UI. A writer must keep its receipt consumer until completion.
    pub(super) fn dismiss_read(active: &mut Option<Self>) -> bool {
        let Some(job) = active.take_if(|job| job.metadata_only) else {
            return false;
        };
        let _ = job.control.cancel();
        true
    }

    pub(super) fn finish(active: &mut Option<Self>, id: u64) -> Option<Self> {
        active.take_if(|job| job.id == id)
    }
}

pub(super) enum Intent {
    Transfer {
        source: usize,
        description: String,
        moving: bool,
        edited: Option<String>,
    },
    Created {
        folder: String,
        name: String,
        object: receipt::Creation,
    },
    Inspected {
        path: String,
    },
    Edited {
        path: String,
        receipt: Box<file_workspace::LinkReceipt>,
        clear: bool,
    },
    Export {
        folder: String,
        names: Vec<String>,
    },
}

impl Files {
    /// Listing is independent in each pane. A late result cannot replace a
    /// different location, an edited credential or a newer request.
    pub(super) fn list_archive(
        &mut self,
        i: usize,
        archive: ArchiveLocation,
        refresh: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &mut self.panes[i];
        let seq = pane.next();
        let ticket = Ticket::listing(
            &archive.path,
            archive.password.clone(),
            archive.codepage,
            false,
        );
        let (control, rx) = match dispatch::run(ticket) {
            Ok(pair) => pair,
            Err(error) => {
                pane.pending = false;
                self.error(error, cx);
                return;
            }
        };
        pane.listing = Some(control);
        pane.pending = true;
        pane.error = None;
        if refresh {
            pane.stale = true;
        }
        let dialog = self.form_generation;
        let from_form = self.form.is_some();
        cx.spawn_in(w, async move |this, cx| {
            let mut next = archive;
            let result = loop {
                match rx.recv().await {
                    Ok(Event::Progress(_)) => continue,
                    Ok(Event::Finished(Ok(Output::Directory(data)))) => {
                        next = cx
                            .background_executor()
                            .spawn(async move {
                                let dispatch::Loaded { listing, browser } = *data;
                                next.revision = listing.archive_revision;
                                next.editable = listing.details.editable
                                    && !listing.multi_volume
                                    && listing.details.conflicts.is_empty();
                                if refresh || !next.browser.folder().is_empty() {
                                    if !refresh {
                                        next.prepare();
                                    }
                                    next.browser.refresh_from(browser);
                                } else {
                                    next.browser = browser;
                                }
                                next
                            })
                            .await;
                        break Ok(());
                    }
                    Ok(Event::Finished(Err(error))) => break Err((error.message, error.cancelled)),
                    _ => break Err(("未收到压缩包目录。".into(), false)),
                }
            };
            let _ = this.update_in(cx, |v, w, cx| {
                if !v.panes[i].matches(seq) {
                    cx.background_executor()
                        .spawn(async move { drop(next) })
                        .detach();
                    return;
                }
                v.panes[i].pending = false;
                v.panes[i].listing = None;
                if from_form && v.form_generation != dialog {
                    return;
                }
                match result {
                    Ok(()) => {
                        if from_form {
                            v.dismiss(w, cx);
                        }
                        if v.initial
                            .as_ref()
                            .is_some_and(|a| workspace::same_directory(&a.path, &next.path))
                        {
                            v.initial = Some(next.clone());
                        }
                        v.panes[i].stale = false;
                        v.present(
                            i,
                            Place::Archive(next),
                            navigation::Presentation::Location,
                            cx,
                        );
                    }
                    Err((reason, cancelled)) => {
                        if cancelled {
                            v.message("已取消读取压缩包。", false, cx);
                        } else if from_form {
                            v.error(reason, cx);
                        } else {
                            let encrypted = reason.to_ascii_lowercase().contains("password")
                                || reason.contains("密码");
                            if encrypted && v.form.is_none() && !v.busy() {
                                v.credentials(i, next, refresh, w, cx);
                                v.error("请核对压缩包密码，再重新读取。", cx);
                            } else {
                                v.panes[i].error = Some(reason);
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn start(
        &mut self,
        request: Request,
        intent: Intent,
        label: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        let inspecting =
            matches!(intent, Intent::Inspected { .. }) && request.operation == "fs-inspect-link";
        let (control, rx) = match dispatch::run(request.into()) {
            Ok(pair) => pair,
            Err(error) => {
                self.error(error, cx);
                return;
            }
        };
        w.focus(&self.focus);
        let job = if inspecting {
            Running::metadata(label, control)
        } else {
            Running::tracked(label, control)
        };
        let id = job.id;
        self.running = Some(job);
        self.notice = None;
        if let Some(form) = &mut self.form {
            form.error.clear();
        }
        cx.spawn_in(w, async move |this, cx| {
            let result = loop {
                match rx.recv().await {
                    Ok(Event::Progress(progress)) => {
                        if this
                            .update(cx, |v, cx| {
                                let Some(job) = v.running.as_mut().filter(|job| job.id == id)
                                else {
                                    return false;
                                };
                                job.progress = progress;
                                cx.notify();
                                true
                            })
                            .ok()
                            != Some(true)
                        {
                            return;
                        }
                    }
                    Ok(Event::Finished(result)) => break result,
                    Err(_) => {
                        break Err(Box::new(dispatch::Failure::from(
                            "任务意外结束，请检查来源和目标文件。".to_owned(),
                        )));
                    }
                }
            };
            let (intent, outcome) = cx
                .background_executor()
                .spawn(async move {
                    let report = summarize(&intent, label, result);
                    (intent, report)
                })
                .await;
            let _ = this.update_in(cx, |v, w, cx| {
                if Running::finish(&mut v.running, id).is_some() {
                    v.finished(id, intent, outcome, w, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn finished(
        &mut self,
        id: u64,
        intent: Intent,
        result: Result<Outcome, String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut message, reveal, success, warn, archive_unchanged) = match result {
            Ok(Outcome::Inspected(link)) => return self.edit_target(*link, w, cx),
            Err(error) if matches!(intent, Intent::Inspected { .. }) => {
                return self.error(error, cx);
            }
            Ok(Outcome::Report {
                message,
                warning,
                reveal,
                archive_unchanged,
            }) => (message, reveal, true, warning, archive_unchanged),
            Err(error) => (error, None, false, true, false),
        };
        if let Intent::Transfer { description, .. } = &intent {
            // Append only after the outcome has been classified. A file named
            // "password" must not turn a cancellation into a password error.
            message.push_str("\n本次请求\n");
            message.push_str(description);
        }
        let output = match &reveal {
            Some(receipt::Reveal::Published(item)) => Some((id, item.clone())),
            _ => None,
        };
        let close = success || matches!(intent, Intent::Transfer { .. });
        if close && self.form.is_some() {
            self.form = None;
            self.form_generation += 1;
            w.focus(&self.focus);
        }
        match intent {
            Intent::Transfer { .. } if archive_unchanged => {}
            Intent::Transfer {
                source,
                moving,
                edited,
                ..
            } => {
                if let Some(path) = &edited {
                    dispatch::archive_changed(path, cx);
                }
                // A failed/cancelled transfer may already have published part
                // of its output. Refresh targets and both views of one archive.
                let archive_folder = edited.as_deref().map(parent);
                for i in 0..2 {
                    let same_archive = self.panes[i]
                        .location
                        .as_ref()
                        .and_then(Place::archive)
                        .zip(edited.as_ref())
                        .is_some_and(|(a, path)| workspace::same_directory(&a.path, path));
                    // Adding a file to a ZIP in the same directory rewrites
                    // a row in the source pane too. Refresh it immediately,
                    // even with external change tracking disabled.
                    let contains_archive = self.panes[i]
                        .location
                        .as_ref()
                        .and_then(Place::local)
                        .zip(archive_folder.as_deref())
                        .is_some_and(|(b, dir)| {
                            !dir.is_empty() && workspace::same_directory(b.path(), dir)
                        });
                    if i != source || moving || same_archive || contains_archive {
                        self.refresh(i, w, cx);
                    }
                }
            }
            Intent::Created { folder, .. } | Intent::Export { folder, .. } => {
                self.refresh_local_at(&folder, reveal, w, cx);
            }
            Intent::Edited { path, .. } => {
                if success {
                    self.drafts.retain(|d| d.path != path);
                } else if let Some(Form {
                    sheet: Sheet::Edit(editor),
                    ..
                }) = &mut self.form
                {
                    // A retry must never reuse a previous clear confirmation.
                    editor.clear = false;
                }
                self.refresh_local_at(&parent(&path), None, w, cx);
            }
            Intent::Inspected { .. } => unreachable!(),
        }
        if close {
            self.message(message, warn, cx);
            if let Some(notice) = &mut self.notice {
                notice.output = output;
            }
        } else {
            self.error(message, cx);
        }
    }

    fn refresh_local_at(
        &mut self,
        folder: &str,
        reveal: Option<receipt::Reveal>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for i in 0..2 {
            if self.panes[i]
                .location
                .as_ref()
                .and_then(Place::local)
                .is_some_and(|b| workspace::same_directory(folder, b.path()))
            {
                self.navigate(
                    i,
                    Nav::Refresh {
                        automatic: false,
                        reveal: reveal.as_ref().and_then(|item| item.for_pane(i)),
                    },
                    w,
                    cx,
                );
            }
        }
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if Running::dismiss_read(&mut self.running) {
            if self.form.is_some() {
                self.error("已停止读取。", cx);
            } else {
                self.message("已停止读取。", false, cx);
            }
            return;
        }
        let result = if let Some(job) = &self.running {
            job.control.cancel()
        } else if let Some(listing) = &self.panes[self.active].listing {
            listing.cancel()
        } else {
            return;
        };
        if let Err(e) = result {
            self.error(e, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Control, Running};

    #[test]
    fn late_metadata_cannot_reopen_a_dismissed_sheet_or_retire_a_new_task() {
        // No service job or file handle is created.
        let control = Control::default();
        let first = Running::metadata("读取链接", control.clone());
        let old = first.id;
        let mut active = Some(first);
        assert!(Running::dismiss_read(&mut active));
        assert!(control.cancelling());
        assert!(Running::finish(&mut active, old).is_none());

        let second = Running::metadata("读取数据流", Control::default());
        let next = second.id;
        active = Some(second);
        assert!(Running::finish(&mut active, old).is_none());
        assert!(Running::finish(&mut active, next).is_some());

        let writer = Running::tracked("导出", Control::default());
        let current = writer.id;
        active = Some(writer);
        assert!(!Running::dismiss_read(&mut active));
        assert!(Running::finish(&mut active, old).is_none());
        assert!(
            !Running::finish(&mut active, current)
                .unwrap()
                .control
                .cancelling()
        );
    }
}
