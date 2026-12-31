//! The password book is opened only on explicit request. The list contains
//! labels and opaque handles, never decrypted passwords.
use super::*;
use desktop::password_book as vault;

/// Legacy records may lack labels; a vault can also contain different
/// credentials for archives with the same filename. Keep the original order.
fn rows(entries: Vec<qzip_core::services::VaultLabel>) -> Vec<(String, String)> {
    qing_zip::ui::vault::labels(entries.iter().map(|e| (e.id.as_str(), e.label.as_str())))
        .into_iter()
        .map(|name| (name, "••••••••".into()))
        .collect()
}

fn credential_height(rows: usize, warning: bool) -> u16 {
    // Two 46px rows fit alongside the controls and a short validation
    // message. The table itself virtualizes everything after row six.
    let extra = rows.clamp(2, 6) as u16 - 2;
    348 + (46 * extra).max(if warning { 32 } else { 0 })
}

impl Form {
    pub(in crate::app) fn vault_blocks(&self, action: &Action) -> bool {
        if !matches!(self.kind, FormType::Vault) {
            return false;
        }
        match action {
            Action::Submit | Action::Dialog("vault-fill" | "vault-delete" | "vault-reveal") => {
                self.busy
                    || self
                        .selected
                        .is_none_or(|i| i >= self.rows.len() || i >= self.sources.len())
            }
            Action::Dialog("vault-add") => self.busy,
            _ => false,
        }
    }

    pub(super) fn credential_bounds(&self) -> (u16, u16) {
        let mut rows = 0;
        let mut warning = false;
        for sheet in std::iter::successors(Some(self), |f| f.parent.as_deref()) {
            match sheet.kind {
                FormType::Vault => rows = sheet.rows.len(),
                FormType::Password(_) => {
                    warning = sheet
                        .lines
                        .iter()
                        .any(|l| matches!(l.part, Part::Warning(_)));
                    break;
                }
                _ => (),
            }
        }
        (538, credential_height(rows, warning))
    }

    pub(super) fn mask_credentials(&mut self, cx: &mut App) {
        self.flags.insert("show-password", false);
        for id in ["password", "confirm"] {
            if let Some(field) = self.fields.get(id) {
                field.update(cx, |input, cx| input.reveal(false, cx));
            }
        }
    }
}

