use super::*;
use qing_zip::{batch::window as batch, compression::number, files};
mod destinations;
mod digests;
mod help;
use destinations::suggested;
mod repack;
mod repair;
mod salvage;
mod storage;

// The engine uses the binary exponent of the dictionary size in bytes.
// Keep the parameter list and the recorded run on the same exact units.
pub(super) fn dictionary_label(log: u64) -> Option<String> {
    match log {
        18..=19 => Some(format!("{} KiB", 1_u64 << (log - 10))),
        20..=28 => Some(format!("{} MiB", 1_u64 << (log - 20))),
        _ => None,
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn dictionary_labels_use_binary_units_with_exact_bounds() {
    assert_eq!(dictionary_label(17), None);
    assert_eq!(dictionary_label(18).as_deref(), Some("256 KiB"));
    assert_eq!(dictionary_label(19).as_deref(), Some("512 KiB"));
    assert_eq!(dictionary_label(20).as_deref(), Some("1 MiB"));
    assert_eq!(dictionary_label(24).as_deref(), Some("16 MiB"));
    assert_eq!(dictionary_label(28).as_deref(), Some("256 MiB"));
    assert_eq!(dictionary_label(29), None);
    assert_eq!(dictionary_label(u64::MAX), None);
}

fn recovery_path(path: &str) -> Result<String, String> {
    // Relative inputs must resolve against the workbench, even when the
    // worker is started in a different directory.
    std::path::absolute(path)
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok())
        .ok_or_else(|| "请检查来源和保存位置是否有效。".into())
}

impl Work {
    pub(crate) fn tool(
        &mut self,
        tool: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.page == Page::Tools
            && self
                .filters
                .as_ref()
                .is_some_and(|f| f.tools.read(cx).focused(w))
        {
            w.focus(&self.root);
            self.find_focused = false;
        }
        let tab = self.tab().filter(|_| self.browsing());
        let path = tab.map_or_else(String::new, |t| t.path.clone());
        match tool {
            "files" => {
                let init = if let Some(t) = tab {
                    let location = t.archive_location()?;
                    let lease = t
                        .nested
                        .as_ref()
                        .map(|(id, _)| desktop::nested::hold(*id))
                        .transpose()?;
                    Some(files::ArchiveLocation {
                        lease,
                        browser: t.browser().clone(),
                        path: t.path.clone(),
                        display_path: location.display,
                        password: t.password.clone(),
                        codepage: t.codepage,
                        revision: if t.pending || t.stale {
                            None
                        } else {
                            t.data.listing.archive_revision.clone()
                        },
                        editable: t.editable(),
                    })
                } else {
                    None
                };
                files::open(init, self.t, cx).map_err(|e| e.to_string())?;
            }
            "volume-create" => self.show_volume_create(w, cx),
            "batch" | "deep-batch" => {
                let inputs = self
                    .tabs
                    .iter()
                    .filter(|t| t.nested.is_none() && !t.pending && !t.stale)
                    .map(|t| t.path.clone())
                    .collect();
                if tool == "deep-batch" {
                    batch::open_deep(inputs, self.t, &self.prefs, cx)
                } else {
                    batch::open_with_preferences(inputs, self.t, &self.prefs, cx)
                }
                .map_err(|e| e.to_string())?;
            }
            "vault" => self.vault(false, w, cx),
            "profiles" => self.profile_sheet("profiles", w, cx)?,
            "sessions" => self.sessions(w, cx),
            "copies" | "recovery" => self.recovery_list(tool, w, cx),
            "capabilities" => {
                self.start(request("capabilities", "").into(), Intent::Details, w, cx)
            }
            "repair" | "rar" if tab.is_some_and(Tab::numbered) => {
                return Err("归档含重名条目，请先编号解压并核对文件。".into());
            }
            "repair-inner" => self.inner_repair_sheet(w, cx)?,
            "repair" | "rar" => self.repair_sheet(tool, path, w, cx),
            "hash" => self.hash_sheet(path, w, cx),
            "benchmark" => {
                let mut f = self.form(FormType::Tool(tool), "LZMA 性能测试", "开始测试");
                let threads = std::thread::available_parallelism()
                    .map(|n| n.get().min(256))
                    .unwrap_or(2);
                f.field(
                    "threads",
                    "线程数",
                    threads.to_string(),
                    "1 – 256",
                    None,
                    cx,
                );
                f.choice(
                    "dictionary",
                    "字典大小",
                    (18..=28)
                        .filter_map(|v| Some((v.to_string(), dictionary_label(v)?)))
                        .collect(),
                    "24",
                );
                f.field("iterations", "轮数", "1", "1 – 20", None, cx);
                f.note("使用引擎生成的数据测试压缩与解压。运行时会占用处理器与内存。");
                self.show(f, w, cx);
            }
            "limits" => {
                let draft = self
                    .form
                    .as_ref()
                    .filter(|p| matches!(p.kind, FormType::Extract));
                let current = draft
                    .and_then(|p| p.ticket.as_deref())
                    .and_then(|t| t.request.deep.as_ref())
                    .unwrap_or(&self.prefs.deep_limits)
                    .clone();
                let action = if draft.is_some() { "应用" } else { "保存" };
                let note = match draft {
                    Some(p) if p.checked("remember") && !p.checked("recycle") => {
                        "应用于本次解压。保留“记住解压方式和完成选项”并完整解压成功后，才会设为默认。"
                    }
                    Some(_) => "应用于本次解压，不会立即修改默认限制。",
                    None => "保存为默认限制，后续快捷深度解压也会使用。",
                };
                let mut f = self.form(FormType::Tool(tool), "深度解压限制", action);
                f.note(note);
                f.note("从第一个压缩包开始累计，内层包和重试计入解码量。");
                f.limits(&current, cx);
                self.show(f, w, cx);
            }
            "manifest" | "split" | "join" | "repack" => {
                let title = match tool {
                    "manifest" => "核对 SHA-256 清单",
                    "split" => "分割文件",
                    "join" => "合并文件",
                    _ => "解压后重新打包",
                };
                let mut f = self.form(
                    FormType::Tool(tool),
                    title,
                    if tool == "repack" {
                        "完整解压"
                    } else {
                        "开始"
                    },
                );
                if tool == "repack" {
                    self.prepare_repack(&mut f, cx)?;
                } else {
                    let name = match tool {
                        "manifest" => "清单文件",
                        "join" => "首卷 .001",
                        _ => "来源文件",
                    };
                    f.field("path", name, &path, "请选择文件", Some(Picker::File), cx);
                }
                if tool == "split" {
                    f.field("size", "每块大小", "100", "正整数", None, cx);
                    f.choice(
                        "unit",
                        "单位",
                        options(&[
                            ("1", "字节"),
                            ("1024", "KiB"),
                            ("1048576", "MiB"),
                            ("1073741824", "GiB"),
                        ]),
                        "1048576",
                    );
                    f.note("在保存位置下创建独立的 .parts 文件夹，同时写入校验清单。");
                } else if tool == "join" {
                    f.field(
                        "size",
                        "原始总字节数",
                        "",
                        "可选，用于检查是否缺卷",
                        None,
                        cx,
                    );
                    f.note("从 .001 开始合并。有清单时校验每个分块及完整文件。");
                }
                let name = match tool {
                    "manifest" => "核对目录",
                    "join" => "输出文件",
                    "repack" => "新目录",
                    _ => "保存到",
                };
                let dest = suggested(&path, tool);
                f.values.insert("suggestion", dest.clone());
                f.field(
                    "dest",
                    name,
                    dest,
                    "选择或输入路径",
                    Some(match tool {
                        "join" => Picker::Combined,
                        "repack" => Picker::NewParent,
                        _ => Picker::Destination,
                    }),
                    cx,
                );
                f.focus = Some(if tool == "repack" {
                    "dest"
                } else if path.is_empty() {
                    "path"
                } else if tool == "split" {
                    "size"
                } else {
                    "dest"
                });
                self.show(f, w, cx);
                if tool == "repack" {
                    self.vacant_folder(cx);
                }
            }
            "help" | "about" | "updates" => self.information(tool, w, cx),
            "editor" | "shell" | "associations" => {
                qing_zip::integration::open(
                    tool,
                    self.t,
                    &self.prefs,
                    self.store.shared().ok(),
                    cx,
                )
                .map_err(|e| e.to_string())?;
            }
            "latest-batch" => {
                batch::open_latest(self.t, &self.prefs, cx).map_err(|e| e.to_string())?
            }
            _ => return Err("此工具当前不可用。".into()),
        }
        Ok(())
    }
    pub(super) fn submit_tool(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("工具窗口已关闭。")?;
        let mut intent = Intent::Details;
        let r = match key {
            "vault-add" | "vault-delete" => return self.write_vault(key, w, cx),
            "save-profile" | "replace-profile" | "load-profile" | "profiles" => {
                return self.change_profile(key, w, cx);
            }
            "copies" | "recovery" | "recycle-recovery" => return self.storage_submit(key, w, cx),
            "limits" => {
                let mut limits = f.read_limits(cx)?;
                limits.dedicated_output = false;
                if let Some(parent) = self.form.as_mut().and_then(|f| f.parent.as_deref_mut()) {
                    if !matches!(parent.kind, FormType::Extract) {
                        return Err("请先返回解压窗口。".into());
                    }
                    let ticket = parent.ticket.as_deref_mut().ok_or("找不到归档。")?;
                    ticket.request.deep = Some(limits);
                    parent.edited();
                } else {
                    // A running job must not undo a later Settings edit.
                    self.last_extraction_choice = self.id();
                    self.prefs.deep_limits = limits;
                    self.save();
                }
                self.dismiss(w, cx);
                return Ok(());
            }
            "hash" => {
                let mut r = request("checksum-files", "");
                r.inputs = f.sources.clone();
                r.hashes = f
                    .algorithms
                    .iter()
                    .filter(|a| a.1)
                    .map(|a| a.0.clone())
                    .collect();
                if r.inputs.is_empty() {
                    return Err("请选择校验来源。".into());
                }
                if r.hashes.is_empty() {
                    return Err("请选择至少一种算法。".into());
                }
                intent = Intent::Checksums(f.value("expected", cx));
                r
            }
            "salvage" => self.rescue_request(f, cx)?,
            "repair-inner" => {
                let (r, source) = self.inner_repair_request(f, cx)?;
                intent = source;
                r
            }
            "manifest" | "repair" | "rar" | "split" | "join" => {
                let op = match key {
                    "manifest" => "checksum-manifest",
                    "split" => "file-split",
                    "join" => "file-combine",
                    "rar" => "repair-rar",
                    _ => "repair",
                };
                let mut r = request(op, &f.path("path", cx)?);
                r.dest = f.path("dest", cx)?;
                if matches!(key, "repair" | "rar") {
                    r.path = recovery_path(&r.path)?;
                    r.dest = recovery_path(&r.dest)?;
                }
                r.options.password = f.credential(cx);
                if matches!(key, "repair" | "rar") {
                    self.review_recovery_input(key, f, &mut r, cx)?;
                }
                if key == "split" {
                    let multiplier = f
                        .get("unit")
                        .parse::<u64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or("分块单位无效。")?;
                    r.max_bytes = Some(
                        number(&f.value("size", cx), "每块大小", 1, u64::MAX / multiplier)?
                            .ok_or("请输入分块大小。")?
                            * multiplier,
                    );
                }
                if key == "join" {
                    r.max_bytes = number(&f.value("size", cx), "原始大小", 0, u64::MAX)?;
                }
                r
            }
            "benchmark" => {
                let mut r = request("benchmark", "");
                r.benchmark = Some(qzip_core::engine::benchmark::Options {
                    threads: number(&f.value("threads", cx), "线程数", 1, 256)?
                        .ok_or("请输入线程数。")? as u32,
                    dictionary_log: f
                        .get("dictionary")
                        .parse()
                        .map_err(|_| "请选择字典大小。")?,
                    iterations: number(&f.value("iterations", cx), "轮数", 1, 20)?
                        .ok_or("请输入轮数。")? as u32,
                });
                r
            }
            "preview-extract" => return self.submit_preview_extraction(w, cx),
            "repack" => {
                let mut r = f.ticket.as_ref().ok_or("文件已失效。")?.request.clone();
                r.dest = f.path("dest", cx)?;
                self.review_repack(f, &mut r, cx)?;
                intent = Intent::Repack;
                r
            }
            _ => return Err("请重新打开工具。".into()),
        };
        let return_to_search = f.return_to_tool_search;
        self.done(w, cx);
        let first = self.next_id;
        self.start(r.into(), intent, w, cx);
        if return_to_search {
            self.keep_tool_search(first);
        }
        Ok(())
    }
    pub(in crate::app::forms) fn tool_action(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match key {
            "homepage" | "release-history" | "releases" => {
                if isolated() {
                    return Err("隔离测试不会打开系统浏览器。".into());
                }
                let page = match key {
                    "homepage" => desktop::updates::Page::Website,
                    "release-history" => desktop::updates::Page::History,
                    _ => desktop::updates::Page::Releases,
                };
                self.background(
                    w,
                    cx,
                    move || desktop::updates::open_update_page(page),
                    |_, _, _, _| {},
                );
            }
            "open-recovery" => self.open_recovery(w, cx)?,
            _ => return Err("请先选择一个可用操作。".into()),
        }
        Ok(())
    }
}
