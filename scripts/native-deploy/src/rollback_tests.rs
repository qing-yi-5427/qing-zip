//! Exercise every forward file step and every changed registration value.
//! No files, locks or registration handles are opened by this model.
use super::*;

pub(super) fn check(
    old: &Files,
    new: &Files,
    before: &registration::Entries,
    after: &registration::Entries,
) -> usize {
    let changes = plan(old, new, old).unwrap();
    let file_steps = changes.take.len() + changes.put.len();
    let registry_steps = before
        .keys()
        .chain(after.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|&key| before.get(key) != after.get(key))
        .count();
    let steps = file_steps + registry_steps;
    for fail in 0..steps {
        let mut n = 0;
        let mut files = old.clone();
        let mut backup = Files::new();
        let mut record = duplicate_entries(before);
        let result = switch(
            &changes,
            |action| {
                if matches!(action, Action::Keep(_) | Action::Publish(_)) {
                    if n == fail {
                        return Err("injected file error".into());
                    }
                    n += 1;
                }
                match action {
                    Action::Keep(name) => {
                        let previous = files.remove(name).unwrap();
                        assert_eq!(previous, old[name]);
                        assert!(backup.insert(name.into(), previous).is_none());
                    }
                    Action::Publish(name) => {
                        assert!(files.insert(name.into(), new[name].clone()).is_none())
                    }
                    Action::Withdraw(name) => {
                        assert_eq!(files.remove(name).as_ref(), new.get(name))
                    }
                    Action::Restore(name) => assert!(
                        files
                            .insert(name.into(), backup.remove(name).unwrap())
                            .is_none()
                    ),
                }
                Ok(())
            },
            || replace_memory(&mut record, after, fail + 1 - file_steps),
        );
        assert!(result.unwrap_err().contains("injected"));
        assert_eq!(&files, old);
        assert_eq!(&record, before);
        assert!(backup.is_empty());
    }
    steps
}
