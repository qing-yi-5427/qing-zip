//! Join validated, pending Shell deliveries without changing the arrival order.
//! Raw launch receipts retain both verbs. A queued task always inherits the
//! most conservative source disposition requested for that exact operation.
use super::{ShellExtraction, SHELL_LIMIT};
use std::{collections::VecDeque, path::Path};

/// Compare resolved Windows paths without collapsing distinct filenames.
/// This does not establish identity for arbitrary text entered by a user.
pub fn same_path(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    fn normalized(path: &str) -> impl Iterator<Item = u8> + '_ {
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        let drive = path.as_bytes().get(1) == Some(&b':');
        path.bytes().enumerate().map(move |(index, b)| match b {
            b'/' => b'\\',
            _ if index == 0 && drive => b.to_ascii_uppercase(),
            _ => b,
        })
    }
    normalized(left).eq(normalized(right))
}

impl ShellExtraction {
    pub fn preserve_original(&mut self) {
        self.keep_initial = true;
        self.reviewed = None;
    }

    fn same_operation(&self, other: &Self) -> bool {
        self.smart == other.smart
            && self.quick == other.quick
            && same_path(&self.path, &other.path)
            && same_path(&self.dest, &other.dest)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Admission {
    Accepted,
    Merged { protected: usize },
    Rejected { protected: usize },
}

impl Admission {
    pub(super) fn message(self) -> Option<String> {
        match self {
            Self::Accepted => None,
            Self::Merged { protected: 0 } => {
                Some("相同的解压请求已在等待中，没有重复添加。".into())
            }
            Self::Merged { protected } => Some(format!(
                "相同的解压请求已合并，已有 {protected} 项改为保留原包。"
            )),
            Self::Rejected { protected: 0 } => {
                Some("解压队列已满。未新增这批任务，请稍后分批重试。".into())
            }
            Self::Rejected { protected } => Some(format!(
                "解压队列已满。未新增这批任务，已有 {protected} 项改为保留原包。"
            )),
        }
    }
}

/// Preserve both raw receipts while there is room. When the whole selection
/// cannot fit, decline all new work. A request to keep a source already in the
/// queue must still reach every matching operation, even at the end of a group.
pub(super) fn enqueue(
    pending: &mut Vec<ShellExtraction>,
    requests: Vec<ShellExtraction>,
) -> Admission {
    if pending.len() + requests.len() <= SHELL_LIMIT {
        let accepted = super::extend_group(pending, requests);
        debug_assert!(accepted);
        return Admission::Accepted;
    }
    let mut additions = Vec::new();
    for item in &requests {
        if !pending.contains(item) && !additions.contains(&item) {
            additions.push(item);
        }
    }
    if pending.len() + additions.len() <= SHELL_LIMIT {
        pending.extend(additions.into_iter().cloned());
        return Admission::Accepted;
    }
    let mut protected = 0;
    let mut rejected = false;
    for item in &requests {
        let mut found = false;
        for prior in pending
            .iter_mut()
            .filter(|prior| prior.same_operation(item))
        {
            found = true;
            if !prior.keep_initial && item.keep_initial {
                prior.preserve_original();
                protected += 1;
            }
        }
        rejected |= !found;
    }
    if rejected {
        Admission::Rejected { protected }
    } else {
        Admission::Merged { protected }
    }
}

/// An oversized keep request is never resolved against the filesystem.
/// Compare only ordinary lexical paths with previously validated pending
/// entries. This cannot schedule work or change any running operation.
pub(super) fn preserve_oversized(
    pending: &mut [ShellExtraction],
    args: &[String],
    cwd: &Path,
) -> usize {
    let eligible = |item: &ShellExtraction| item.smart && item.quick && !item.keep_initial;
    if !pending.iter().any(eligible) {
        return 0;
    }
    let mut protected = 0;
    for arg in args {
        let Ok(path) = super::selection::ordinary_path(arg, cwd) else {
            continue;
        };
        let (Some(source), Some(dest)) = (path.to_str(), path.parent().and_then(Path::to_str))
        else {
            continue;
        };
        for prior in pending.iter_mut().filter(|item| eligible(item)) {
            if same_path(&prior.path, source) && same_path(&prior.dest, dest) {
                prior.preserve_original();
                protected += 1;
            }
        }
    }
    protected
}

/// Only pending, validated tasks are mergeable. Running jobs and their
/// credentials, conflict approvals and integrity receipts are never reused.
pub fn queue_extractions(
    queue: &mut VecDeque<ShellExtraction>,
    incoming: impl IntoIterator<Item = ShellExtraction>,
) {
    for item in incoming {
        let Some(first) = queue.iter().position(|prior| prior.same_operation(&item)) else {
            queue.push_back(item);
            continue;
        };
        // Also reconcile older mixed receipts already in a waiting queue.
        // A later ordinary request cannot weaken a prior keep decision.
        let keep = item.keep_initial
            || queue
                .iter()
                .skip(first)
                .any(|prior| prior.keep_initial && prior.same_operation(&item));
        if keep {
            for prior in queue
                .iter_mut()
                .skip(first)
                .filter(|prior| prior.same_operation(&item))
            {
                prior.preserve_original();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(path: &str, keep_initial: bool) -> ShellExtraction {
        ShellExtraction {
            path: path.into(),
            dest: r"C:\测试".into(),
            smart: true,
            quick: true,
            keep_initial,
            queued_revision: None,
            reviewed: None,
        }
    }

    fn at_capacity() -> Vec<ShellExtraction> {
        (0..SHELL_LIMIT)
            .map(|i| request(&format!(r"C:\测试\{i}.zip"), false))
            .collect()
    }

    #[test]
    fn pending_capacity_does_not_discard_a_more_conservative_request() {
        let mut raw = at_capacity();
        let mut last = raw.last().unwrap().clone();
        last.keep_initial = true;
        assert_eq!(
            enqueue(&mut raw, vec![last.clone()]),
            Admission::Merged { protected: 1 }
        );
        assert_eq!(raw.last(), Some(&last));
        last.keep_initial = false;
        let result = enqueue(&mut raw, vec![last]);
        assert_eq!(result, Admission::Merged { protected: 0 });
        assert!(raw.last().unwrap().keep_initial);
        assert_eq!(raw.len(), SHELL_LIMIT);
        assert!(result.message().unwrap().contains("没有重复添加"));
    }

    #[test]
    fn rejected_group_keeps_all_matching_sources_without_admitting_new_items() {
        let mut raw = at_capacity();
        raw[1] = raw[0].clone();
        raw[2] = raw[0].clone();
        raw[2].quick = false;
        raw[3] = raw[0].clone();
        raw[3].dest = r"C:\不同目录".into();
        let mut expected = raw.clone();
        for i in [0, 1, SHELL_LIMIT - 1] {
            expected[i].keep_initial = true;
        }
        let mut both = request("c:/测试/0.zip", true);
        both.dest = "c:/测试".into();
        let last = expected.last().unwrap().clone();
        let fresh = request(r"C:\测试\new.zip", true);
        let result = enqueue(&mut raw, vec![fresh, both.clone(), both, last]);
        assert_eq!(result, Admission::Rejected { protected: 3 });
        assert!(result.message().unwrap().contains("未新增"));
        assert_eq!(raw, expected);
    }

    #[test]
    fn oversized_keep_is_lexical_and_only_affects_the_pending_quick_destination() {
        let mut raw = at_capacity();
        let mut args = vec!["different.zip".to_string(); SHELL_LIMIT + 1];
        args.extend(["0.zip", "--quick-extract", "c:/测试/127.zip"].map(str::to_owned));
        assert_eq!(
            preserve_oversized(&mut raw, &args, Path::new(r"C:\测试")),
            2
        );
        assert!(raw[0].keep_initial && raw.last().unwrap().keep_initial);
        assert_eq!(
            preserve_oversized(&mut raw, &args, Path::new(r"C:\测试")),
            0
        );
        assert_eq!(raw.iter().filter(|r| r.keep_initial).count(), 2);
        assert_eq!(raw.len(), SHELL_LIMIT);
    }

    #[test]
    fn preexisting_mixed_receipts_never_downgrade_on_a_new_request() {
        let ordinary = request(r"C:\测试\0.zip", false);
        let keep = request(r"C:\测试\0.zip", true);
        let other = request(r"C:\测试\1.zip", false);
        for incoming in [ordinary.clone(), keep.clone()] {
            let mut queue = VecDeque::from([ordinary.clone(), other.clone(), keep.clone()]);
            queue_extractions(&mut queue, [incoming]);
            assert_eq!(queue, [keep.clone(), other.clone(), keep.clone()]);
        }
    }

    #[test]
    fn later_keep_and_earlier_keep_are_both_preserved_in_place() {
        for order in [[false, true], [true, false]] {
            let mut queue = VecDeque::new();
            let mut duplicate = request("c:/测试/原 包.zip", order[1]);
            duplicate.dest = "c:/测试".into();
            queue_extractions(
                &mut queue,
                [
                    request(r"C:\测试\原 包.zip", order[0]),
                    request(r"C:\测试\b.zip", false),
                ],
            );
            queue_extractions(&mut queue, [duplicate]);
            assert_eq!(queue.len(), 2);
            assert_eq!(queue[0], request(r"C:\测试\原 包.zip", true));
            assert_eq!(queue[1], request(r"C:\测试\b.zip", false));
        }
    }

    #[test]
    fn same_leaf_in_another_case_mode_or_directory_is_kept_separate() {
        assert!(same_path(r"C:\测试\Case.zip", "c:/测试/Case.zip"));
        assert!(!same_path(r"C:\测试\Case.zip", "c:/测试/case.zip"));
        assert!(!same_path(r"C:\测试\İ.zip", "c:/测试/i\u{307}.zip"));
        assert!(!same_path(r"C:\测试\é.zip", "c:/测试/e\u{301}.zip"));
        let supplied = request(r"C:\测试\Case.zip", false);
        let mut smart = supplied.clone();
        smart.quick = false;
        smart.keep_initial = true;
        let mut here = smart.clone();
        here.smart = false;
        let mut elsewhere = supplied.clone();
        elsewhere.dest = r"C:\unrelated".into();
        let incoming = [
            supplied,
            smart,
            here,
            elsewhere,
            request(r"C:\测试\case.zip", true),
        ];
        let mut queue = VecDeque::new();
        queue_extractions(&mut queue, incoming.clone());
        queue_extractions(&mut queue, incoming.clone());
        assert_eq!(queue, VecDeque::from(incoming));
    }
}
