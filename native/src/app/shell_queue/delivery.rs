//! Only the dedicated keep-original endpoint reaches this queue. A second
//! Explorer invocation uses the existing task or session, never its password
//! or overwrite consent. A completed operation can be invoked again.
use super::{Hold, Phase, Queue, ShellExtraction, instance};
use instance::same_resolved_path;
use std::{collections::VecDeque, path::Path};

impl Queue {
    fn unresolved(&self) -> Option<u64> {
        match self.phase {
            Phase::Running { job, .. }
            | Phase::Held {
                job,
                reason: Hold::Failure | Hold::Session,
            } => Some(job),
            _ => None,
        }
    }

    pub(in crate::app) fn deliver_keep<'a>(
        &mut self,
        mut requests: Vec<ShellExtraction>,
        path_for_job: impl FnOnce(u64) -> Option<&'a str>,
    ) -> Result<usize, &'static str> {
        if requests.iter().any(|item| {
            !item.quick
                || !item.smart
                || !item.keep_initial
                || !Path::new(&item.path)
                    .parent()
                    .and_then(Path::to_str)
                    .is_some_and(|dir| same_resolved_path(dir, &item.dest))
        }) {
            return Err("快捷解压请求与当前队列不匹配。未添加这批任务，原包保留。");
        }

        let active = self.unresolved().and_then(path_for_job);
        requests.retain(|item| {
            !active.is_some_and(|path| same_resolved_path(&item.path, path))
                && !self.waiting.iter().any(|prior| {
                    prior.quick
                        && prior.smart
                        && prior.keep_initial
                        && same_resolved_path(&item.path, &prior.path)
                        && same_resolved_path(&item.dest, &prior.dest)
                })
        });
        if requests.is_empty() {
            return Ok(0);
        }
        // The process inbox and the UI queue drain independently. Preserve
        // the limit across their boundary and never admit a prefix.
        let mut additions = VecDeque::new();
        instance::queue_extractions(&mut additions, requests);
        let count = additions.len();
        if self.waiting.len() + count > instance::SHELL_LIMIT {
            return Err("快捷解压队列已满。未添加这批任务，请稍后分批重试。");
        }
        self.waiting.append(&mut additions);
        self.changed();
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_queue::{Outcome, Update};

    fn quick(leaf: &str) -> ShellExtraction {
        ShellExtraction {
            path: format!(r"C:\测试\{leaf}"),
            dest: r"C:\测试".into(),
            quick: true,
            smart: true,
            keep_initial: true,
            queued_revision: None,
            reviewed: None,
        }
    }

    #[test]
    fn a_paused_password_does_not_release_the_next_job_or_create_another_reader() {
        let mut q = Queue::default();
        let a = quick("A.7z");
        let b = quick("B.zip");
        q.started(7);
        assert_eq!(
            q.deliver_keep(vec![a.clone(), b.clone(), b.clone()], |_| Some(&a.path)),
            Ok(1)
        );
        q.finished(7, Outcome::Session);
        let command = q.command(7, Update::Clear);
        let alias = ShellExtraction {
            path: "c:/测试/A.7z".into(),
            ..a.clone()
        };
        assert_eq!(
            q.deliver_keep(vec![alias, b.clone()], |_| Some(&a.path)),
            Ok(0)
        );
        assert_eq!(q.command(7, Update::Clear), command);
        assert_eq!(q.len(), 1);
        assert!(q.next().is_none());
        q.started(8);
        assert_eq!(
            q.deliver_keep(vec![a.clone()], |id| {
                assert_eq!(id, 8);
                Some(&a.path)
            }),
            Ok(0)
        );
        q.finished(8, Outcome::Complete);
        assert_eq!(q.next(), Some(b));
        q.started(9);
        assert_eq!(
            q.deliver_keep(vec![a.clone()], |_| Some(r"C:\测试\B.zip")),
            Ok(1)
        );
        q.finished(9, Outcome::Complete);
        assert_eq!(q.next(), Some(a));
    }

    #[test]
    fn failure_is_reserved_until_skipped_and_new_paths_keep_their_order() {
        let mut q = Queue::default();
        q.started(17);
        q.finished(17, Outcome::Failed);
        let a = quick("A.7z");
        let other = quick("a.7z");
        assert_eq!(
            q.deliver_keep(vec![a.clone(), other.clone()], |_| Some(&a.path)),
            Ok(1)
        );
        assert!(q.apply(q.command(17, Update::Skip)));
        assert_eq!(q.deliver_keep(vec![a.clone()], |_| unreachable!()), Ok(1));
        assert_eq!(q.next(), Some(other));
        assert_eq!(q.next(), Some(a));
    }

    #[test]
    fn no_partial_admission_or_implicit_defaults_after_another_launch() {
        let mut q = Queue::for_settings(false);
        let files = (0..instance::SHELL_LIMIT - 1)
            .map(|i| quick(&i.to_string()))
            .collect();
        assert_eq!(
            q.deliver_keep(files, |_| None),
            Ok(instance::SHELL_LIMIT - 1)
        );
        let earlier = q.defaults_review().unwrap();
        assert!(
            q.deliver_keep(vec![quick("0"), quick("A"), quick("B")], |_| None)
                .is_err()
        );
        assert_eq!(q.defaults_review(), Some(earlier));
        assert_eq!(
            q.deliver_keep(vec![quick("0"), quick("A")], |_| None),
            Ok(1)
        );
        assert_eq!(q.len(), instance::SHELL_LIMIT);
        q.resolve_defaults(earlier, true);
        assert!(q.next().is_none());
        assert_eq!(q.defaults_review().unwrap().count, instance::SHELL_LIMIT);
    }

    #[test]
    fn a_different_verb_or_destination_is_not_a_shared_keep_request() {
        let a = quick("A.7z");
        for b in [
            ShellExtraction {
                quick: false,
                ..a.clone()
            },
            ShellExtraction {
                keep_initial: false,
                ..a.clone()
            },
            ShellExtraction {
                smart: false,
                ..a.clone()
            },
            ShellExtraction {
                dest: r"C:\其他".into(),
                ..a.clone()
            },
        ] {
            let mut q = Queue::default();
            assert!(q.deliver_keep(vec![a.clone(), b], |_| None).is_err());
            assert!(q.is_empty());
        }
    }
}
