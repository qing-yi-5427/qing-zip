//! Optional one-operation handoff from final publication to testing or copy.
//! A retained metadata reference prevents an object ID being recycled. It
//! grants no read access and is never used as proof that the bytes survived.
mod copy;
pub use copy::{CopyCapture, CopyProof, PinnedCopy};

use super::{edit_source::PublishedObject, EngineOptions, JobControl};
use crate::engine_stream::{self, PinnedSource};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};

pub const UNCONFIRMED: &str = "无法确认当前文件仍是刚创建的版本。请检查保存位置。";

struct Evidence {
    object: PublishedObject,
    digest: [u8; 32],
}

struct Capture {
    base: Option<PathBuf>,
    split: bool,
    files: Mutex<Option<HashMap<PathBuf, Evidence>>>,
    confirmed: OnceLock<Confirmed>,
}

struct Confirmed {
    revision: String,
    proof: CopyProof,
}

#[derive(Clone)]
pub struct CreationCapture(Arc<Capture>);

#[derive(Clone)]
pub struct CreatedCheck(Arc<Check>);

struct Check {
    capture: Arc<Capture>,
    pending: Mutex<Option<Vec<OutputPart<Evidence>>>>,
    input: OnceLock<MatchedInput>,
}

struct MatchedInput {
    cancelled: Arc<AtomicBool>,
    members: Arc<[copy::Member]>,
}

struct OutputPart<T> {
    path: PathBuf,
    // A writer may report a relative name or accept either slash. Keep
    // that exact receipt spelling only if it differs from the pinned path.
    reported: Option<Box<str>>,
    proof: T,
}

pub(crate) struct CreatedInput {
    pub(crate) anchor: PinnedSource,
    pub(crate) parts: Vec<(PathBuf, File)>,
    pub(crate) split: bool,
    /// SHA-256 in the same numeric order as the outputs, including the anchor.
    pub(crate) digests: Vec<[u8; 32]>,
}

fn absolute(path: &Path) -> Option<PathBuf> {
    if path.file_name().is_none() {
        return None;
    }
    std::path::absolute(path).ok()
}

impl CreationCapture {
    pub fn install(opts: &mut EngineOptions, target: &str) -> Self {
        let capture = Self(Arc::new(Capture {
            base: absolute(Path::new(target)),
            split: opts.volume_bytes.is_some(),
            files: Mutex::new(Some(HashMap::new())),
            confirmed: OnceLock::new(),
        }));
        opts.creation_capture = Some(capture.clone());
        opts.created_check = None;
        capture
    }

    fn record(&self, path: Option<PathBuf>, proof: Option<Evidence>) {
        let Ok(mut slot) = self.0.files.lock() else {
            return;
        };
        let Some(files) = slot.as_mut() else { return };
        if let (Some(path), Some(proof)) = (path, proof) {
            if files.len() < 65535 && !files.contains_key(&path) {
                files.insert(path, proof);
                return;
            }
        }
        // Poison the whole set on any missing or duplicate publication.
        let discarded = slot.take();
        drop(slot);
        drop(discarded);
    }

    fn take_ordered(&self, outputs: &[String]) -> Option<Vec<OutputPart<Evidence>>> {
        let files = self.0.files.lock().ok()?.take()?;
        ordered_files(self.0.base.as_ref()?, self.0.split, outputs, files)
    }

    pub fn take_for_test(
        &self,
        outputs: &[String],
        opts: &mut EngineOptions,
    ) -> Result<String, String> {
        let ordered = self.take_ordered(outputs).ok_or(UNCONFIRMED)?;
        let first = ordered[0].path.to_str().ok_or(UNCONFIRMED)?.to_owned();
        opts.creation_capture = None;
        opts.created_check = Some(CreatedCheck(Arc::new(Check {
            capture: self.0.clone(),
            pending: Mutex::new(Some(ordered)),
            input: OnceLock::new(),
        })));
        Ok(first)
    }

