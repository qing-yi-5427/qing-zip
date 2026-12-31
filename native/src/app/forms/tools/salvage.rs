//! A failed full CRC check can leave a verified, unencrypted selection
//! recoverable. Carry only the original reviewed selection and name encoding.
use super::*;

fn eligible(r: &Request) -> bool {
    r.operation == "extract"
        && r.require_selection
        && !r.options.selected.is_empty()
        && r.options
            .reviewed_archive
            .as_deref()
            .is_some_and(|s| !s.is_empty())
        && Path::new(&r.path)
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
}

fn rescue(original: &Request, dest: String) -> Result<Request, String> {
    if !eligible(original) {
        return Err("原选择已失效，请重新打开压缩包。".into());
    }
    if !Path::new(&dest).is_absolute() {
        return Err("请输入新文件夹的完整路径。".into());
    }
    let mut r = request("salvage-zip", &original.path);
    r.dest = dest;
    r.require_selection = true;
    r.options.overwrite = "error".into();
    r.options.codepage = original.options.codepage;
    r.options
        .reviewed_archive
        .clone_from(&original.options.reviewed_archive);
    r.options.selected.clone_from(&original.options.selected);
    Ok(r)
}

impl Job {
    pub(in crate::app::forms) fn recoverable_selection(&self) -> Option<&Request> {
        if self.status != "失败"
            || self.progress.partial_output.is_some()
            || !(self
                .error
                .to_ascii_lowercase()
                .contains("archive crc verification failed")
                || self.error.contains("压缩包校验失败"))
        {
            return None;
        }
        let original = &self.retry.as_ref()?.0.request;
        eligible(original).then_some(original)
    }
}

impl Work {
    pub(in crate::app::forms) fn salvage_sheet(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut f = self.form(FormType::Tool("salvage"), "仅取回已选项目", "校验并取回");
        let r = self
            .job(id)
            .and_then(Job::recoverable_selection)
            .ok_or("无法重新确认选择，请重新打开压缩包。")?;
        let base = self
            .form
            .as_ref()
            .and_then(|f| f.path("dest", cx).ok())
            .unwrap_or_else(|| r.dest.clone());
        let dest = Path::new(&base)
            .join(leaf(&suggested(&r.path, "salvage")))
            .to_string_lossy()
            .into_owned();
        f.width = 610.;
        f.data = Value::from(id);
        f.ticket = Some(Box::new(request("salvage-zip", &r.path).into()));
        f.warn("整包校验失败。仅支持单卷 ZIP 的未加密条目，全部选中项校验通过后才会写入新文件夹。");
        f.pair("原包", caption(&r.path));
        f.pair("取回范围", format!("已选 {} 项", r.options.selected.len()));
        f.table(
            r.options
                .selected
                .iter()
                .take(8)
                .map(|s| (caption(leaf(s)), caption(s)))
                .collect(),
        );
        if r.options.selected.len() > 8 {
            f.note("仅列出前 8 项。");
        }
        f.values.insert("suggestion", dest.clone());
        f.field(
            "dest",
            "保存到新文件夹",
            dest,
            "指定新文件夹",
            Some(Picker::NewParent),
            cx,
        );
        f.focus = Some("dest");
        f.note("原包保留。取消后可返回常规重试。");
        self.show(f, w, cx);
        self.vacant_folder(cx);
        Ok(())
    }

    pub(super) fn rescue_request(&self, f: &Form, cx: &App) -> Result<Request, String> {
        let r = f
            .data
            .as_u64()
            .and_then(|id| self.job(id))
            .and_then(Job::recoverable_selection)
            .ok_or("原任务已失效，请重新选择。")?;
        rescue(r, f.path("dest", cx)?)
    }
}

#[cfg(test)]
mod tests {
    use super::{request, rescue};

    #[test]
    fn rescue_keeps_only_the_reviewed_selection_without_overwrite_or_secrets() {
        let mut r = request("extract", r"C:\test.zip");
        r.require_selection = true;
        r.options.selected.push("good.txt".into());
        r.smart = true;
        r.options.password = Some("fixture".into());
        r.options.overwrite = "overwrite".into();
        r.options.reviewed_conflicts = Some("approved".into());
        r.options.codepage = Some(936);
        let new = || String::from(r"C:\new");
        assert!(rescue(&r, new()).is_err());
        r.options.reviewed_archive = Some("revision".into());
        let next = rescue(&r, new()).unwrap();
        assert_eq!(next.options.selected, r.options.selected);
        assert_eq!(next.options.reviewed_archive, r.options.reviewed_archive);
        assert_eq!(next.options.codepage, Some(936));
        assert!(next.options.password.is_none() && next.options.reviewed_conflicts.is_none());
        assert_eq!(next.options.overwrite, "error");
        assert!(!next.smart && next.require_selection);
        r.require_selection = false;
        assert!(rescue(&r, new()).is_err());
    }
}
