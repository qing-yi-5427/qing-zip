//! Show counts and sizes from the original listing. Slow format metadata
//! is requested separately and may only describe the same reviewed input.
use super::*;
use qing_model::Summary;

fn member_size(amount: Option<u64>, shared: bool) -> String {
    if shared {
        return "共享压缩".into();
    }
    amount.map_or_else(
        || "未知".to_owned(),
        |v| format!("{}    {v} 字节", bytes(v)),
    )
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn missing_shared_and_empty_member_sizes_are_distinct() {
    assert_eq!(member_size(None, false), "未知");
    assert_eq!(member_size(None, true), "共享压缩");
    assert_eq!(member_size(Some(0), false), "0 B    0 字节");
    assert_eq!(member_size(Some(0), true), "共享压缩");
    assert!(member_size(Some(9007199254740993), false).ends_with("9007199254740993 字节"));
}

impl Form {
    pub(in crate::app::forms) fn property_subject(&mut self, path: &str, nested: Option<&str>) {
        if let Some(name) = nested {
            self.pair("内层压缩包", caption(name));
        } else {
            self.pair("压缩包路径", caption(path));
        }
    }

    pub(in crate::app::forms) fn property_totals(&mut self, s: Summary) {
        self.section("包含的归档条目");
        self.pair(
            "文件",
            format!("{} 个文件，{} 个显式文件夹", s.files, s.directories),
        );
        self.pair("已知大小", format!("{} 字节", s.bytes));
        if s.unknown > 0 {
            self.note(format!("另有 {} 个文件大小未知。", s.unknown));
        }
        self.pair("加密项", s.encrypted.to_string());
    }
}

impl Work {
    pub(super) fn archive_properties(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match self.reviewed("archive-properties") {
            Ok(request) => self.start(request.into(), Intent::Details, w, cx),
            Err(error) => {
                let mut f = self.form(FormType::Message, "压缩包属性", "");
                let Some(tab) = self.tab().filter(|tab| !tab.stale && !tab.pending) else {
                    return Err(error);
                };
                f.property_subject(&tab.path, tab.nested.as_ref().map(|_| tab.name.as_str()));
                f.property_totals(tab.browser().all_summary());
                f.warn(error);
                self.show(f, w, cx);
            }
        }
        Ok(())
    }

    pub(super) fn member_properties(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut f = self.form(FormType::Message, "所选项目属性", "");
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        if tab.pending || tab.stale {
            return Err("目录正在更新或已失效，请先刷新。".into());
        }
        f.property_subject(&tab.path, tab.nested.as_ref().map(|_| tab.name.as_str()));
        let b = tab.browser();
        b.check_paths()?;
        if b.selection_len() == 0 {
            return Err("请选择要查看属性的项目。".into());
        }
        if let Ok(r) = tab.one() {
            f.pair("名称", caption(r.leaf));
            f.pair("包内路径", caption(r.name));
            if let Some(entry) = r.entry {
                if !r.is_dir {
                    f.pair("大小", member_size(r.size, false));
                    f.pair("压缩后", member_size(r.packed_size, r.shared_compression()));
                    f.pair("加密", if entry.encrypted { "是" } else { "否" });
                }
                for (label, value) in [
                    ("方法", &entry.method),
                    ("CRC", &entry.crc),
                    ("属性", &entry.attributes),
                    ("注释", &entry.comment),
                ] {
                    if !value.is_empty() {
                        f.pair(label, caption(value));
                    }
                }
                for (label, value) in [
                    ("修改时间", &entry.modified),
                    ("创建时间", &entry.created),
                    ("访问时间", &entry.accessed),
                ] {
                    if !value.is_empty() {
                        let local = qing_model::display_time(value);
                        f.pair(
                            label,
                            if &local == value {
                                local
                            } else {
                                format!("{local}\n原始    {}", caption(value))
                            },
                        );
                    }
                }
            }
        }
        let b = b.clone();
        let technical = self.reviewed("archive-properties");
        self.show(f, w, cx);
        self.dialog_task(
            w,
            cx,
            move || {
                Ok((
                    b.summary(),
                    b.entries().iter().any(qing_model::shared_compression),
                ))
            },
            move |v, (summary, shared), w, cx| {
                let f = v.form.as_mut().unwrap();
                f.property_totals(summary);
                if !shared {
                    return;
                }
                let mut request = match technical {
                    Ok(request) => request,
                    Err(reason) => {
                        f.warn(reason);
                        return;
                    }
                };
                let control = qzip_core::engine::JobControl::new();
                f.cancel_task = Some(control.cancelled.clone());
                request.options.control = Some(control);
                v.dialog_task(
                    w,
                    cx,
                    move || {
                        let receipt = qzip_core::operations::execute(request)?;
                        receipt["source_bytes"]
                            .as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| "未返回压缩包的实际大小。".to_owned())
                    },
                    |v, bytes, _, _| {
                        let f = v.form.as_mut().unwrap();
                        f.cancel_task = None;
                        f.pair("整包大小", format!("{bytes} 字节"));
                    },
                );
            },
        );
        Ok(())
    }
}
