//! Activating a tab or choosing a page supersedes *focus* for a batch that
//! was already requested. All its archives still load and enter history.
use qzip_core::rar_recovery_group;
use qing_desktop::instance::same_resolved_path;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::app) struct Choice(u64);

#[derive(Default)]
pub(in crate::app) struct OpenQueue {
    choice: Choice,
    items: VecDeque<(String, Choice)>,
    started: bool,
    resolving: HashSet<Choice>,
    deferred: VecDeque<(PathBuf, String, Choice)>,
    // A delayed resolver can deliver a sibling of a REV group that was
    // already shown. Keep no history once all earlier sources have arrived.
    offered: HashMap<PathBuf, Choice>,
}

impl OpenQueue {
    pub(in crate::app) fn chosen(&mut self) {
        self.choice.0 = self.choice.0.wrapping_add(1);
    }
    pub(in crate::app) fn choice(&self) -> Choice {
        self.choice
    }
    pub(in crate::app) fn accepts(&self, captured: Option<Choice>) -> bool {
        captured.is_none_or(|value| value == self.choice)
    }
    pub(in crate::app) fn request(&mut self) -> Choice {
        self.chosen();
        self.choice
    }

    pub(in crate::app) fn begin_resolution(&mut self) -> Choice {
        let choice = self.request();
        self.resolving.insert(choice);
        choice
    }

    pub(in crate::app) fn resolved(&mut self, paths: Vec<String>, choice: Choice) {
        if self.resolving.remove(&choice) {
            self.append(paths, choice);
        }
    }

    pub(super) fn incoming(&mut self, paths: Vec<(String, u64)>) {
        // The first wake can contain both the startup arguments and newer
        // handoffs. Reserve focus once for each represented delivery turn.
        // An empty wake must never reclaim focus from a local choice.
        let base = self.choice.0;
        self.started = true;
        let last = paths.iter().map(|(_, turn)| *turn).max().unwrap_or(0);
        self.choice = Choice(base.wrapping_add(last));
        let requests = paths
            .into_iter()
            .map(|(path, turn)| {
                let owner = if turn == 0 {
                    Choice::default()
                } else {
                    Choice(base.wrapping_add(turn))
                };
                (path, owner)
            })
            .collect();
        self.append_requests(requests);
    }

    fn append(&mut self, paths: impl Into<Vec<String>>, choice: Choice) {
        self.append_requests(
            paths
                .into()
                .into_iter()
                .map(|path| (path, choice))
                .collect(),
        );
    }

    fn append_requests(&mut self, mut paths: Vec<(String, Choice)>) {
        if !self.items.is_empty() && !paths.is_empty() {
            self.merge_pending(&mut paths);
        }
        for (path, choice) in paths {
            if !self.offered.is_empty()
                && let Some(group) = rar_recovery_group(Path::new(&path))
                && self
                    .offered
                    .get(&group)
                    .is_some_and(|shown| shown.0 >= choice.0)
            {
                continue;
            }
            self.items.push_back((path, choice));
        }
        if self.started && self.resolving.is_empty() {
            self.offered.clear();
        }
    }

    // Each handoff or picker batch already contains distinct resolved paths.
    // Merge across batches only while a read is waiting. Once next() removes
    // a row, the same archive can be requested again, even after a failure.
    fn merge_pending(&mut self, paths: &mut Vec<(String, Choice)>) {
        fn name(path: &str) -> &str {
            path.rsplit(['/', '\\']).next().unwrap_or(path)
        }

        // Avoid comparing every pair of full paths on the UI thread. Never
        // use the leaf alone as identity, or fold names in case-sensitive dirs.
        let mut waiting = HashMap::<_, Vec<_>>::new();
        for (path, owner) in &mut self.items {
            waiting
                .entry(name(path))
                .or_default()
                .push((path.as_str(), owner));
        }
        paths.retain(|(path, choice)| {
            let Some(candidates) = waiting.get_mut(name(path)) else {
                return true;
            };
            // REV offers coalesce by family. Promoting an older sibling
            // here could replace the first volume of the newest selection.
            if rar_recovery_group(Path::new(path)).is_some() {
                return true;
            }
            for (pending, owner) in candidates {
                if same_resolved_path(pending, path) {
                    if choice.0 > owner.0 {
                        **owner = *choice;
                    }
                    return false;
                }
            }
            true
        });
    }

