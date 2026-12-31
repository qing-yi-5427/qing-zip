//! Creation history can retain the exact files a writer published. Only the
//! separate integrity test can confirm archive contents. No files stay open
//! in history. Reopen exactly these names, never a rediscovered family.
use super::{
    digest, engine_stream, CreationCapture, EngineOptions, Evidence, JobControl, OutputPart,
    PinnedSource, UNCONFIRMED,
};
use crate::engine::edit_source::PublishedIdentity;
use std::{
    fmt,
    fs::File,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

pub(super) struct Member {
    path: PathBuf,
    reported: Option<Box<str>>,
    identity: PublishedIdentity,
    digest: [u8; 32],
}

impl From<OutputPart<Evidence>> for Member {
    fn from(part: OutputPart<Evidence>) -> Self {
        Self {
            path: part.path,
            reported: part.reported,
            identity: part.proof.object.into_identity(),
            digest: part.proof.digest,
        }
    }
}

impl Member {
    fn verify(&self, file: &File, ctl: &JobControl, buf: &mut [u8]) -> Result<(), String> {
        ctl.check()?;
        if !self.identity.matches(file)? || digest(file, ctl, buf)? != self.digest {
            return Err(UNCONFIRMED.into());
        }
        Ok(())
    }
}

/// One-shot handoff for a create that explicitly omitted the integrity test.
/// A verified creation never receives this token, even if its test fails.
/// Writers must support optional evidence without changing how they publish.
pub struct CopyCapture(CreationCapture);

impl CopyCapture {
    pub fn install(opts: &mut EngineOptions, target: &str) -> Option<Self> {
        if opts.creation_capture.is_some() || opts.created_check.is_some() {
            return None;
        }
        Some(Self(CreationCapture::install(opts, target)))
    }

    /// Consume only on success. Use the identities and digests recorded by
    /// the writer. The reported paths can only narrow eligibility and are
    /// never opened here. Preserve the existing numeric order exactly.
    pub fn finish(self, outputs: &[String]) -> Option<CopyProof> {
        let parts = self.0.take_ordered(outputs)?;
        if !parts.iter().zip(outputs).all(|(part, name)| {
            part.reported.as_deref().or_else(|| part.path.to_str()) == Some(name.as_str())
        }) {
            return None;
        }
        Some(CopyProof(parts.into_iter().map(Member::from).collect()))
    }
}

/// In-process evidence only. Reusing a file ID for an identical byte stream
/// cannot be distinguished after the original metadata handle has closed.
#[derive(Clone)]
pub struct CopyProof(pub(super) Arc<[Member]>);

impl fmt::Debug for CopyProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CopyProof")
            .field("volume_count", &self.0.len())
            .finish()
    }
}

/// Hold through publication. A consumer resolving a path later may see a
/// changed file once this guard has been released.
#[must_use = "Keep the output pins alive through publication"]
pub struct PinnedCopy {
    paths: Vec<String>,
    _tail: Vec<File>,
    _anchor: PinnedSource,
}

impl PinnedCopy {
    /// Exact absolute names of the pinned regular files, in volume order.
    pub fn paths(&self) -> &[String] {
        &self.paths
    }
}

impl CopyProof {
    /// Call off the UI thread with the selected row's complete output list.
    /// The caller must still reject a stale or cancelled offer at publication.
    pub fn pin_for_copy(
        &self,
        expected_outputs: &[String],
        cancel: Arc<AtomicBool>,
    ) -> Result<PinnedCopy, String> {
        let ctl = JobControl {
            cancelled: cancel,
            ..JobControl::default()
        };
        ctl.check()?;
        let result = self.pin(expected_outputs, &ctl);
        ctl.check()?;
        result.map_err(|_| UNCONFIRMED.into())
    }

    fn pin(&self, expected: &[String], ctl: &JobControl) -> Result<PinnedCopy, String> {
        let (first, rest) = self.0.split_first().ok_or(UNCONFIRMED)?;
        if self.0.len() != expected.len() {
            return Err(UNCONFIRMED.into());
        }
        // The sealed manifest already excludes duplicates. Compare complete
        // strings in order before any I/O, including the writer's spelling.
        // A relative receipt must never be resolved again against a new CWD.
        let mut paths = Vec::with_capacity(expected.len());
        for (part, name) in self.0.iter().zip(expected) {
            ctl.check()?;
            let absolute = part.path.to_str().ok_or(UNCONFIRMED)?;
            if name != part.reported.as_deref().unwrap_or(absolute) {
                return Err(UNCONFIRMED.into());
            }
            paths.push(absolute.to_owned());
        }

        // ordered_files constructs all members from one absolute base. The
        // first pin protects every shared ancestor until the last leaf drops.
        let anchor = engine_stream::pin(&first.path)?;
        let mut buf = vec![0; 256 * 1024];
        first.verify(&anchor, ctl, &mut buf)?;
        let mut tail = Vec::with_capacity(rest.len());
        for part in rest {
            ctl.check()?;
            let file = engine_stream::open_source_leaf(&part.path).map_err(|_| UNCONFIRMED)?;
            part.verify(&file, ctl, &mut buf)?;
            tail.push(file);
        }
        Ok(PinnedCopy {
            paths,
            _tail: tail,
            _anchor: anchor,
        })
    }
}
