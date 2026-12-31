//! The four built-in digests use a single Rust read. Only ask the packaged
//! engine to enumerate its optional algorithms when the user expands the list.
use super::*;
use crate::app::actions::DigestPick;

const COMMON: [&str; 4] = ["CRC32", "MD5", "SHA1", "SHA256"];

fn extend(choices: &mut Vec<(String, bool)>, names: impl Iterator<Item = String>) {
    for name in names {
        if !choices
            .iter()
            .any(|(known, _)| known.eq_ignore_ascii_case(&name))
        {
            choices.push((name, false));
        }
    }
    choices[COMMON.len()..].sort_unstable_by(|a, b| a.0.cmp(&b.0));
}

fn select(choices: &mut [(String, bool)], pick: DigestPick) {
    for (i, (name, checked)) in choices.iter_mut().enumerate() {
        *checked = match pick {
            DigestPick::Common => COMMON.contains(&name.as_str()),
            DigestPick::OnlySha256 => name == "SHA256",
            DigestPick::All => true,
            DigestPick::Clear => false,
            DigestPick::One(index) if i == index => !*checked,
            _ => *checked,
        }
    }
}

impl Work {
    pub(super) fn hash_sheet(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        let mut f = self.form(FormType::Tool("hash"), "文件校验值", "计算");
        if !path.is_empty() {
            f.sources.push(path);
        }
        f.algorithms = COMMON.into_iter().map(|s| (s.to_string(), true)).collect();
        f.add(Part::Sources);
        f.section("算法");
        f.add(Part::Algorithms);
        f.field(
            "expected",
            "比对值",
            "",
            "可粘贴摘要、算法标签或一行校验清单",
            None,
            cx,
        );
        self.show(f, w, cx);
    }

    pub(in crate::app) fn algorithm(
        &mut self,
        pick: DigestPick,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self
            .form
            .as_mut()
            .filter(|f| matches!(f.kind, FormType::Tool("hash")) && !f.busy)
        else {
            return;
        };
        if pick != DigestPick::Expand {
            select(&mut f.algorithms, pick);
            f.edited();
            return;
        }
        if f.checked("loaded-hashes") {
            let open = !f.checked("more-hashes");
            f.flags.insert("more-hashes", open);
            return;
        }
        self.dialog_task(
            w,
            cx,
            desktop::checksum_algorithms,
            |v, algorithms, _, _| {
                let Some(f) = v.form.as_mut() else { return };
                extend(&mut f.algorithms, algorithms.into_iter().map(|a| a.name));
                f.flags.insert("loaded-hashes", true);
                f.flags.insert("more-hashes", true);
            },
        );
    }

    pub(in crate::app::forms) fn digest_picker(&self, f: &Form, cx: &mut Context<Self>) -> Div {
        let open = f.checked("more-hashes");
        let count = f.algorithms.iter().filter(|a| a.1).count();
        let t = self.t;
        let mut actions = row()
            .w_full()
            .flex_wrap()
            .gap(px(3.))
            .child(sub(format!("已选 {count} 项"), t).mr(px(5.)))
            .child(space());
        for (which, name) in [
            (DigestPick::Common, "常用组合"),
            (DigestPick::OnlySha256, "仅 SHA-256"),
            (DigestPick::Clear, "清除选择"),
        ] {
            actions = actions.child(
                self.plain(cx, Action::Algorithm(which), "", name)
                    .px(px(7.))
                    .h(px(27.))
                    .text_size(px(12.)),
            );
        }
        if open {
            actions = actions.child(
                self.plain(cx, Action::Algorithm(DigestPick::All), "", "全选算法")
                    .px(px(7.))
                    .h(px(27.))
                    .text_size(px(12.)),
            );
        }
        let mut bar = row().w_full().flex_wrap().gap(px(4.));
        for (i, (name, checked)) in f.algorithms.iter().enumerate() {
            if !open && i >= COMMON.len() && !checked {
                continue;
            }
            bar = bar.child(
                self.button(
                    cx,
                    Action::Algorithm(DigestPick::One(i)),
                    if *checked { "check" } else { "" },
                    name.clone(),
                    if *checked { Kind::Active } else { Kind::Plain },
                )
                .px(px(8.))
                .h(px(28.)),
            );
        }
        let expansion = self
            .plain(
                cx,
                Action::Algorithm(DigestPick::Expand),
                if open { "down" } else { "right" },
                if open { "收起算法" } else { "更多算法" },
            )
            .h(px(27.))
            .px(px(6.))
            .text_size(px(12.));
        col()
            .w_full()
            .flex_none()
            .gap(px(7.))
            .child(actions)
            .child(bar)
            .child(row().child(expansion))
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMON, DigestPick, extend, select};

    #[test]
    fn extended_algorithms_do_not_replace_selections_or_the_builtin_fallback() {
        let mut digests = COMMON
            .into_iter()
            .map(|s| (s.to_string(), true))
            .collect::<Vec<_>>();
        select(&mut digests, DigestPick::One(0));
        extend(
            &mut digests,
            ["sha256", "BLAKE3", "CRC32", "ADLER32"]
                .into_iter()
                .map(String::from),
        );
        assert_eq!(digests.len(), 6);
        assert!(!digests[0].1);
        assert_eq!(digests[4], ("ADLER32".into(), false));
        select(&mut digests, DigestPick::All);
        assert!(digests.iter().all(|item| item.1));
        select(&mut digests, DigestPick::OnlySha256);
        assert_eq!(
            digests
                .iter()
                .filter(|d| d.1)
                .map(|d| d.0.as_str())
                .collect::<Vec<_>>(),
            ["SHA256"]
        );
        select(&mut digests, DigestPick::Clear);
        assert!(digests.iter().all(|item| !item.1));
        select(&mut digests, DigestPick::Common);
        assert_eq!(
            digests
                .iter()
                .filter(|d| d.1)
                .map(|d| d.0.as_str())
                .collect::<Vec<_>>(),
            COMMON
        );
    }
}
