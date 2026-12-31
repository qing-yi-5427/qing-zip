use super::*;
mod capabilities;
mod checksum;

pub(super) fn plain(f: &Form) -> (String, Option<usize>) {
    let mut text = f.title.clone();
    let mut pending_at = None;
    for line in &f.lines {
        if !f.visible(line) {
            continue;
        }
        match &line.part {
            Part::Outcome(_, headline) => text.push_str(&format!("\r\n状态    {headline}")),
            Part::Formats(name, items) => {
                text.push_str(&format!("\r\n{name}    {}", items.join("、")))
            }
            Part::Pair(name, value) => text.push_str(&format!("\r\n{name}    {value}")),
            Part::Text(s)
            | Part::Preformatted(s)
            | Part::Warning(s)
            | Part::Note(s)
            | Part::Section(s) => text.push_str(&format!("\r\n{s}")),
            Part::Table(_) if matches!(f.extraction_receipt, Some(Records::Separate(_))) => {
                pending_at = Some(text.len());
            }
            Part::Table(_) => {
                for (name, value) in &f.rows {
                    text.push_str(&format!("\r\n{name}\r\n{value}"));
                }
            }
            _ => {}
        }
    }
    (text, pending_at)
}
fn property_value(key: &str, raw: &str) -> String {
    match (key, raw) {
        ("Solid" | "Multivolume" | "Encrypted", "+") => "是".into(),
        ("Solid" | "Multivolume" | "Encrypted", "-") => "否".into(),
        ("Physical Size" | "Total Physical Size" | "Offset" | "Tail Size" | "Headers Size", _)
            if raw.parse::<i128>().is_ok() =>
        {
            format!("{raw} 字节")
        }
        _ => caption(raw),
    }
}

fn prop(key: &str) -> &str {
    match key {
        "Type" => "格式",
        "Method" => "方法",
        "Solid" => "固实",
        "Encrypted" => "加密",
        "Multivolume" => "分卷",
        "Physical Size" => "物理大小",
        "Total Physical Size" => "总物理大小",
        "Tail Size" => "尾部大小",
        "Headers Size" => "头部大小",
        "Blocks" => "块数",
        "Volumes" => "卷数",
        "Offset" => "偏移",
        "Characteristics" => "特征",
        other => other,
    }
}

fn benchmark(v: &Value) -> Option<(f64, String, String, &str)> {
    let metric = |s: &Value| {
        Some(format!(
            "{} KiB/s    CPU {}%    {} MIPS",
            s["speed_kib_s"].as_u64()?,
            s["cpu_percent"].as_u64()?,
            s["rating_mips"].as_u64()?
        ))
    };
    Some((
        v["elapsed_seconds"].as_f64()?,
        metric(&v["compressing"])?,
        metric(&v["decompressing"])?,
        v["engine_report"].as_str()?,
    ))
}

