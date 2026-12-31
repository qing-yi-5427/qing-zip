//! Selection size is a display hint from the listing, never an extraction plan.
//! Only a focused single file is read synchronously. Directory descendants and
//! multi-selection totals share the immutable browser projection off-thread.
use super::*;
use navigation::Target;
use qing_model::Summary;

pub(super) struct Measure {
    target: Target,
    detail: Option<SharedString>,
    _waiting: Option<Task<()>>,
}

impl Tab {
    pub(super) fn selection_detail(&mut self, cx: &mut Context<Work>) -> Option<SharedString> {
        let b = self.browser();
        if self.pending || self.stale || b.selection_len() == 0 || b.check_paths().is_err() {
            self.viewport.totals = None;
            return None;
        }
        let target = self.target();
        if let Some(last) = &self.viewport.totals
            && last.target == target
        {
            return last.detail.clone();
        }
        let mut result = Measure {
            target,
            detail: None,
            _waiting: None,
        };
        if b.selection_len() == 1
            && let Some(i) = b.cursor().filter(|&i| b.selected(i))
            && let Some(file) = b.row(i).filter(|r| !r.is_dir)
        {
            result.detail = Some(
                file.size
                    .map_or_else(|| "大小未知".to_owned(), bytes)
                    .into(),
            );
        } else {
            let browser = b.clone();
            let worker = cx.background_executor().clone();
            result._waiting = Some(cx.spawn(async move |this, cx| {
                // Dropping this task coalesces rapid changes without scheduling
                // an archive-wide traversal for every shift-click or arrow key.
                Timer::after(Duration::from_millis(72)).await;
                let detail = worker.spawn(async move { describe(&browser) }).await;
                let _ = this.update(cx, |work, cx| {
                    let show = work.browsing() && work.tab().is_some_and(|t| t.target() == target);
                    if let Some(tab) = work.tabs.iter_mut().find(|t| t.target() == target)
                        && let Some(total) = &mut tab.viewport.totals
                        && total.target == target
                    {
                        total.detail = Some(detail.into());
                        if show {
                            cx.notify();
                        }
                    }
                });
            }));
        }
        let text = result.detail.clone();
        self.viewport.totals = Some(result);
        text
    }
}

fn describe(b: &Browser) -> String {
    // For ordinary files there is no hierarchy to resolve. A directory can
    // overlap selected descendants in search results, so defer to the same
    // de-duplicating traversal used for properties in that case.
    let direct = b.selected_indices().try_fold(0u128, |total, i| {
        let row = b.row(i)?;
        if row.is_dir {
            return None;
        }
        Some(total + u128::from(row.size?))
    });
    if let Some(total) = direct {
        return amount(total);
    }
    let Summary {
        bytes: total,
        files,
        unknown,
        ..
    } = b.summary();
    let size = match unknown {
        0 => amount(total),
        _ if total == 0 => "大小未知".into(),
        _ => format!("至少 {}", amount(total)),
    };
    format!("{files} 个文件  ·  {size}")
}

fn amount(total: u128) -> String {
    match u64::try_from(total) {
        Ok(n) => bytes(n),
        Err(_) => format!("{total} B"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Browser, describe};

    fn browser(files: &[(&str, Option<u64>)]) -> Browser {
        Browser::new(Arc::new(
            files
                .iter()
                .map(|&(name, size)| qing_model::Entry {
                    name: name.into(),
                    is_dir: false,
                    size_known: size.is_some(),
                    size: size.unwrap_or_default(),
                    packed_size: 0,
                    encrypted: false,
                    method: String::new(),
                    crc: String::new(),
                    modified: String::new(),
                    created: String::new(),
                    accessed: String::new(),
                    comment: String::new(),
                    attributes: String::new(),
                })
                .collect(),
        ))
    }

    #[test]
    fn selection_counts_a_descendant_only_once_and_handles_missing_sizes() {
        let mut b = browser(&[("folder/a", Some(128)), ("folder/b", None), ("c", Some(12))]);
        b.set_flat(true);
        b.select_all();
        assert_eq!(describe(&b), "3 个文件  ·  至少 140 B");
        let mut unknown = browser(&[("unknown", None)]);
        unknown.select_all();
        assert_eq!(describe(&unknown), "1 个文件  ·  大小未知");
    }

    #[test]
    fn immutable_snapshot_survives_selection_change_and_totals_do_not_wrap() {
        let mut b = browser(&[
            ("empty", Some(0)),
            ("large", Some(u64::MAX)),
            ("small", Some(1)),
        ]);
        b.select_all();
        let previous = b.clone();
        b.select(0, false, false);
        assert_eq!(describe(&b), "0 B");
        assert_eq!(describe(&previous), "18446744073709551616 B");
    }
}
