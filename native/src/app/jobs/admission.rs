//! Admission and ownership of asynchronous work. Keep rejection separate
//! from failures of a job that already started and may have written files.
use super::*;

pub(in crate::app) struct Submission {
    label: String,
    operation: String,
    path: String,
    expected_recycle: bool,
    pub(super) defaults: Option<Box<defaults::Choice>>,
    supplied_password: bool,
    retry: Option<Ticket>,
    deep: Option<Box<deep::Deep>>,
    creation: Option<Arc<forms::Creation>>,
    queued: bool,
}

impl Submission {
    pub(in crate::app) fn prepare(ticket: &mut Ticket, intent: &Intent, shell: bool) -> Self {
        let creation = if let Intent::Create(c) = intent {
            Some(c.clone())
        } else {
            None
        };
        let label = if let Some(c) = creation.as_ref().filter(|c| c.group()) {
            format!("分别压缩  ·  {} 个压缩包", c.series.items.len())
        } else if matches!(intent, Intent::Recheck(_)) {
            format!("单独复查  ·  {}", caption(leaf(&ticket.request.path)))
        } else if matches!(intent, Intent::Drag(_)) {
            format!("拖出文件  ·  {}", caption(leaf(&ticket.request.path)))
        } else if matches!(intent, Intent::Clipboard { .. }) {
            format!("复制文件  ·  {}", caption(leaf(&ticket.request.path)))
        } else {
            job_name(&ticket.request, shell)
        };
        let path = ticket.request.path.clone();
        let operation = ticket.request.operation.clone();
        let expected_recycle = ticket.recycle && operation == "extract";
        let retry = retry::draft(ticket, intent);
        let supplied_password = retry.is_some()
            && (ticket.request.options.password.is_some() || ticket.request.password_id.is_some());
        let queued =
            shell && !ticket.request.require_new_folder && shell_queue::Queue::tracks(&operation);
        Self {
            label,
            operation,
            path,
            expected_recycle,
            supplied_password,
            retry,
            deep: deep::Deep::capture(ticket, intent),
            defaults: None,
            creation,
            queued,
        }
    }
}

impl Work {
    fn recovery_source(&self, intent: &Intent, path: &str) -> RecoverySource {
        // Never re-query the session registry after spawning the worker.
        // It may already be leasing this archive or another member.
        if let Intent::InnerRepair { session, display } = intent {
            return RecoverySource::InnerZip {
                session: *session,
                display: display.clone(),
            };
        }
        if matches!(
            intent,
            Intent::Browse(Opening {
                nested: Some(_),
                ..
            })
        ) {
            return RecoverySource::Blocked;
        }
        if self.tabs.iter().any(|tab| {
            (tab.numbered() || tab.nested.is_some())
                && instance::same_resolved_path(&tab.path, path)
        }) {
            return RecoverySource::Blocked;
        }
        RecoverySource::Archive
    }

    pub(in crate::app) fn admit(
        &mut self,
        mut ticket: Ticket,
        mut intent: Intent,
        live: Option<startup::Live>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing {
            if let Some((_, ctl, _)) = live {
                let _ = ctl.cancel();
            }
            return;
        }
        if let Some(session) = ticket.request.deep_session {
            if self
                .jobs
                .iter()
                .any(|j| j.running() && j.deep.as_ref().is_some_and(|d| d.session == Some(session)))
            {
                self.notify("正在处理此深度解压会话，请等待任务结束。", cx);
                return;
            }
            if !self
                .jobs
                .iter()
                .any(|j| j.active_session() == Some(session))
            {
                self.notify("该会话已结束，请查看最新任务。", cx);
                return;
            }
        }
        // A retry may have waited in a password dialog while another
        // refresh replaced this archive or changed its filename encoding.
        if let Intent::Browse(opening) = &mut intent
            && let Some((id, epoch)) = opening.refresh
        {
            let Some(tab) = self
                .tabs
                .iter_mut()
                .find(|t| t.matches_listing(id, epoch, &ticket.request.path))
            else {
                self.notify("目录已经更新，请在当前标签重新刷新。", cx);
                return;
            };
            tab.mark_stale();
            opening.refresh = Some((id, tab.listing_epoch));
        }
        // A user retry starts a fresh opening. It may focus its result, but
        // can itself be superseded while the new listing is being prepared.
        if let Intent::Browse(opening) = &mut intent
            && opening.refresh.is_none()
        {
            let choice = *opening.queued.get_or_insert_with(|| self.pending.request());
            if opening.nested.is_some()
                && let Some(listing) = self
                    .jobs
                    .iter_mut()
                    .find(|j| j.running() && j.operation == "list" && j.path == ticket.request.path)
            {
                // Reuse the listing, never let a stale extraction displace
                // a newer request for the same working copy.
                if self.pending.accepts(Some(choice)) {
                    listing.open_choice = Some(choice);
                }
                return;
            }
        }
        let record = Submission::prepare(&mut ticket, &intent, self.shell);
        let (started, task) = if let Some((started, control, rx)) = live {
            (started, Ok((control, rx)))
        } else {
            let started = Instant::now();
            let task = if let Intent::Drag(token) = &intent {
                let Some(tab) = self.tab() else { return };
                dispatch::prepare_drag(token.clone(), ticket.request, tab.browser().clone())
            } else {
                dispatch::run(ticket)
            };
            (started, task)
        };
        self.track(record, intent, started, task, w, cx);
    }