pub(super) fn append(f: &mut Form, j: &Job, cx: &mut Context<Work>) {
    let v = &j.receipt;
    match j.operation.as_str() {
        "archive-properties" => {
            if v["partial"] == true {
                f.warn("只读取到部分属性。");
            }
            if let Some(bytes) = v["source_bytes"].as_str() {
                f.pair("当前文件大小", format!("{bytes} 字节"));
            }
            for (i, layer) in v["layers"].as_array().into_iter().flatten().enumerate() {
                f.section(format!("第 {} 层", i + 1));
                let Some(fields) = layer["fields"].as_object() else {
                    continue;
                };
                if let Some(format) = fields.get("Type").and_then(Value::as_str) {
                    f.pair(prop("Type"), caption(format));
                }
                for (key, value) in fields {
                    if key != "Type"
                        && let Some(raw) = value.as_str()
                    {
                        f.pair(prop(key), property_value(key, raw));
                    }
                }
            }
        }
        "checksum" | "checksum-files" => {
            f.flags.insert("hash-report", true);
            let checksum::Report { rows, warning } = checksum::report(v, &j.compare);
            if rows.is_empty() {
                if j.status == "已完成" {
                    f.text("没有可计算的普通文件。");
                }
            } else {
                let count = checksum::count(v);
                if count == 1 {
                    f.field(
                        "compare-result",
                        "比对校验值",
                        &j.compare,
                        "粘贴摘要或清单行，即时比对",
                        None,
                        cx,
                    );
                    f.flags.insert("compare-warning", warning.is_some());
                    f.show_when("compare-warning", |f| f.warn(warning.unwrap_or_default()));
                } else {
                    f.pair("已校验", format!("{count} 个文件"));
                    if let Some(warning) = warning {
                        f.warn(warning);
                    }
                }
                f.table(rows);
                f.selected = Some(0);
                f.shortcuts([
                    (Action::Dialog("hash-copy"), "复制选中的值", "copy"),
                    (Action::Dialog("hash-copy-all"), "复制全部结果", "list"),
                ]);
            }
        }
        "checksum-manifest" => {
            f.flags.insert("manifest-report", true);
            if let Some(entries) = &j.manifest {
                let issues = entries.len(true) > 0;
                f.pair("清单结果", entries.summary().to_owned());
                f.flags.insert("issues", issues);
                if issues {
                    f.show_when("issues", |f| {
                        f.shortcuts([(Action::Dialog("hash-filter"), "显示全部", "list")])
                    });
                    f.show_when("all-lines", |f| {
                        f.shortcuts([(Action::Dialog("hash-filter"), "仅看问题", "list")])
                    });
                }
                f.manifest = Some(entries.clone());
                f.add(Part::Table(RowText::Literal));
            }
        }
        "file-combine" | "file-split" => {
            if let Some(hash) = v["sha256"].as_str() {
                f.pair("SHA-256", hash);
            }
            if v["verified_manifest"] == true {
                f.text("已按清单校验各分块和合并文件。");
            }
            if v["verified_manifest"] == false {
                f.warn("未提供清单，不能证明最后一卷完整。");
            }
        }
        "benchmark" => {
            // Cancellation, failed launch and failed decoding do not
            // constitute a partial score.
            let Some((elapsed, compress, decompress, report)) = benchmark(v) else {
                if j.status == "已完成" {
                    f.warn("未收到完整的基准测试结果。");
                }
                return;
            };
            let p = &v["parameters"];
            if let (Some(threads), Some(log), Some(rounds)) = (
                p["threads"].as_u64(),
                p["dictionary_log"].as_u64(),
                p["iterations"].as_u64(),
            ) && let Some(size) = tools::dictionary_label(log)
            {
                f.pair(
                    "参数",
                    format!("{threads} 线程    {size} 字典    {rounds} 轮"),
                );
            }
            f.pair("耗时", format!("{elapsed:.2} 秒"));
            f.pair("压缩", compress);
            f.pair("解压", decompress);
            f.check("raw-benchmark", "引擎报告", false);
            f.show_when("raw-benchmark", |f| {
                f.add(Part::Preformatted(report.into()))
            });
        }
        "capabilities" if v["engine"].is_object() => capabilities::append(f, v),
        "repair" | "repair-rar" => recovery::append(f, j),
        "create" if !j.creation.as_ref().is_some_and(|c| c.group()) => {
            if let Some(outputs) = v["outputs"].as_array().filter(|a| a.len() > 1) {
                f.table_with(
                    outputs
                        .iter()
                        .enumerate()
                        .map(|(i, s)| {
                            (
                                format!("第 {} 卷", i + 1),
                                caption(s.as_str().unwrap_or_default()),
                            )
                        })
                        .collect(),
                    RowText::Location,
                );
                f.selected = Some(0);
                if let Some(receipt) = j
                    .creation
                    .as_ref()
                    .and_then(|c| c.series.items.first())
                    .and_then(|i| i.receipt())
                    .filter(|r| r.openable().is_some() && r.outputs.len() == outputs.len())
                {
                    f.sources = receipt.outputs.clone();
                    f.button(
                        Action::Dialog("creation-location"),
                        "查看所选文件位置",
                        "folder",
                    );
                }
            }
        }
        "create" => {}
        _ => records::attach(f, &j.receipt, false),
    }
}

