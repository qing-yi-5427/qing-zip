//! Bind a confirmation to the selected local roots without keeping a handle
//! open across the dialog. This is not a recursive snapshot of a folder.
use super::*;

const CHANGED: &str = "所选来源已变化或无法核对，未执行操作。请刷新后重新选择。";

#[derive(Debug)]
pub struct ReviewedSelection(Vec<[u8; 32]>);

fn fingerprint(path: &Path) -> Result<[u8; 32], String> {
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    // Includes the volume, file ID and ChangeTime. LastWriteTime alone
    // can be restored by an editor even if the same file was overwritten.
    operation_preview::stamp(path, &mut hash)?;
    Ok(hash.finalize().into())
}

impl ReviewedSelection {
    pub fn capture(inputs: &[String], cancelled: impl Fn() -> bool) -> Result<Self, String> {
        let mut parents = CheckedDirectories::default();
        let mut roots = Vec::with_capacity(inputs.len());
        for input in inputs {
            if cancelled() {
                return Err("已取消核对。".into());
            }
            let path = local_path(input)?;
            parents.check(path.parent().ok_or("缺少源父目录")?)?;
            roots.push(fingerprint(&path)?);
        }
        Ok(Self(roots))
    }

    pub(in crate::engine) fn check_count(&self, count: usize) -> Result<(), String> {
        if count == 0 || self.0.len() != count {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    // Call after pinning the source and its parent, before publishing or
    // staging a selected root. Order and spelling are part of the approval.
    pub(in crate::engine) fn check(&self, index: usize, path: &Path) -> Result<(), String> {
        let expected = self.0.get(index).ok_or(CHANGED)?;
        if fingerprint(path).as_ref().ok() != Some(expected) {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn confirmation_covers_every_selected_root_before_copy_or_archive_staging() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("empty");
    fs::create_dir(&dest).unwrap();
    let archive = tmp.path().join("target.zip");
    // Preparation receives its listing directly. No encoder or move cleanup.
    fs::write(&archive, b"placeholder").unwrap();
    let a = tmp.path().join("a.txt");
    let b = tmp.path().join("b.txt");
    fs::write(&a, b"first").unwrap();
    fs::write(&b, b"second").unwrap();
    let inputs = [a.display().to_string(), b.display().to_string()];
    assert!(ReviewedSelection::capture(&inputs, || true).is_err());
    let roots = ReviewedSelection::capture(&inputs, || false).unwrap();
    assert!(roots.check_count(1).is_err());
    assert!(roots.check(0, &b).is_err());
    let options = EngineOptions {
        reviewed_local_inputs: Some(Arc::new(roots)),
        ..Default::default()
    };
    assert!(
        serde_json::to_value(&options)
            .unwrap()
            .get("reviewed_local_inputs")
            .is_none()
    );
    let prepare = || archive_add::prepare(&archive, &inputs, "", &options, &[]);
    drop(prepare().unwrap());
    // Leave the original object alive and preserve all visible file details.
    let original = tmp.path().join("previous");
    fs::rename(&b, &original).unwrap();
    fs::write(&b, b"second").unwrap();
    let time = fs::metadata(&original).unwrap().modified().unwrap();
    File::options()
        .write(true)
        .open(&b)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(fs::metadata(&b).unwrap().modified().unwrap(), time);
    assert_eq!(prepare().err().as_deref(), Some(CHANGED));
    assert_eq!(
        archive_add::prepare_move(&archive, &inputs, "", &options, &[])
            .err()
            .as_deref(),
        Some(CHANGED)
    );
    assert_eq!(
        transfer(&inputs, dest.to_str().unwrap(), false, &options)
            .err()
            .as_deref(),
        Some(CHANGED)
    );
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    assert_eq!(fs::read(&archive).unwrap(), b"placeholder");
    assert_eq!(fs::read(&a).unwrap(), b"first");
    assert_eq!(fs::read(&b).unwrap(), fs::read(original).unwrap());
}