impl Work {
    pub(crate) fn vault(&mut self, fill: bool, w: &mut Window, cx: &mut Context<Self>) {
        let mut f = self.form(
            FormType::Vault,
            if fill {
                "选择已知密码"
            } else {
                "密码本"
            },
            "",
        );
        f.flags.insert("fill", fill);
        f.width = 526.;
        self.show(f, w, cx);
        self.refresh_vault(w, cx);
    }
    fn refresh_vault(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.dialog_task(w, cx, vault::password_book_list, |v, list, _, _| {
            let f = v.form.as_mut().unwrap();
            f.lines.clear();
            f.sources.clear();
            f.rows.clear();
            f.selected = None;
            f.submit.clear();
            if list.is_empty() {
                f.text("还没有保存密码。");
                f.button(Action::Dialog("vault-add"), "添加", "plus");
            } else {
                f.sources = list.iter().map(|item| item.id.clone()).collect();
                f.table(rows(list));
                if f.checked("fill") {
                    // Opening the picker is not consent to use the first row.
                    f.submit = "使用所选密码".into();
                    f.cancel = "取消".into();
                }
                f.shortcuts([
                    (Action::Dialog("vault-add"), "添加", "plus"),
                    (Action::Dialog("vault-reveal"), "查看", "eye"),
                    (Action::Dialog("vault-delete"), "删除", "trash"),
                ]);
            }
            if f.rows.is_empty() {
                f.note("保存在本机，只使用你明确选中的密码。");
            } else {
                f.note("保存在本机。单击或用 ↑ ↓ 选择一条记录。");
            }
        });
    }
    pub(super) fn vault_action(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // Reject stale invocations as well as mouse and keyboard events.
        if self.form.as_ref().is_none_or(|f| {
            !matches!(f.kind, FormType::Vault) || f.vault_blocks(&Action::Dialog(key))
        }) {
            return Ok(());
        }
        if key == "vault-add" {
            let mut f = self.form(FormType::Tool("vault-add"), "添加密码", "保存");
            f.field("password", "密码", "", "输入已知密码", None, cx);
            f.check("show-password", "显示密码", false);
            f.check("with-label", "添加备注", false);
            f.show_when("with-label", |f| {
                f.field("label", "备注", "", "例如项目或发送者", None, cx)
            });
            f.focus = Some("password");
            self.show(f, w, cx);
            return Ok(());
        }
        let f = self.form.as_ref().ok_or("密码本已关闭。")?;
        let i = f.index()?;
        let label = f.rows[i].0.clone();
        let id = f.sources[i].clone();
        if key == "vault-delete" {
            let mut del = self.form(FormType::Tool("vault-delete"), "删除保存的密码", "删除");
            del.destructive = true;
            del.text(format!("确定从密码本删除“{label}”？此操作无法撤销。"));
            del.sources.push(id);
            self.show(del, w, cx);
            return Ok(());
        }
        self.dialog_task(
            w,
            cx,
            move || vault::password_book_get(id),
            move |v, password, w, cx| {
                if key == "vault-reveal" {
                    let mut show = v.form(FormType::Message, label, "");
                    show.field("password", "已保存密码", password, "", None, cx);
                    show.check("show-password", "显示密码", false);
                    v.show(show, w, cx);
                } else {
                    v.dismiss(w, cx);
                    if let Some(parent) = v
                        .form
                        .as_mut()
                        .filter(|p| p.fields.contains_key("password"))
                    {
                        parent.mask_credentials(cx);
                        parent.set("password", password.clone(), cx);
                        if parent.fields.contains_key("confirm") {
                            parent.set("confirm", password, cx);
                        }
                        v.field_changed("password", w, cx);
                    }
                }
            },
        );
        Ok(())
    }
    pub(super) fn submit_vault(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.form.as_ref().is_some_and(|f| f.checked("fill")) {
            self.vault_action("vault-fill", w, cx)
        } else {
            Ok(())
        }
    }
    pub(super) fn write_vault(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_mut().ok_or("密码本已关闭。")?;
        f.mask_credentials(cx);
        let id = f.sources.first().cloned().unwrap_or_default();
        let label = if f.checked("with-label") {
            f.value("label", cx)
        } else {
            String::new()
        };
        let password = f.value("password", cx);
        self.commit_dialog(
            w,
            cx,
            move || {
                if key == "vault-add" {
                    vault::password_book_save(label, password).map(|_| ())
                } else {
                    vault::password_book_delete(id)
                }
            },
            |v, _, w, cx| {
                v.dismiss(w, cx);
                v.refresh_vault(w, cx);
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::rows;
    use qzip_core::services::VaultLabel;

    #[test]
    fn credential_sheets_share_a_stable_baseline_and_stop_growing_at_six_rows() {
        for count in 0..=2 {
            assert_eq!(super::credential_height(count, false), 348);
            assert_eq!(super::credential_height(count, true), 380);
        }
        assert_eq!(super::credential_height(3, false), 394);
        assert_eq!(super::credential_height(6, false), 532);
        assert_eq!(super::credential_height(usize::MAX, true), 532);
    }

    #[test]
    fn legacy_ids_and_duplicate_labels_remain_distinguishable() {
        let labels = [
            ("legacy-key", ""),
            ("record-1", "archive.zip"),
            ("record-2", "archive.zip"),
            ("legacy-2", "  "),
        ]
        .into_iter()
        .map(|(id, label)| VaultLabel {
            id: id.into(),
            label: label.into(),
        })
        .collect();
        let rows = rows(labels);
        assert_eq!(
            rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
            [
                "legacy-key",
                "archive.zip · 1",
                "archive.zip · 2",
                "legacy-2"
            ]
        );
        assert!(rows.iter().all(|row| row.1 == "••••••••"));
        assert!(super::rows(vec![]).is_empty());
    }
}