    /// Reuse the tab's public source trail. A working copy can outlive its
    /// tab; never identify it by the private extraction directory.
    fn distinguish_extractions(&mut self) {
        let Some((new, previous)) = self.jobs.split_last_mut() else {
            return;
        };
        if new.operation != "extract" {
            return;
        }
        let mut peers = previous
            .iter_mut()
            .filter(|j| {
                j.operation == "extract" && j.base_label.as_ref().unwrap_or(&j.label) == &new.label
            })
            .collect::<Vec<_>>();
        if peers.iter().all(|j| j.path == new.path) {
            return;
        }
        peers.push(new);
        let sources = peers
            .iter()
            .map(|job| {
                let location = self
                    .tabs
                    .iter()
                    .find(|t| t.path == job.path)
                    .map(|t| t.title.location.to_string())
                    .unwrap_or_else(|| match job.recovery_source {
                        RecoverySource::Archive => caption(&job.path),
                        _ => String::new(),
                    });
                (job.id, location)
            })
            .collect::<Vec<_>>();
        let hints = navigation::distinguishing_parents(
            sources.iter().map(|(id, path)| (*id, path.as_str())),
        );
        for (job, hint) in peers.into_iter().zip(hints) {
            let label = job.base_label.get_or_insert_with(|| job.label.clone());
            job.label = match label.split_once("  ·  ") {
                Some((action, name)) => format!("{action}  ·  {hint}  ›  {name}"),
                None => format!("{label}  ·  {hint}"),
            };
        }
    }