    pub(in crate::app) fn defer_recovery(
        &mut self,
        path: String,
        group: PathBuf,
        choice: Choice,
    ) -> bool {
        if let Some((_, file, previous)) =
            self.deferred.iter_mut().find(|(key, _, _)| key == &group)
        {
            if previous.0 < choice.0 {
                *file = path;
                *previous = choice;
            }
            return false;
        }
        self.deferred.push_back((group, path, choice));
        true
    }

    pub(in crate::app) fn waiting(&self) -> usize {
        self.deferred.len()
    }

    pub(in crate::app) fn resume_recovery(&mut self) -> Option<(String, PathBuf)> {
        let (group, path, _) = self.deferred.pop_front()?;
        self.chosen();
        Some((path, group))
    }

    /// Only a foreground offer may consume queued and deferred siblings.
    /// A stale choice never removes a newer explicit request.
    pub(in crate::app) fn offer_recovery(&mut self, group: PathBuf) -> bool {
        self.deferred.retain(|(key, _, _)| key != &group);
        let mut mixed = false;
        self.items.retain(|(path, choice)| {
            let Some(other) = rar_recovery_group(Path::new(path)) else {
                return true;
            };
            mixed |= *choice == self.choice && other != group;
            other != group
        });
        if !self.started || !self.resolving.is_empty() {
            self.offered.insert(group, self.choice);
        }
        mixed
    }
    pub(super) fn next(&mut self) -> Option<(String, Choice)> {
        self.items.pop_front()
    }
    pub(in crate::app) fn clear(&mut self) {
        self.chosen();
        self.items.clear();
        self.resolving.clear();
        self.deferred.clear();
        self.offered.clear();
    }
    /// A request being resolved owns no ready row yet. Keep the two notions
    /// separate so advance() can consume available items without waiting.
    pub(in crate::app) fn opening(&self) -> bool {
        !self.resolving.is_empty() || !self.items.is_empty()
    }

    pub(in crate::app) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{OpenQueue, Path, rar_recovery_group};
    #[test]
    fn automatic_close_waits_for_resolvers_and_for_ready_paths() {
        let mut queue = OpenQueue::default();
        let first = queue.begin_resolution();
        let second = queue.begin_resolution();
        assert!(queue.is_empty() && queue.opening());
        queue.resolved(vec!["second.zip".into()], second);
        assert!(queue.opening());
        assert_eq!(queue.next().unwrap().0, "second.zip");
        assert!(queue.opening());
        queue.resolved(Vec::new(), first);
        assert!(!queue.opening());
        let cancelled = queue.begin_resolution();
        queue.clear();
        queue.resolved(vec!["cancelled.zip".into()], cancelled);
        assert!(!queue.opening());
    }

    #[test]
    fn reselecting_the_first_tab_covers_active_and_queued_listings_only() {
        let mut opens = OpenQueue::default();
        opens.append(
            ["a.zip".into(), "b.zip".into(), "c.zip".into()],
            opens.choice(),
        );
        let (_, first) = opens.next().unwrap();
        assert!(opens.accepts(Some(first)));
        let (_, in_flight) = opens.next().unwrap();
        assert!(opens.accepts(Some(in_flight)));
        opens.chosen();
        assert!(!opens.accepts(Some(in_flight)));
        opens.append(["d.zip".into()], opens.choice());
        let (path, waiting) = opens.next().unwrap();
        assert_eq!(path, "c.zip");
        assert!(!opens.accepts(Some(waiting)));
        let (path, forwarded) = opens.next().unwrap();
        assert_eq!(path, "d.zip");
        assert!(opens.accepts(Some(forwarded)));
        assert!(opens.accepts(None)); // nested or direct intake, outside the ordinary queue
        assert!(opens.is_empty());
    }

    #[test]
    fn resolving_an_old_path_after_a_choice_cannot_recapture_focus() {
        let mut opens = OpenQueue::default();
        let resolving = opens.choice();
        opens.chosen();
        opens.append(["late.zip".into(), "side.rev".into()], resolving);
        let (path, choice) = opens.next().unwrap();
        assert_eq!(path, "late.zip");
        assert!(!opens.accepts(Some(choice)));
        let (other, old) = opens.next().unwrap();
        assert_eq!(other, "side.rev");
        assert!(!opens.accepts(Some(old)));
        assert!(opens.is_empty());
    }

