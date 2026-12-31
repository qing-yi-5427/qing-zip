//! No OS adapter or live registration is used in any of these tests.
use super::*;
const EXE: &str = r"C:\Program Files\qing-zip\qing-zip.exe";

#[derive(Default)]
struct Memory {
    values: Values,
    unknown: bool,
    written: Vec<Field>,
    pruned: usize,
    fail_at: Option<usize>,
    takeover: bool,
    fail_prune: bool,
}
impl Store for Memory {
    fn read(&self) -> Result<Values, String> {
        if self.unknown {
            return Err(FOREIGN.into());
        }
        Ok(self.values.clone())
    }
    fn replace(
        &mut self,
        field: Field,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) -> Result<(), String> {
        let i = field as usize;
        assert_eq!(self.values[i].as_deref(), before);
        if self.fail_at == Some(self.written.len()) {
            self.fail_at = None;
            if self.takeover {
                self.values = owned(r"D:\other\qing-zip.exe");
            }
            return Err("injected failure".into());
        }
        self.values[i] = after.map(Vec::from);
        self.written.push(field);
        Ok(())
    }
    fn prune(&mut self) -> Result<(), String> {
        assert_eq!(self.values, EMPTY);
        if self.fail_prune {
            return Err("injected cleanup failure".into());
        }
        self.pruned += 1;
        Ok(())
    }
}

#[test]
fn open_verb_recognizes_exact_owner_and_preserves_other_values() {
    let expected = owned(EXE);
    assert_eq!(labels(EXE)[2], format!("\"{EXE}\" \"%1\""));
    assert_eq!(state(&expected, &expected), Ok(true));
    assert_eq!(state(&EMPTY, &expected), Ok(false));
    let mut changed = expected.clone();
    changed[2] = None;
    let mut trailing = expected.clone();
    trailing[0].as_mut().unwrap().extend_from_slice(&[7, 0]);
    for values in [changed, trailing, owned(r"D:\Portable\qing-zip.exe")] {
        let mut store = Memory {
            values: values.clone(),
            ..Default::default()
        };
        for enable in [false, true] {
            assert!(apply(&mut store, &expected, enable).is_err());
            assert_eq!(store.values, values);
            assert!(store.written.is_empty());
            assert_eq!(store.pruned, 0);
        }
    }
}

#[test]
fn extra_values_and_unknown_child_keys_block_both_actions() {
    let owner = owned(EXE);
    assert!(validate_shape(&owner, (1, 2), Some((0, 1))).is_ok());
    assert!(validate_shape(&EMPTY, (0, 0), None).is_ok());
    for (root, command) in [
        ((1, 3), Some((0, 1))), // foreign root or custom action
        ((2, 2), Some((0, 1))), // unknown child
        ((1, 2), Some((0, 2))), // DelegateExecute
        ((1, 2), Some((1, 1))), // data nested under command
        ((1, 2), None),
    ] {
        assert!(validate_shape(&owner, root, command).is_err());
    }
    for values in [EMPTY, owner.clone()] {
        let mut store = Memory {
            values,
            unknown: true,
            ..Default::default()
        };
        for enable in [true, false] {
            assert!(apply(&mut store, &owner, enable).is_err());
        }
        assert!(store.written.is_empty());
        assert_eq!(store.pruned, 0);
    }
}

#[test]
fn guarded_changes_are_idempotent_and_the_command_is_installed_last() {
    let owner = owned(EXE);
    let mut reg = Memory::default();
    assert_eq!(apply(&mut reg, &owner, false), Ok(false));
    assert_eq!(apply(&mut reg, &owner, true), Ok(true));
    assert_eq!(apply(&mut reg, &owner, true), Ok(false));
    assert_eq!(reg.written, [Field::Title, Field::Icon, Field::Command]);
    assert_eq!(reg.values, owner);
    assert_eq!(apply(&mut reg, &owner, false), Ok(true));
    assert_eq!(apply(&mut reg, &owner, false), Ok(false));
    assert_eq!(
        &reg.written[3..],
        &[Field::Command, Field::Icon, Field::Title]
    );
    assert_eq!(reg.values, EMPTY);
    assert_eq!(reg.pruned, 1);
}

#[test]
fn partial_edits_restore_only_the_reviewed_prefix() {
    let owner = owned(EXE);
    for enable in [true, false] {
        let before = if enable { EMPTY } else { owner.clone() };
        for fail in 0..3 {
            let mut reg = Memory {
                values: before.clone(),
                fail_at: Some(fail),
                ..Default::default()
            };
            assert!(apply(&mut reg, &owner, enable).is_err());
            assert_eq!(reg.values, before);
        }
        let mut reg = Memory {
            values: before,
            fail_at: Some(1),
            takeover: true,
            ..Default::default()
        };
        assert!(apply(&mut reg, &owner, enable).is_err());
        assert_eq!(reg.values, owned(r"D:\other\qing-zip.exe"));
        assert_eq!(reg.written.len(), 1);
        assert_eq!(reg.pruned, 0);
    }
    let mut reg = Memory {
        values: owner.clone(),
        fail_prune: true,
        ..Default::default()
    };
    assert!(apply(&mut reg, &owner, false).is_err());
    assert_eq!(reg.values, owner);
}
