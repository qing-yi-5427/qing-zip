//! Keep an inner ZIP tied to the open tab and its reviewed revision.
//! The temporary filename is neither an editable source nor an output base.
use super::*;

pub(super) struct Member {
    pub tab: u64,
    pub display: String,
    pub suggestion: String,
}

fn revision(tab: &Tab) -> Result<&str, String> {
    if !matches!(tab.recovery_tool(), Some(("repair-inner", _))) {
        return Err("请重新打开单卷、无重名的内层 ZIP 或 ZIPX。".into());
    }
    tab.data
        .listing
        .archive_revision
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "请刷新后重新确认内层压缩包。".into())
}

fn propose(outer: &str, name: &str) -> String {
    // Take just the file name of the proposal. Never append a member's
    // directory (or a text rendering of the archive chain) to a user path.
    let output = suggested(leaf(name), "repair");
    let Some(leaf) = Path::new(&output).file_name() else {
        return String::new();
    };
    Path::new(outer)
        .with_file_name(leaf)
        .to_string_lossy()
        .into_owned()
}

pub(super) fn source(tab: &Tab, previous: Option<&Request>) -> Result<RepairSource, String> {
    let current = revision(tab)?;
    if let Some(prior) = previous
        && (prior.operation != "repair"
            || prior.path != tab.path
            || prior.options.reviewed_archive.as_deref() != Some(current))
    {
        return Err(qzip_core::engine::ReviewedInput::STALE.into());
    }
    let location = tab.archive_location()?;
    Ok(RepairSource {
        path: tab.path.clone(),
        revision: Some(current.to_owned()),
        codepage: previous.map_or(tab.codepage, |r| r.options.codepage),
        destination: previous.map(|r| r.dest.clone()),
        member: Some(Member {
            tab: tab.id,
            display: location.display,
            suggestion: propose(&location.outer, &tab.name),
        }),
    })
}

impl Work {
    pub(in crate::app::forms::tools) fn inner_repair_sheet(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self
            .tab()
            .filter(|_| self.browsing())
            .ok_or("请先打开内层压缩包。")?;
        self.open_repair("repair-inner", source(tab, None)?, w, cx);
        Ok(())
    }

    pub(in crate::app::forms::tools) fn inner_repair_request(
        &self,
        form: &Form,
        cx: &App,
    ) -> Result<(Request, Intent), String> {
        let tab = self
            .tabs
            .iter()
            .find(|t| Some(t.id) == form.tab && t.path == form.get("repair-source"))
            .ok_or("请重新打开内层压缩包。")?;
        let current = revision(tab)?;
        if form.get("repair-revision") != current {
            return Err(qzip_core::engine::ReviewedInput::STALE.into());
        }
        let session = tab.nested.as_ref().ok_or("内层归档会话已结束。")?.0;
        let display = tab.archive_location()?.display.into();
        let mut r = request("repair", &tab.path);
        r.dest = recovery_path(&form.path("dest", cx)?)?;
        r.options.reviewed_archive = Some(current.to_owned());
        r.options.codepage = filename_page(
            form.get("repair-codepage"),
            &form.value("repair-custom", cx),
        )?;
        r.options.password = form.credential(cx);
        Ok((r, Intent::InnerRepair { session, display }))
    }
}

#[cfg(test)]
mod tests {
    use super::propose;

    #[test]
    fn suggestion_is_always_a_sibling_of_the_physical_outer_archive() {
        for name in ["子包.zip", "a/子包.zipx", r"目录\子包.zip"] {
            assert_eq!(
                propose(r"D:\资料 › 最新\外层.7z", name),
                r"D:\资料 › 最新\子包 - 已修复.zip"
            );
        }
    }
}