    #[test]
    fn opening_and_handoffs_drained_together_preserve_order_and_the_latest_focus() {
        let mut queue = OpenQueue::default();
        queue.chosen();
        queue.incoming(vec![
            ("startup.zip".into(), 0),
            ("selected-again.zip".into(), 2),
            ("other.zip".into(), 1),
            ("sibling.zip".into(), 2),
        ]);
        queue.incoming(Vec::new());
        for (expected, foreground) in [
            ("startup.zip", false),
            ("selected-again.zip", true),
            ("other.zip", false),
            ("sibling.zip", true),
        ] {
            let (path, choice) = queue.next().unwrap();
            assert_eq!(path, expected);
            assert_eq!(queue.accepts(Some(choice)), foreground);
        }
        assert!(!queue.opening());
    }

    #[test]
    fn startup_empty_and_a_later_handoff_share_the_first_wake() {
        let mut queue = OpenQueue::default();
        let selected = queue.request();
        queue.incoming(vec![("later.zip".into(), 1)]);
        assert!(!queue.accepts(Some(selected)));
        let (_, handoff) = queue.next().unwrap();
        assert!(queue.accepts(Some(handoff)));
        queue.chosen();
        queue.incoming(Vec::new());
        assert!(!queue.accepts(Some(handoff)));
    }

    #[test]
    fn startup_and_delayed_resolvers_cannot_steal_a_subsequent_open() {
        let mut queue = OpenQueue::default();
        let earlier = queue.begin_resolution();
        queue.chosen();
        let explicit = queue.begin_resolution();
        queue.incoming(vec![("startup.zip".into(), 0)]);
        queue.resolved(vec!["same.zip".into()], explicit);
        queue.resolved(vec!["same.zip".into(), "older.zip".into()], earlier);
        queue.incoming(vec![]);
        for (expected, focused) in [
            ("startup.zip", false),
            ("same.zip", true),
            ("older.zip", false),
        ] {
            let (path, choice) = queue.next().unwrap();
            assert_eq!(path, expected);
            assert_eq!(queue.accepts(Some(choice)), focused);
        }
        assert!(queue.is_empty());
        queue.incoming(vec![("new.zip".into(), 1)]);
        assert!(!queue.accepts(Some(explicit)));
        let (_, handoff) = queue.next().unwrap();
        assert!(queue.accepts(Some(handoff)));
        let retry = queue.request();
        assert!(!queue.accepts(Some(handoff)));
        assert!(queue.accepts(Some(retry)));
        queue.chosen();
        assert!(!queue.accepts(Some(retry)));
    }

    #[test]
    fn repeated_handoffs_share_only_pending_reads_and_keep_the_first_position() {
        let mut queue = OpenQueue::default();
        queue.incoming(vec![]);
        let bad = r"C:\测试\Bad.zip";
        let other = r"C:\测试\bad.zip";
        queue.incoming(vec![(bad.into(), 1), (other.into(), 1)]);
        queue.incoming(vec![(bad.into(), 1)]);
        queue.incoming(vec![("c:/测试/Bad.zip".into(), 1)]);
        let (path, latest) = queue.next().unwrap();
        assert_eq!(path, bad);
        assert!(queue.accepts(Some(latest)));
        let (path, older) = queue.next().unwrap();
        assert_eq!(path, other);
        assert!(!queue.accepts(Some(older)));
        assert!(!queue.opening());

        // The first read can fail. An explicit retry must still reach the reader.
        queue.incoming(vec![(bad.into(), 1)]);
        let (path, retry) = queue.next().unwrap();
        assert_eq!(path, bad);
        assert!(queue.accepts(Some(retry)));
        assert!(!queue.accepts(Some(latest)));
        assert!(!queue.opening());
    }

    #[test]
    fn a_duplicate_from_a_delayed_picker_cannot_undo_a_tab_selection() {
        let mut queue = OpenQueue::default();
        let picker = queue.begin_resolution();
        queue.incoming(vec![("same.zip".into(), 0)]);
        queue.chosen();
        queue.resolved(vec!["same.zip".into(), "side.zip".into()], picker);
        for expected in ["same.zip", "side.zip"] {
            let (path, choice) = queue.next().unwrap();
            assert_eq!(path, expected);
            assert!(!queue.accepts(Some(choice)));
        }
        assert!(!queue.opening());
    }