    pub(in crate::app) fn track(
        &mut self,
        record: Submission,
        intent: Intent,
        started: Instant,
        task: Result<(Control, async_channel::Receiver<Event>), String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Submission {
            label,
            operation,
            path,
            expected_recycle,
            supplied_password,
            retry,
            deep,
            creation,
            defaults,
            queued,
        } = record;
        let id = self.id();
        let (control, receiver) = match task {
            Ok((control, rx)) => (Some(control), Ok(rx)),
            Err(e) if queued => (None, Err(e)),
            Err(e) => {
                self.release_unstarted_listing(&intent, cx);
                self.error(e, cx);
                return;
            }
        };
        if queued {
            self.shell_queue.started(id);
        }
        if !self.shell && matches!(intent, Intent::Extract { .. }) {
            self.extraction_close.admitted();
        }
        if let Intent::Drag(token) = &intent {
            self.drag.prepare(id, token.clone(), self.hwnd);
        }
        let origin = Origin::capture(self, &intent);
        let properties = self
            .tab()
            .filter(|tab| operation == "archive-properties" && tab.path == path)
            .map(|tab| {
                Box::new(PropertyOverview {
                    nested_name: tab.nested.as_ref().map(|_| tab.name.clone()),
                    summary: tab.browser().all_summary(),
                })
            });
        let show_properties = properties.is_some();
        let checking_manifest = operation == "checksum-manifest";
        let open_choice = match &intent {
            Intent::Nested => Some(self.pending.request()),
            Intent::Browse(opening) => opening.queued,
            _ => None,
        };
        self.jobs.push(Job {
            origin,
            open_choice,
            refreshing: match &intent {
                Intent::Browse(opening) => opening.refresh,
                _ => None,
            },
            from_tool_search: false,
            recovery_source: self.recovery_source(&intent, &path),
            repack: matches!(intent, Intent::Repack),
            rechecks: match &intent {
                Intent::Recheck(parent) => Some(*parent),
                _ => None,
            },
            properties,
            id,
            label,
            base_label: None,
            path,
            operation,
            expected_recycle,
            defaults,
            progress: Progress::default(),
            tracker: activity::Tracker::default(),
            visible_second: 0,
            status: "运行中",
            output: String::new(),
            receipt: Arc::new(Value::Null),
            manifest: None,
            error: String::new(),
            control,
            compare: String::new(),
            retry: None,
            deep,
            supplied_password,
            creation,
            start: started,
            elapsed: None,
        });
        while self.jobs.len() > 80 {
            let Some(i) = self.jobs.iter().position(|j| j.id != id && !j.retained()) else {
                break;
            };
            self.jobs.remove(i);
        }
        if !self.shell {
            self.distinguish_extractions();
        }
        // A compact window must retain a failed admission as a real job.
        // Otherwise a launch error leaves an empty, non-actionable window.
        let rx = match receiver {
            Ok(rx) => rx,
            Err(e) => {
                self.finished(id, intent, retry, Err(Box::new(Failure::from(e))), w, cx);
                return;
            }
        };
        if show_properties {
            // The existing listing already has the exact count and byte
            // totals. Let users inspect them while technical headers load.
            self.job_details(id, w, cx);
        } else if let Some(origin) = origin.filter(|_| Origin::wants_progress(&intent)) {
            self.tool_progress_after_delay(id, origin, w, cx);
        }
        cx.spawn_in(w, async move |this, cx| {
            let result = loop {
                match rx.recv().await {
                    Ok(Event::Progress(progress)) => {
                        if this
                            .update(cx, |v, cx| {
                                let foreground = v.shell
                                    || v.panel_return.is_some()
                                    || v.page == Page::Jobs
                                    || v.form.as_ref().is_some_and(|form| form.displays_job(id));
                                let status = !foreground && v.running() == 1;
                                if let Some(j) = v.jobs.iter_mut().find(|j| j.id == id)
                                    && j.observe(progress, foreground, status)
                                {
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    Ok(Event::Finished(out)) => break out,
                    Err(_) => {
                        break Err(Box::new(Failure::from(
                            "任务线程意外退出，请检查目标目录。".to_string(),
                        )));
                    }
                }
            };
            let result = if let Intent::Drag(token) = &intent {
                // DoDragDrop pumps window messages. Borrow no GPUI context or entity across it.
                let ready = this
                    .update(cx, |v, _| {
                        if v.closing {
                            return None;
                        }
                        let job = v.jobs.iter().find(|job| job.id == id)?;
                        v.drag.handoff(id, job.control.as_ref())
                    })
                    .ok()
                    .flatten();
                let outcome = dragging::handoff(token, ready, result);
                let token = token.clone();
                cx.background_executor()
                    .spawn(async move {
                        let _ = desktop::drag::discard_drag(token);
                    })
                    .detach();
                outcome
            } else if let Intent::Clipboard { files, .. } = &intent {
                let files = files.clone();
                cx.background_executor()
                    .spawn(
                        async move { copy::verify(result, files.destination(), || files.verify()) },
                    )
                    .await
            } else {
                result
            };
            // Verify the engine verdict and release the JSON rows off the UI
            // thread. Filters and task history share the immutable table.
            let (result, manifest) =
                if checking_manifest && let Ok(Output::Receipt(mut value)) = result {
                    cx.background_executor()
                        .spawn(async move {
                            match Manifest::take(&mut value) {
                                Ok(rows) => (Ok(Output::Receipt(value)), Some(Arc::new(rows))),
                                Err(error) => (Err(Box::new(Failure::from(error))), None),
                            }
                        })
                        .await
                } else {
                    (result, None)
                };
            let _ = this.update_in(cx, |v, w, cx| {
                if let Some(rows) = manifest
                    && let Some(job) = v.jobs.iter_mut().find(|job| job.id == id)
                {
                    job.manifest = Some(rows);
                }
                v.finished(id, intent, retry, result, w, cx);
            });
        })
        .detach();
        cx.notify();
    }
}
