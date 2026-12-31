//! Test-only boundary. Delegate every ordinary operation to the exact
//! release implementation, except for one explicitly armed pre-write fault.
use super::*;
pub use crate::disk::{
    directory, discard_checked, observed, preflight_removal, valid_component, valid_root,
};
use std::{cell::RefCell, path::PathBuf};

struct Attempt {
    root: PathBuf,
    fail: String,
    steps: Vec<String>,
}
thread_local! {
    static ACTIVE: RefCell<Option<Attempt>> = const { RefCell::new(None) };
}

pub fn arm(root: &Path, fail: &str) {
    assert!(
        ACTIVE
            .replace(Some(Attempt {
                root: root.into(),
                fail: fail.into(),
                steps: Vec::new(),
            }))
            .is_none()
    );
}

pub fn finish() -> Vec<String> {
    ACTIVE.take().unwrap().steps
}

fn before(src: &Path, dst: &Path, copy: bool) -> Result<()> {
    ACTIVE.with_borrow_mut(|active| {
        let Some(a) = active else { return Ok(()) };
        let next = a.root.join(PENDING).join("new");
        let saved = a.root.join(PENDING).join("previous");
        let (phase, relative) = if copy {
            ("stage", dst.strip_prefix(&next).unwrap())
        } else if let Ok(rel) = dst.strip_prefix(&saved) {
            ("backup", rel)
        } else if let Ok(rel) = dst.strip_prefix(&next) {
            ("withdraw", rel)
        } else if let Ok(rel) = src.strip_prefix(&next) {
            ("publish", rel)
        } else {
            ("restore", src.strip_prefix(&saved).unwrap())
        };
        let step = format!("{phase}|{}", relative.to_str().unwrap().replace('\\', "/"));
        a.steps.push(step.clone());
        if a.fail == step {
            return Err(format!("injected file failure {step}"));
        }
        Ok(())
    })
}

pub fn copy(src: &Path, dst: &Path, sha: &str) -> Result<()> {
    before(src, dst, true)?;
    disk::copy(src, dst, sha)
}

pub fn move_checked(src: &Path, dst: &Path, sha: &str) -> Result<()> {
    before(src, dst, false)?;
    disk::move_checked(src, dst, sha)
}