    pub fn matches_receipt(&self, value: &serde_json::Value) -> bool {
        value["valid"] == true
            && self.0.confirmed.get().is_some_and(|expected| {
                value["archive_revision"].as_str() == Some(expected.revision.as_str())
            })
    }

    /// Only the original successful test receipt can release this row's
    /// process-local evidence. No proof can be rebuilt from JSON alone.
    pub fn copy_proof(&self, receipt: &serde_json::Value) -> Option<CopyProof> {
        if !self.matches_receipt(receipt) {
            return None;
        }
        Some(self.0.confirmed.get()?.proof.clone())
    }
}

/// Release even metadata references before the rollback journal discards
/// committed volumes. A cancelled or failed set must never be retested.
pub(crate) fn discard(ctl: &JobControl) {
    if let Some(capture) = &ctl.creation_capture {
        capture.record(None, None);
    }
}

fn ordered_files<T>(
    base: &Path,
    split: bool,
    outputs: &[String],
    mut files: HashMap<PathBuf, T>,
) -> Option<Vec<OutputPart<T>>> {
    if outputs.is_empty() || outputs.len() != files.len() || (!split && outputs.len() != 1) {
        return None;
    }
    let mut names = HashMap::with_capacity(outputs.len());
    for output in outputs {
        let path = absolute(Path::new(output))?;
        if !files.contains_key(&path) || names.insert(path, output.as_str()).is_some() {
            return None;
        }
    }
    (1..=outputs.len())
        .map(|index| {
            let mut path = base.to_path_buf();
            if split {
                path.as_mut_os_string().push(format!(".{index:03}"));
            }
            let proof = files.remove(&path)?;
            let spelling = names.remove(&path)?;
            let reported = (path.to_str() != Some(spelling)).then(|| spelling.into());
            Some(OutputPart {
                path,
                reported,
                proof,
            })
        })
        .collect()
}

/// Before handing an ordinary file back to a caller restore its original offset,
/// including when the check is cancelled midway through a read.
fn digest(mut file: &File, ctl: &JobControl, buf: &mut [u8]) -> Result<[u8; 32], String> {
    ctl.check()?;
    let pos = file.stream_position().map_err(|_| UNCONFIRMED)?;
    let result = (|| {
        file.rewind().map_err(|_| UNCONFIRMED)?;
        let mut hash = Sha256::new();
        loop {
            ctl.check()?;
            let n = file.read(buf).map_err(|_| UNCONFIRMED)?;
            if n == 0 {
                return Ok(hash.finalize().into());
            }
            hash.update(&buf[..n]);
        }
    })();
    file.seek(SeekFrom::Start(pos)).map_err(|_| UNCONFIRMED)?;
    result
}

pub(in crate::engine) fn matches_digest(
    file: &File,
    expected: &[u8; 32],
    ctl: &JobControl,
) -> Result<bool, String> {
    Ok(digest(file, ctl, &mut vec![0; 256 * 1024])? == *expected)
}

/// Does not change publication or rollback. Commit this only after the exact
/// pre-captured object has been renamed to the final name.
pub(crate) struct Pending(Option<(CreationCapture, Option<PathBuf>, Option<Evidence>)>);
impl Pending {
    pub(crate) fn commit(self) {
        if let Some((capture, target, evidence)) = self.0 {
            capture.record(target, evidence);
        }
    }
}

pub(crate) fn prepare(target: &Path, file: &File, ctl: &JobControl) -> Pending {
    Pending(ctl.creation_capture.as_ref().map(|capture| {
        let proof = PublishedObject::capture(file)
            .and_then(|object| {
                digest(file, ctl, &mut vec![0; 256 * 1024])
                    .map(|digest| Evidence { object, digest })
            })
            .ok();
        (capture.clone(), absolute(target), proof)
    }))
}

