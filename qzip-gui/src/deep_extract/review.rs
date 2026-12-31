//! Bind the original files shown before explicit group recycle consent.
//! Keep only their revisions during the dialog. The user can still close or
//! edit them, in which case the worker rejects the stale selection.
use qzip_core::engine::{JobControl, ReviewedInput};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct ReviewedSources(Vec<(String, String)>);

impl ReviewedSources {
    pub fn capture<'a>(
        paths: impl IntoIterator<Item = &'a str>,
        control: &JobControl,
    ) -> Result<Self, String> {
        let mut sources = Vec::new();
        for path in paths {
            let file = Path::new(path);
            if !file.is_absolute() {
                return Err("请使用完整的原包路径。".into());
            }
            let pin = ReviewedInput::capture(file, control)
                .map_err(|e| format!("无法核对原包 {path}。请关闭回收后重试。{e}"))?;
            sources.push((path.to_owned(), pin.revision().to_owned()));
        }
        if sources.is_empty() {
            return Err("未选择要核对的原包。".into());
        }
        Ok(Self(sources))
    }

    pub(crate) fn single_revision(&self, path: &str) -> Option<&str> {
        match self.0.as_slice() {
            [(source, revision)] if source == path => Some(revision),
            _ => None,
        }
    }

    // Called after acquiring the session's existing ArchiveRecycleGuards.
    // A failed guard already disables recycling for the whole group.
    pub(super) fn verify(self, inputs: &[String], control: &JobControl) -> Result<(), String> {
        if inputs.len() != self.0.len() {
            return Err("原包数量已改变，请重新核对。".into());
        }
        for ((path, revision), input) in self.0.into_iter().zip(inputs) {
            if &path != input {
                return Err("原包路径已改变，请重新核对。".into());
            }
            ReviewedInput::checked(Path::new(input), Some(&revision), control)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_replacement_after_queueing_is_rejected_with_the_worker_guard_held() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("queued.zip");
        let input = root.path().join("entry.txt");
        std::fs::write(&input, b"entry").unwrap();
        let path = file.display().to_string();
        crate::create_zip(path.clone(), vec![input.display().to_string()]).unwrap();
        let ctl = JobControl::new();
        let queued = ReviewedSources::capture([path.as_str()], &ctl).unwrap();
        let request = qzip_core::operations::Request {
            inputs: vec![path],
            ..Default::default()
        };
        let original = root.path().join("first.zip");
        std::fs::rename(&file, &original).unwrap();
        std::fs::copy(&original, &file).unwrap();
        let guards = super::super::acquire_sources(&request).unwrap();
        assert!(queued.verify(&request.inputs, &ctl).is_err());
        drop(guards);
        assert_eq!(
            std::fs::read(original).unwrap(),
            std::fs::read(file).unwrap()
        );
    }

    #[test]
    fn group_review_rejects_reordered_missing_or_replaced_inputs_before_dispatch() {
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("sample.txt");
        let mut paths = vec![];
        for (i, text) in ["first", "second"].into_iter().enumerate() {
            std::fs::write(&input, text).unwrap();
            let path = root
                .path()
                .join(format!("item-{i}.zip"))
                .display()
                .to_string();
            crate::create_zip(path.clone(), vec![input.display().to_string()]).unwrap();
            paths.push(path);
        }
        let ctl = JobControl::new();
        let review = || ReviewedSources::capture(paths.iter().map(String::as_str), &ctl).unwrap();
        review().verify(&paths, &ctl).unwrap();
        assert!(review().verify(&paths[1..], &ctl).is_err());
        let mut other = paths.clone();
        other.reverse();
        assert!(review().verify(&other, &ctl).is_err());
        let before = review();
        std::fs::copy(&paths[0], &paths[1]).unwrap();
        assert!(before.verify(&paths, &ctl).is_err());
        assert!(paths.iter().all(|p| Path::new(p).is_file()));
    }
}
