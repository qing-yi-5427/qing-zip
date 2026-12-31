//! Only a fully published extraction earns a new default. The lifetime of
//! the destination is a tab's lifetime, not the preferences file's.
use super::{Intent, Preferences, Submission, Ticket, Value, Work, parent};
use qzip_core::engine::deep_extract::Settings;

#[derive(Default)]
pub(in crate::app) struct Destination {
    latest: u64,
    path: String,
}

impl Destination {
    pub(in crate::app) fn base(&self, archive: &str, quick: bool) -> String {
        if quick || self.path.is_empty() {
            parent(archive)
        } else {
            self.path.clone()
        }
    }

    fn remember(&mut self, id: u64, path: String) {
        if id > self.latest {
            self.latest = id;
            self.path = path;
        }
    }
}

/// Whitelist the persistable fields at admission. Never retain the ticket
/// (it can contain credentials, member lists and one-use permissions).
pub(super) struct Choice {
    tab: u64,
    destination: String,
    smart: bool,
    policy: &'static str,
    deep: bool,
    limits: Option<Settings>,
    open: bool,
    close: bool,
}

impl Choice {
    fn capture(tab: u64, ticket: &Ticket, intent: &Intent) -> Option<Box<Self>> {
        let req = &ticket.request;
        let Intent::Extract { open, close } = *intent else {
            return None;
        };
        if ticket.recycle || req.require_new_folder || req.dest.is_empty() {
            return None;
        }
        let deep = match req.operation.as_str() {
            "extract" => false,
            "deep-extract" => true,
            _ => return None,
        };
        Some(Box::new(Self {
            tab,
            destination: req.dest.clone(),
            smart: req.smart,
            policy: match req.options.overwrite.as_str() {
                "rename" => "rename",
                "skip" => "skip",
                _ => "error",
            },
            deep,
            limits: None,
            open,
            close,
        }))
    }

    fn use_limits(&mut self, limits: Option<&Settings>) {
        if self.deep
            && let Some(limits) = limits
        {
            let mut next = limits.clone();
            next.dedicated_output = false;
            self.limits = Some(next);
        }
    }

    fn apply(&self, id: u64, latest: &mut u64, prefs: &mut Preferences) -> bool {
        // Compare admission order, never completion order. Tabs, in contrast,
        // keep independent destinations even when jobs finish out of order.
        if id <= *latest {
            return false;
        }
        *latest = id;
        if self.limits.is_none()
            && prefs.overwrite == self.policy
            && prefs.same_folder == self.smart
            && prefs.open_after == self.open
            && prefs.close_after == self.close
            && prefs.deep_extract == self.deep
        {
            return false;
        }
        prefs.overwrite = self.policy.into();
        prefs.same_folder = self.smart;
        prefs.open_after = self.open;
        prefs.close_after = self.close;
        prefs.deep_extract = self.deep;
        if let Some(limits) = &self.limits {
            prefs.deep_limits.clone_from(limits);
        }
        true
    }
}

pub(super) fn complete(status: &str, receipt: &Value, deep: bool) -> bool {
    // The common status reducer already rejects partial and skipped
    // outputs. Cancellation can also arrive in a successful worker reply.
    status == "已完成"
        && receipt["files"].as_u64().is_some()
        && receipt["cancelled"] != true
        && (!deep || receipt["finished"] == true)
}

impl Submission {
    pub(in crate::app) fn remember_extraction(
        &mut self,
        tab: u64,
        ticket: &Ticket,
        intent: &Intent,
        limits: Option<&Settings>,
    ) {
        self.defaults = Choice::capture(tab, ticket, intent);
        if let Some(choice) = &mut self.defaults {
            choice.use_limits(limits);
        }
    }
}

impl Work {
    pub(super) fn apply_extraction_choice(&mut self, id: u64, choice: Choice) {
        if choice.apply(id, &mut self.last_extraction_choice, &mut self.prefs) {
            self.save();
        }
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == choice.tab) {
            tab.last_destination.remember(id, choice.destination);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, Destination, Intent, Preferences, Ticket, complete};
    use crate::app::{dispatch::outcome, request};
    use serde_json::json;

    const EXTRACT: Intent = Intent::Extract {
        open: true,
        close: false,
    };
    const INPUT: &str = r"C:\samples\plain.zip";

    fn fixture(operation: &str) -> Ticket {
        let mut req = request(operation, INPUT);
        req.dest = r"D:\new".into();
        req.options.overwrite = "rename".into();
        req.smart = true;
        Ticket::from(req)
    }

    #[test]
    fn only_complete_outputs_can_change_preferences() {
        for v in [
            json!({"files":2, "cancelled":true}),
            json!({"files":1, "skipped":1}),
            json!({"files":1, "partial":true}),
            json!({"files":2, "password_book_error":"not saved"}),
            json!({"files":0, "session_closed":true}),
            json!({"files":"bad"}),
            json!({}),
        ] {
            assert!(!complete(outcome::status(&v, false), &v, false));
        }
        assert!(complete("已完成", &json!({"files":2}), false));
        assert!(!complete("失败", &json!({"files":2}), false));
        assert!(!complete("已完成", &json!({"files":2}), true));
        assert!(!complete(
            "已完成",
            &json!({"files":2,"finished":false}),
            true
        ));
        assert!(complete(
            "已完成",
            &json!({"files":2,"finished":true}),
            true
        ));
    }

