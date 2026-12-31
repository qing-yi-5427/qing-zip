use super::*;

impl Tab {
    pub(in crate::app) fn can_repack(&self) -> bool {
        let listing = &self.data.listing;
        self.nested.is_none()
            && !self.stale
            && !self.pending
            && !listing.details.editable
            && !self.numbered()
            && listing
                .archive_revision
                .as_deref()
                .is_some_and(|v| !v.is_empty())
    }

    pub(in crate::app) fn recovery_tool(&self) -> Option<(&'static str, &'static str)> {
        if self.pending || self.stale || self.numbered() {
            return None;
        }
        match self
            .data
            .listing
            .details
            .format
            .to_ascii_lowercase()
            .as_str()
        {
            "zip" | "zipx" if !self.data.listing.multi_volume => {
                if self.nested.is_some() {
                    self.data
                        .listing
                        .archive_revision
                        .as_ref()
                        .filter(|s| !s.is_empty())
                        .map(|_| ("repair-inner", "修复内层 ZIP…"))
                } else {
                    Some(("repair", "修复 ZIP…"))
                }
            }
            "rar" | "rar5" if self.nested.is_none() => Some(("rar", "恢复 RAR…")),
            _ => None,
        }
    }
}

impl Work {
    pub(super) fn prepare_repack(
        &self,
        f: &mut Form,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self
            .tab()
            .filter(|tab| tab.can_repack())
            .ok_or("请重新打开无冲突的只读压缩包。")?;
        let mut r = request("extract", &tab.path);
        r.options = tab.review()?;
        r.options.overwrite = "error".into();
        r.require_new_folder = true;
        let password = r.options.password.take();
        f.pair("原包", caption(&tab.path));
        if password.is_some()
            || tab.data.listing.header_encrypted == Some(true)
            || tab.browser().all_summary().encrypted > 0
        {
            f.password(password.unwrap_or_default(), false, cx);
        }
        f.ticket = Some(Box::new(r.into()));
        f.note("请指定尚不存在的文件夹。完整解压后再选择新包格式，原包与解出的目录都会保留。");
        Ok(())
    }

    pub(super) fn review_repack(&self, f: &Form, r: &mut Request, cx: &App) -> Result<(), String> {
        self.tab()
            .filter(|t| {
                t.can_repack()
                    && f.tab == Some(t.id)
                    && t.path == r.path
                    && t.data.listing.archive_revision == r.options.reviewed_archive
                    && t.codepage == r.options.codepage
            })
            .ok_or("原包或文件名编码已变化，请刷新后重新选择。")?;
        if f.fields.contains_key("password") {
            r.options.password = Some(f.credential(cx).ok_or("请输入解压密码。")?);
        }
        Ok(())
    }

    pub(in crate::app) fn finish_repack(
        &mut self,
        id: u64,
        foreground: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing {
            return;
        }
        let Some(job) = self.job(id) else { return };
        match (job.repack_folder(), foreground) {
            (Some(folder), true) => self.show_create(vec![folder.to_owned()], w, cx),
            (Some(_), false) => self.notify("解压完成，可从任务详情继续打包。", cx),
            (None, true) => self.job_details(id, w, cx),
            (None, false) => self.notify("未解出可重新打包的完整文件集。请检查任务详情。", cx),
        }
    }
}

impl Job {
    pub(in crate::app) fn repack_folder(&self) -> Option<&str> {
        if !self.repack || self.running() || self.issue() || self.status != "已完成" {
            return None;
        }
        source(&self.receipt)
    }
}

/// Only the engine's newly committed directory can become the next input.
/// Never promote partial paths, a raw archive name, or individual members.
fn source(receipt: &Value) -> Option<&str> {
    if dispatch::outcome::partial(receipt)
        || receipt["cancelled"] == true
        || receipt["output_unconfirmed"] == true
        || receipt["finished"] == false
        || receipt["files"].as_u64().is_none_or(|n| n == 0)
    {
        return None;
    }
    receipt["destination"]
        .as_str()
        .filter(|p| Path::new(p).is_absolute())
}

#[cfg(test)]
mod tests {
    use super::source;
    use serde_json::json;

    #[test]
    fn reject_empty_cancelled_and_partial_repack_results() {
        let ok = json!({"files":3, "destination":r"C:\case\folder", "inputs":["other"]});
        assert_eq!(source(&ok), Some(r"C:\case\folder"));
        for (field, value) in [
            ("files", json!(0)),
            ("cancelled", json!(true)),
            ("partial", json!(true)),
            ("output_unconfirmed", json!(true)),
            ("finished", json!(false)),
            ("complete", json!(false)),
            ("archive_verified", json!(false)),
            ("skipped", json!(1)),
            ("destination", json!("relative")),
            ("destination", json!(null)),
        ] {
            let mut failed = ok.clone();
            failed[field] = value;
            assert!(source(&failed).is_none(), "{field}");
        }
    }
}