    #[test]
    fn cancelling_a_picker_or_clearing_the_queue_leaves_no_path_reservations() {
        let mut queue = OpenQueue::default();
        queue.incoming(vec![("a/item.zip".into(), 0)]);
        let picker = queue.begin_resolution();
        queue.incoming(vec![("b/item.zip".into(), 1), ("a/item.zip".into(), 1)]);
        queue.resolved(Vec::new(), picker);
        let (path, choice) = queue.next().unwrap();
        assert_eq!(path, "a/item.zip");
        assert!(queue.accepts(Some(choice)));
        let (path, choice) = queue.next().unwrap();
        assert_eq!(path, "b/item.zip");
        assert!(queue.accepts(Some(choice)));
        assert!(!queue.opening());

        let late = queue.begin_resolution();
        queue.incoming(vec![("b/item.zip".into(), 1)]);
        queue.clear();
        queue.incoming(vec![("b/item.zip".into(), 1)]);
        queue.resolved(vec!["a/item.zip".into(), "b/item.zip".into()], late);
        let (path, choice) = queue.next().unwrap();
        assert_eq!(path, "b/item.zip");
        assert!(queue.accepts(Some(choice)));
        assert!(!queue.opening());
    }

    #[test]
    fn deferred_and_late_rev_siblings_are_consumed_once_per_explicit_offer() {
        let mut queue = OpenQueue::default();
        queue.incoming(vec![]);
        let first = "docs/Book.part01.rev";
        let second = "docs/book.PART02.REV";
        let group = rar_recovery_group(Path::new(first)).unwrap();
        let delayed = queue.begin_resolution();
        let old = queue.begin_resolution();
        queue.resolved(vec![first.into()], old);
        let current = queue.begin_resolution();
        queue.resolved(
            vec![second.into(), first.into(), "other.zip".into()],
            current,
        );
        let (path, choice) = queue.next().unwrap();
        assert!(!queue.accepts(Some(choice)));
        assert!(queue.defer_recovery(path, group.clone(), choice));
        let (next, choice) = queue.next().unwrap();
        assert!(queue.accepts(Some(choice)));
        assert_eq!(next, second);
        assert!(!queue.offer_recovery(group));
        assert_eq!(queue.waiting(), 0);
        queue.resolved(vec![first.into(), "late.zip".into()], delayed);
        assert_eq!(queue.next().unwrap().0, "other.zip");
        assert_eq!(queue.next().unwrap().0, "late.zip");
        assert!(queue.is_empty() && queue.offered.is_empty());
        let reopen = queue.begin_resolution();
        queue.resolved(vec![first.into()], reopen);
        assert_eq!(queue.next().unwrap().0, first);
    }

    #[test]
    fn deferred_rev_keeps_the_latest_source_per_directory_until_selected() {
        let mut queue = OpenQueue::default();
        queue.incoming(vec![]);
        let paths = [
            "a/book.part01.rev",
            "a/book.part02.rev",
            "b/book.part01.rev",
        ];
        for (i, path) in paths.iter().enumerate() {
            let choice = queue.request();
            queue.chosen();
            let group = rar_recovery_group(Path::new(path)).unwrap();
            assert_eq!(queue.defer_recovery((*path).into(), group, choice), i != 1);
        }
        assert_eq!(queue.waiting(), 2);
        let (source, group) = queue.resume_recovery().unwrap();
        assert_eq!(source, paths[1]);
        assert!(!queue.offer_recovery(group));
        assert_eq!(queue.resume_recovery().unwrap().0, paths[2]);
        assert!(queue.resume_recovery().is_none());
    }

    #[test]
    fn cancelled_picker_and_cleared_queue_cannot_reintroduce_a_request() {
        let mut queue = OpenQueue::default();
        queue.incoming(vec![]);
        let cancelled = queue.begin_resolution();
        queue.resolved(vec![], cancelled);
        queue.resolved(vec!["duplicate.zip".into()], cancelled);
        let late = queue.begin_resolution();
        queue.clear();
        queue.resolved(vec!["late.zip".into()], late);
        assert!(queue.is_empty());
        assert!(!queue.accepts(Some(late)));
    }
}
