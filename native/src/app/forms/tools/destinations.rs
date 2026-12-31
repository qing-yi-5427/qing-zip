//! Derive a proposed name immediately, then check for a vacant directory
//! away from the renderer. The engine still requires an entirely new target.
use super::*;

pub(super) fn suggested(path: &str, kind: &str) -> String {
    let path = entered_path(path);
    if path.is_empty() {
        return String::new();
    }
    let p = Path::new(path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("archive");
    match kind {
        "repair" => p.with_file_name(format!("{stem} - 已修复.zip")),
        "rar" => p.with_file_name(format!("{stem}-恢复")),
        "repack" => p.with_file_name(format!("{stem}-解包")),
        "salvage" => p.with_file_name(format!("{stem}-取回")),
        "join" => p.with_file_name(stem),
        _ => return parent(path),
    }
    .to_string_lossy()
    .into_owned()
}

fn in_parent(name: &str, picked: &str) -> String {
    if picked.is_empty() || name.is_empty() {
        return name.to_owned();
    }
    Path::new(picked)
        .join(leaf(name))
        .to_string_lossy()
        .into_owned()
}

impl Work {
    pub(in crate::app::forms) fn choose_recovery_parent(
        &mut self,
        folder: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = &mut self.form else { return };
        let FormType::Tool(tool @ ("rar" | "repack" | "salvage")) = f.kind else {
            return;
        };
        let current = f.value("dest", cx);
        let automatic = current.is_empty() || f.get("suggestion") == current;
        let name = if automatic && tool == "rar" {
            let path = f.value("path", cx);
            suggested(if path.is_empty() { "RAR" } else { &path }, tool)
        } else if automatic {
            f.ticket
                .as_ref()
                .map(|t| suggested(&t.request.path, tool))
                .unwrap_or_default()
        } else {
            current
        };
        let dest = in_parent(&name, folder);
        f.values.insert("picked-parent", folder.to_owned());
        f.projection += 1;
        f.set("dest", dest.clone(), cx);
        if automatic {
            f.values.insert("suggestion", dest);
            self.vacant_folder(cx);
        }
    }

    pub(in crate::app::forms) fn suggest_tool(
        &mut self,
        tool: Key,
        key: Key,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = &mut self.form else { return };
        if key == "dest" && matches!(tool, "rar" | "repack" | "salvage") {
            f.projection += 1;
            f.folder_check = None;
            return;
        }
        if key != "path" || !matches!(tool, "manifest" | "split" | "join" | "repair" | "rar") {
            return;
        }
        if tool == "repair" {
            f.reset_repair_source(cx);
        }
        if matches!(tool, "repair" | "rar")
            && let Some(field) = f.fields.get("password")
        {
            field.update(cx, |input, cx| {
                if !input.value().is_empty() {
                    input.set("", cx);
                }
                input.reveal(false, cx);
            });
            f.flags.insert("show-password", false);
        }
        let current = f.value("dest", cx);
        if current.is_empty() || current == f.get("suggestion") {
            let name = suggested(&f.value("path", cx), tool);
            let dest = in_parent(&name, f.get("picked-parent"));
            f.values.insert("suggestion", dest.clone());
            f.set("dest", dest, cx);
            if tool == "rar" {
                self.vacant_folder(cx);
            }
        }
    }

    pub(super) fn vacant_folder(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self
            .form
            .as_mut()
            .filter(|f| matches!(f.kind, FormType::Tool("rar" | "repack" | "salvage")))
        else {
            return;
        };
        f.projection += 1;
        f.folder_check = None;
        let (id, epoch) = (f.id, f.projection);
        let proposed = f.get("suggestion").to_owned();
        if !Path::new(&proposed).is_absolute() {
            return;
        }
        f.folder_check = Some(cx.spawn(async move |this, cx| {
            Timer::after(Duration::from_millis(110)).await;
            let current = this
                .update(cx, |work, _| {
                    work.form
                        .as_ref()
                        .is_some_and(|f| f.id == id && f.projection == epoch && !f.busy)
                })
                .unwrap_or(false);
            if !current {
                return;
            }
            let path = proposed.clone();
            let Some(free) = cx
                .background_executor()
                .spawn(async move { desktop::deep_extract::suggest_recovery_folder(path) })
                .await
            else {
                return;
            };
            if free == proposed {
                return;
            }
            let _ = this.update(cx, |work, cx| {
                let Some(f) = work.form.as_mut().filter(|f| {
                    f.id == id
                        && f.projection == epoch
                        && !f.busy
                        && !f.writing
                        && f.error.is_empty()
                }) else {
                    return;
                };
                if let Some(field) = f.fields.get("dest")
                    && field.update(cx, |input, cx| input.suggest(&proposed, &free, cx))
                {
                    f.values.insert("suggestion", free);
                    f.edited();
                    cx.notify();
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{in_parent, suggested};

    #[test]
    fn preserve_the_chosen_parent_for_each_new_source() {
        assert_eq!(
            suggested(r#""C:\tmp\book.zipx""#, "repair"),
            r"C:\tmp\book - 已修复.zip"
        );
        assert_eq!(suggested(r"C:\tmp\book.rar", "repack"), r"C:\tmp\book-解包");
        let name = suggested(r"C:\tmp\book.part1.rar", "rar");
        assert_eq!(in_parent(&name, r"D:\read"), r"D:\read\book.part1-恢复");
        assert_eq!(in_parent("", r"D:\read"), "");
        assert_eq!(
            suggested(r"C:\tmp\bundle.zip.001", "join"),
            r"C:\tmp\bundle.zip"
        );
    }
}
