//! Match the reviewed scope without walking paths again on the UI thread.
//! Protected headers always take precedence over individual member flags.
use super::*;

fn required(browser: &Browser, header: Option<bool>, range: &str) -> bool {
    if header != Some(false) {
        return true;
    }
    match range {
        "all" => browser.archive_has_encrypted_members(),
        "folder" => browser.folder_has_encrypted_members(),
        "selection" if browser.selection_len() > 0 => browser.selection_has_encrypted_members(),
        _ => true,
    }
}

fn constrain(req: &mut Request, required: bool, manual_root: bool) {
    if !required && !manual_root {
        req.options.password = None;
        req.password_id = None;
    }
    // The engine independently validates the full listing and all selected
    // entries. A stale or ambiguous selection must never broaden the scope.
    req.allow_unencrypted_projection =
        req.operation == "extract" && req.require_selection && !required && !manual_root;
}

// A preview can advance across folders without changing the browser selection.
// Only the reviewed member and the archive header describe this projection.
fn preview_scope(req: &mut Request, header: Option<bool>, encrypted: bool) {
    let single = matches!(req.options.selected.as_slice(), [name] if !name.is_empty());
    constrain(req, header != Some(false) || encrypted || !single, false);
}

impl Tab {
    pub(in crate::app::forms) fn scope_preview_password(&self, req: &mut Request, encrypted: bool) {
        preview_scope(req, self.data.listing.header_encrypted, encrypted);
    }

    pub(super) fn password_required(&self, range: &str) -> bool {
        required(self.browser(), self.data.listing.header_encrypted, range)
    }

    pub(in crate::app) fn scope_password(&self, req: &mut Request, range: &str) {
        constrain(req, self.password_required(range), false);
    }
}

impl Form {
    pub(super) fn extraction_password(&mut self, remember: bool, cx: &mut App) {
        self.show_when("optional-password", |f| {
            f.check("manual-root", "输入当前根包的密码", false);
        });
        self.show_when("deep-password", |f| {
            f.note("密码仅用于当前根包，遇到加密的内层包时需单独确认。");
        });
        self.show_when("password-visible", |f| {
            f.password(String::new(), false, cx);
            f.check("remember-password", "成功解压后记住用过的密码", remember);
        });
    }

    pub(super) fn apply_extraction_password(
        &self,
        tab: &Tab,
        ticket: &mut Ticket,
        cx: &App,
    ) -> Result<(), String> {
        let need = tab.password_required(self.get("range"));
        let manual = !need && self.checked("deep") && self.checked("manual-root");
        if self.checked("password-visible") != (need || manual) {
            return Err("解压范围已变化，请重新确认密码选项。".into());
        }
        let req = &mut ticket.request;
        req.options.password = if need || manual {
            self.credential(cx)
        } else {
            None
        };
        constrain(req, need, manual);
        ticket.remember = req.options.password.is_some() && self.checked("remember-password");
        Ok(())
    }
}

impl Work {
    pub(super) fn sync_extraction_password(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self
            .form
            .as_ref()
            .filter(|f| matches!(f.kind, FormType::Extract))
        else {
            return;
        };
        let Some(tab) = self.tab().filter(|tab| Some(tab.id) == f.tab) else {
            return;
        };
        let need = tab.password_required(f.get("range"));
        let deep = f.checked("deep");
        let optional = deep && !need;
        let manual = optional && key != "range" && f.checked("manual-root");
        let visible = need || manual;
        let previously_visible = f.checked("password-visible");
        let cached = if need && !previously_visible {
            tab.password.clone()
        } else {
            None
        };

        let Some(f) = self.form.as_mut() else { return };
        f.flags.insert("optional-password", optional);
        f.flags.insert("manual-root", manual);
        f.flags.insert("password-visible", visible);
        f.flags.insert("deep-password", deep && visible);
        if previously_visible && !visible {
            let focused = f
                .fields
                .get("password")
                .is_some_and(|field| field.read(cx).focused(w));
            f.mask_credentials(cx);
            f.set("password", "", cx);
            if focused {
                self.field_focus("dest", w, cx);
            }
        } else if let Some(password) = cached {
            f.mask_credentials(cx);
            f.set("password", password, cx);
        } else if manual && !previously_visible {
            self.field_focus("password", w, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{constrain, preview_scope, required};
    use crate::app::request;
    use qing_model::Browser;
    use std::sync::Arc;

    #[test]
    fn unknown_headers_and_invalid_scopes_do_not_authorize_public_selection() {
        let b = Browser::new(Arc::new(vec![]));
        for header in [None, Some(true)] {
            for range in ["all", "folder", "selection"] {
                assert!(required(&b, header, range));
            }
        }
        assert!(!required(&b, Some(false), "all"));
        assert!(!required(&b, Some(false), "folder"));
        assert!(required(&b, Some(false), "selection"));
        assert!(required(&b, Some(false), "unknown"));
    }

    #[test]
    fn preview_only_projects_one_public_member_under_a_known_public_header() {
        for (header, encrypted, names, project) in [
            (Some(false), false, vec!["公开/图片.png"], true),
            (Some(false), true, vec!["加密.png"], false),
            (Some(true), false, vec!["内容.png"], false),
            (None, false, vec!["内容.png"], false),
            (Some(false), false, vec![], false),
            (Some(false), false, vec![""], false),
            (Some(false), false, vec!["一", "二"], false),
        ] {
            let mut req = request("extract", "fixture.zip");
            req.require_selection = true;
            req.options.selected = names.into_iter().map(str::to_owned).collect();
            req.options.password = Some(String::new());
            req.password_id = Some(String::new());
            preview_scope(&mut req, header, encrypted);
            assert_eq!(req.allow_unencrypted_projection, project);
            assert_eq!(req.options.password.is_none(), project);
            assert_eq!(req.password_id.is_none(), project);
        }
    }

    #[test]
    fn public_scope_drops_cached_input_and_id_before_dispatch() {
        for (operation, selection, protected, manual, project, retain) in [
            ("extract", true, false, false, true, false),
            ("extract", false, false, false, false, false),
            ("extract", true, true, false, false, true),
            ("deep-extract", true, false, true, false, true),
            ("deep-extract", true, false, false, false, false),
        ] {
            let mut req = request(operation, "fixture.zip");
            req.require_selection = selection;
            req.options.password = Some(String::new());
            req.password_id = Some(String::new());
            constrain(&mut req, protected, manual);
            assert_eq!(req.options.password.is_some(), retain);
            assert_eq!(req.password_id.is_some(), retain);
            assert_eq!(req.allow_unencrypted_projection, project);
        }
    }
}