impl Work {
    pub(super) fn copy_report(
        &self,
        form: &Form,
        mut text: String,
        pending_at: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let owner = form.id;
        let manifest = form.manifest.clone();
        let records = form
            .extraction_receipt
            .as_ref()
            .map(|r| Arc::clone(r.source()));
        let only = form.checked("issues");
        let generation = clipboard::reserve(self.hwnd, cx)?;
        self.background(
            w,
            cx,
            move || {
                if let Some(rows) = manifest {
                    rows.append_to(&mut text, only);
                }
                if let Some(v) = records {
                    RecordRows::new(&v).append_to(&mut text, pending_at);
                }
                Ok(generation.prepare_text(text))
            },
            move |v, prepared, _, cx| {
                if !generation.current(cx) {
                    return;
                }
                if !v.form.as_ref().is_some_and(|f| {
                    f.id == owner
                        && f.checked("issues") == only
                        && f.data
                            .as_u64()
                            .and_then(|id| v.job(id))
                            .is_some_and(|job| Records::current(f, &job.receipt))
                }) {
                    v.notify("任务视图已改变，未复制任务详情。", cx);
                    return;
                }
                match prepared.and_then(|text| text.publish(v.hwnd, cx)) {
                    Ok(()) => v.announce_form("已复制任务详情", cx),
                    Err(error) => v.error(error, cx),
                }
            },
        );
        Ok(())
    }

    // A single file has a bounded number of digest rows. Editing the reference
    // recomputes only those verdicts and never schedules another disk read.
    pub(in crate::app::forms) fn compare_result(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(f) = self
            .form
            .as_mut()
            .filter(|f| f.fields.contains_key("compare-result"))
        else {
            return;
        };
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) else {
            return;
        };
        if checksum::count(&job.receipt) != 1 {
            return;
        }
        job.compare = f.value("compare-result", cx);
        let result = checksum::report(&job.receipt, &job.compare);
        f.rows = result.rows;
        f.flags.insert("compare-warning", result.warning.is_some());
        if let Some(Line {
            part: Part::Warning(s),
            ..
        }) = f
            .lines
            .iter_mut()
            .find(|l| l.when == Some(("compare-warning", true)))
        {
            *s = result.warning.unwrap_or_default();
        }
    }

    pub(in crate::app::forms) fn report_action(
        &mut self,
        key: Key,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_mut().ok_or("报告已关闭。")?;
        let job = self
            .jobs
            .iter()
            .find(|j| Some(j.id) == f.data.as_u64())
            .ok_or("任务已清除。")?;
        if key == "hash-copy" || key == "hash-copy-all" {
            if !f.checked("hash-report") {
                return Err("请先打开校验结果。".into());
            }
            let (value, notice) = if key == "hash-copy-all" {
                (checksum::plain(&job.receipt), "已复制全部校验结果")
            } else {
                (f.rows[f.index()?].1.clone(), "已复制校验值")
            };
            clipboard::write_text(value, self.hwnd, cx)?;
            self.announce_form(notice, cx);
        } else {
            if f.manifest.is_none() {
                return Err("清单为空。".into());
            }
            let only = !f.checked("issues");
            f.flags.insert("issues", only);
            f.flags.insert("all-lines", !only);
            f.selected = None;
            f.sources_scroll = Default::default();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{benchmark, property_value};
    use serde_json::json;

    #[test]
    fn properties_keep_exact_bytes_offsets_and_unknown_flags() {
        assert_eq!(
            property_value("Physical Size", "9007199254740993"),
            "9007199254740993 字节"
        );
        assert_eq!(property_value("Offset", "-4"), "-4 字节");
        assert_eq!(property_value("Encrypted", "-"), "否");
        assert_eq!(property_value("Solid", "+"), "是");
        assert_eq!(property_value("Multivolume", "?"), "?");
        assert_eq!(property_value("Method", "Store"), "Store");
    }

    #[test]
    fn missing_or_cancelled_reports_cannot_create_numeric_scores() {
        assert!(benchmark(&json!(null)).is_none());
        assert!(benchmark(&json!({"cancelled":true})).is_none());
        let metric = json!({"speed_kib_s":13000,"cpu_percent":96,"rating_mips":11524});
        let mut data =
            json!({"elapsed_seconds":1.04,"engine_report":"Avr: ...","compressing":metric});
        assert!(benchmark(&data).is_none());
        data["decompressing"] = metric;
        assert_eq!(
            benchmark(&data).unwrap().1,
            "13000 KiB/s    CPU 96%    11524 MIPS"
        );
    }
}