pub(super) fn prepare_staged(
    target: &Path,
    staged: &Path,
    ctl: &JobControl,
) -> Result<Pending, String> {
    let Some(capture) = &ctl.creation_capture else {
        return Ok(Pending(None));
    };
    let pending = match engine_stream::pin(staged) {
        Ok(file) => prepare(target, &file, ctl),
        // Inability to prove the input is not a reason to fail a creation.
        // Poison verification only when this publication really succeeds.
        Err(_) => Pending(Some((capture.clone(), None, None))),
    };
    ctl.check()?;
    Ok(pending)
}

/// For an already committed exclusive output whose writer calculated SHA-256
/// while streaming the exact bytes. Do not substitute an input object's ID.
pub(crate) fn record_digest(target: &Path, file: &File, digest: [u8; 32], ctl: &JobControl) {
    if let Some(capture) = &ctl.creation_capture {
        let proof = PublishedObject::capture(file)
            .ok()
            .map(|object| Evidence { object, digest });
        capture.record(absolute(target), proof);
    }
}

impl CreatedCheck {
    /// True only after every published file has been independently matched
    /// and pinned for this test. This does not imply successful decoding.
    pub fn input_confirmed(&self) -> bool {
        self.0.input.get().is_some()
    }

    pub(crate) fn pin(&self, path: &Path, ctl: &JobControl) -> Result<CreatedInput, String> {
        let files = self
            .0
            .pending
            .lock()
            .map_err(|_| UNCONFIRMED)?
            .take()
            .ok_or(UNCONFIRMED)?;
        let result = self.pin_files(path, files, ctl);
        ctl.check()?;
        let (pinned, members) = result.map_err(|_| UNCONFIRMED)?;
        self.0
            .input
            .set(MatchedInput {
                cancelled: ctl.cancelled.clone(),
                members: members.into(),
            })
            .map_err(|_| UNCONFIRMED)?;
        Ok(pinned)
    }

    fn pin_files(
        &self,
        path: &Path,
        files: Vec<OutputPart<Evidence>>,
        ctl: &JobControl,
    ) -> Result<(CreatedInput, Vec<copy::Member>), String> {
        ctl.check()?;
        let split = self.0.capture.split;
        let first = &files[0].path;
        if path != first {
            return Err(UNCONFIRMED.into());
        }
        let anchor = engine_stream::pin(first)?;
        let mut parts = Vec::with_capacity(if split { files.len() } else { 0 });
        let mut digests = Vec::with_capacity(files.len());
        let mut members = Vec::with_capacity(files.len());
        let mut buf = vec![0; 256 * 1024];
        for (index, part) in files.into_iter().enumerate() {
            ctl.check()?;
            let file = if index == 0 {
                anchor.try_clone()
            } else {
                engine_stream::open_source_leaf(&part.path)
            }
            .map_err(|_| UNCONFIRMED)?;
            if !part.proof.object.matches(&file)?
                || digest(&file, ctl, &mut buf)? != part.proof.digest
            {
                return Err(UNCONFIRMED.into());
            }
            digests.push(part.proof.digest);
            if split {
                parts.push((part.path.clone(), file));
            }
            members.push(copy::Member::from(part));
        }
        let pinned = CreatedInput {
            anchor,
            parts,
            split,
            digests,
        };
        Ok((pinned, members))
    }

    /// Only the reader calls this after a successful, uncancelled test on
    /// this pinned input and before releasing its handles.
    pub(crate) fn confirm(&self, revision: &str) -> Result<(), String> {
        let input = self.0.input.get().ok_or(UNCONFIRMED)?;
        if input.cancelled.load(Ordering::SeqCst) {
            return Err("operation cancelled".into());
        }
        if revision.is_empty() {
            return Err(UNCONFIRMED.into());
        }
        self.0
            .capture
            .confirmed
            .set(Confirmed {
                revision: revision.to_owned(),
                proof: CopyProof(input.members.clone()),
            })
            .map_err(|_| UNCONFIRMED.into())
    }
}

#[cfg(test)]
mod tests;
