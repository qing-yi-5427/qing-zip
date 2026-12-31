//! Place the next required action above the job statistics. The node index
//! always refers to the original receipt, even when there is only one row.
use super::*;

pub(super) fn pending_row(node: &Value) -> (String, String) {
    let name = node["name"].as_str().unwrap_or_default();
    let reason = node["reason"].as_str().unwrap_or_default();
    let source = node["source"].as_str().unwrap_or_default();
    (
        caption(name),
        format!("{}\n{}", caption(reason), caption(source)),
    )
}

// The pinned revision cannot be replaced by changing a password, a limit
// or an overwrite policy. Keep all ordinary and mixed sessions resumable.
pub(super) fn expired_source(receipt: &Value) -> Option<&Value> {
    let [node] = receipt["pending"].as_array()?.as_slice() else {
        return None;
    };
    (node["reason"].as_str()? == qzip_core::engine::ReviewedInput::STALE).then_some(node)
}

impl Work {
    pub(super) fn deep_session_controls(&self, form: &mut Form, job: &Job, cx: &mut App) {
        let receipt = &job.receipt;
        let deep = job.deep.as_deref();
        if let Some(node) = expired_source(receipt) {
            form.section("压缩包已变化或无法确认版本");
            form.pair("待处理", caption(node["name"].as_str().unwrap_or_default()));
            form.note("已停止解压。请结束本次会话，核对原包后重新选择。");
            form.submit = "结束会话…".into();
            form.cancel = "关闭".into();
            return;
        }
        form.section("继续深度解压");
        let pending = receipt["pending"].as_array().filter(|a| !a.is_empty());
        if let Some(nodes) = pending {
            let rows = nodes.iter().map(pending_row).collect::<Vec<_>>();
            if let [(name, detail)] = rows.as_slice() {
                if nodes[0]["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains("密码"))
                {
                    form.focus = Some("password");
                }
                form.pair("待处理", name);
                form.note(detail);
                form.rows = rows;
            } else {
                form.table_with(rows, RowText::Report);
            }
            form.selected = Some(0);
            form.password(String::new(), false, cx);
            form.note(if nodes.len() == 1 {
                "密码仅用于上面这一个压缩包。"
            } else {
                "密码仅用于选中的压缩包。切换项目后需要重新输入。"
            });
            form.check(
                "remember-password",
                "完整解压成功后将此密码存入密码本",
                false,
            );
        }
        let skip = if receipt["recycle_pending"] == true {
            "跳过并保留原包"
        } else {
            "跳过"
        };
        form.choice(
            "overwrite",
            "同名文件",
            options(&[("error", "停止"), ("skip", skip), ("rename", "自动改名")]),
            deep.map_or("error", |d| d.policy),
        );
        if pending.is_some() {
            form.check("advanced", "调整解压限制", false);
            let limits = deep.map_or(&self.prefs.deep_limits, |d| &d.limits);
            form.show_when("advanced", |f| f.limits(limits, cx));
        }
        if receipt["recycle_pending"] == true {
            form.check("recycle", "仍允许全部通过后回收来源", false);
        }
        if let Some(deep) = deep.filter(|d| d.open || d.close) {
            if deep.open {
                form.check("open", "完成后打开结果位置", true);
            }
            if deep.close {
                form.check("close", "全部完成后关闭窗口", true);
            }
        }
        form.submit = "继续或重新保存".into();
        form.cancel = "关闭".into();
        let end = (Action::Dialog("deep-end"), "结束会话", "close");
        if pending.is_some() {
            form.shortcuts([(Action::Dialog("deep-skip"), "跳过选中项", "forward"), end]);
        } else {
            form.shortcuts([end]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Form, FormType, Palette, Scheme, WindowAppearance};

    #[test]
    fn only_an_exact_single_expired_revision_blocks_retry() {
        use serde_json::json;
        let stale = qzip_core::engine::ReviewedInput::STALE;
        let node = json!({"name":"B.zip", "reason":stale});
        assert!(super::expired_source(&json!({"pending":[node]})).is_some());
        for report in [
            json!({}),
            json!({"pending":[]}),
            json!({"pending":[node, {"reason":"需要密码"}]}),
            json!({"pending":[{"name":stale, "reason":"需要密码"}]}),
            json!({"pending":[{"reason":format!("前缀{stale}")}]}),
        ] {
            assert!(super::expired_source(&report).is_none());
        }
    }

    fn draft(kind: FormType) -> Form {
        let palette = Palette::resolve(Scheme::Light, WindowAppearance::Light);
        let mut form = Form::new(1, None, palette, kind, "解压", "继续");
        form.check("recycle", "回收原包", false);
        form
    }

    #[test]
    fn skipping_revokes_consent_and_hides_the_continuation_checkbox() {
        let mut form = draft(FormType::Job(3));
        for skipped in ["skip", "", "unexpected"] {
            form.values.insert("overwrite", "error".into());
            form.flags.insert("recycle", true);
            form.edited();
            assert!(form.visible(&form.lines[0]));
            assert_eq!(form.recycle_action(), Some("继续并回收原包"));

            form.values.insert("overwrite", skipped.into());
            form.edited();
            assert!(!form.visible(&form.lines[0]));
            assert!(!form.checked("recycle"));

            // A delayed activation must not carry consent past the policy change.
            form.flags.insert("recycle", true);
            assert!(form.recycle_action().is_none());
            form.edited();
            form.values.insert("overwrite", "rename".into());
            form.edited();
            assert!(form.visible(&form.lines[0]));
            assert!(!form.checked("recycle"));
            assert!(form.recycle_action().is_none());

            form.flags.insert("recycle", true);
            form.edited();
            assert_eq!(form.recycle_action(), Some("继续并回收原包"));
        }
    }

    #[test]
    fn initial_sheet_keeps_the_explicit_choice_visible_for_preflight_errors() {
        let mut form = draft(FormType::Extract);
        form.values.insert("overwrite", "skip".into());
        form.flags.insert("recycle", true);
        form.edited();
        assert!(form.visible(&form.lines[0]));
        assert_eq!(form.recycle_action(), Some("解压并回收原包"));
        form.flags.insert("deep", true);
        form.edited();
        assert_eq!(form.recycle_action(), Some("深度解压并回收原包"));
        form.flags.insert("recycle", false);
        form.edited();
        assert!(form.recycle_action().is_none());
    }
}