    #[test]
    fn only_an_explicit_deep_choice_applies_limits_without_dedicated_output() {
        let mut prefs = Preferences::default();
        prefs.deep_limits.depth = 2;
        let limits = super::Settings {
            depth: 7,
            dedicated_output: true,
            ..Default::default()
        };
        let mut latest = 0;
        let mut plain = Choice::capture(1, &fixture("extract"), &EXTRACT).unwrap();
        plain.use_limits(Some(&limits));
        plain.apply(1, &mut latest, &mut prefs);
        assert_eq!(prefs.deep_limits.depth, 2);
        let mut deep = Choice::capture(1, &fixture("deep-extract"), &EXTRACT).unwrap();
        deep.use_limits(None);
        deep.apply(2, &mut latest, &mut prefs);
        assert_eq!(prefs.deep_limits.depth, 2);
        deep.use_limits(Some(&limits));
        assert!(deep.apply(3, &mut latest, &mut prefs));
        assert_eq!(prefs.deep_limits.depth, 7);
        assert!(!prefs.deep_limits.dedicated_output && limits.dedicated_output);
        prefs.deep_limits.depth = 4;
        latest = 5;
        assert!(!deep.apply(4, &mut latest, &mut prefs));
        assert_eq!(prefs.deep_limits.depth, 4);
    }

    #[test]
    fn late_completion_cannot_revert_a_newer_choice_in_another_tab() {
        let mut prefs = Preferences::default();
        let mut last = 0;
        let mut tab1 = Destination::default();
        let mut tab2 = Destination::default();
        let first = Choice::capture(1, &fixture("extract"), &EXTRACT).unwrap();
        let mut later = fixture("deep-extract");
        later.request.dest = r"D:\other".into();
        later.request.options.overwrite = "skip".into();
        let second = Choice::capture(2, &later, &EXTRACT).unwrap();
        assert!(second.apply(11, &mut last, &mut prefs));
        tab2.remember(11, second.destination);
        assert!(!first.apply(9, &mut last, &mut prefs));
        tab1.remember(9, first.destination);
        tab2.remember(7, "stale".into());
        assert!(prefs.deep_extract && prefs.open_after && !prefs.close_after);
        assert_eq!(prefs.overwrite, "skip");
        assert_eq!(tab1.base(INPUT, false), r"D:\new");
        assert_eq!(tab2.base(INPUT, false), r"D:\other");
        assert_eq!(tab1.base(INPUT, true), r"C:\samples");
        assert_eq!(Destination::default().base(INPUT, false), r"C:\samples");
    }

    #[test]
    fn explicit_settings_outrank_running_jobs_but_keep_their_tab_destinations() {
        let mut prefs = Preferences {
            overwrite: "error".into(),
            same_folder: false,
            deep_extract: true,
            open_after: false,
            close_after: true,
            ..Preferences::default()
        };
        let mut latest = 8; // The user edited Settings after job 7 started.
        let mut tab = Destination::default();
        let earlier = Choice::capture(1, &fixture("extract"), &EXTRACT).unwrap();
        assert!(!earlier.apply(7, &mut latest, &mut prefs));
        tab.remember(7, earlier.destination);
        assert_eq!(tab.base(INPUT, false), r"D:\new");
        assert_eq!(prefs.overwrite, "error");
        assert!(!prefs.same_folder && prefs.deep_extract && !prefs.open_after && prefs.close_after);

        let next = Choice::capture(1, &fixture("extract"), &EXTRACT).unwrap();
        assert!(next.apply(9, &mut latest, &mut prefs));
        assert_eq!(prefs.overwrite, "rename");
        assert!(prefs.same_folder && !prefs.deep_extract && prefs.open_after && !prefs.close_after);
    }

    #[test]
    fn an_unchanged_success_still_fences_older_results_without_saving() {
        let mut prefs = Preferences::default();
        let mut last = 0;
        let later = Choice::capture(2, &fixture("extract"), &EXTRACT).unwrap();
        let earlier = Choice::capture(1, &fixture("deep-extract"), &EXTRACT).unwrap();
        assert!(later.apply(2, &mut last, &mut prefs));
        assert!(!later.apply(7, &mut last, &mut prefs));
        assert!(!earlier.apply(5, &mut last, &mut prefs));
        assert_eq!(last, 7);
        assert!(!prefs.deep_extract);
    }

    #[test]
    fn replacement_and_recycling_permissions_are_never_defaults() {
        let mut t = fixture("extract");
        t.request.options.overwrite = "overwrite".into();
        let choice = Choice::capture(1, &t, &EXTRACT).unwrap();
        assert_eq!(choice.policy, "error");
        assert!(Choice::capture(1, &t, &Intent::Normal).is_none());
        t.request.require_new_folder = true;
        assert!(Choice::capture(1, &t, &EXTRACT).is_none());
        t.request.require_new_folder = false;
        t.recycle = true;
        assert!(Choice::capture(1, &t, &EXTRACT).is_none());
        assert!(Choice::capture(1, &fixture("deep-resume"), &EXTRACT).is_none());
    }
}
