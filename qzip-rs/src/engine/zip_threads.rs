//! A scheduling hint for ordinary ZIP creation. These counts must never
//! authorize an input, suppress validation or determine the output list.
use super::EngineOptions;

// On the paired level-5 corpus 256 KiB still favored a single encoder;
// parallelism approached break-even at 512 KiB. Keep larger batches automatic.
const SMALL_BYTES: u64 = 256 * 1024;
const SMALL_FILES: usize = 128;

#[derive(Default)]
pub(super) struct Batch {
    files: usize,
    bytes: u64,
    single_root: bool,
}

impl Batch {
    pub(super) fn candidate(format: &str, opts: &EngineOptions, roots: usize) -> Option<Self> {
        (roots <= SMALL_FILES
            && format == "zip"
            && opts.threads.is_none()
            && opts
                .method
                .as_deref()
                .is_none_or(|m| m.eq_ignore_ascii_case("deflate"))
            && opts.level.unwrap_or(5) == 5
            && opts.password.is_none()
            && opts.encryption.is_none()
            && opts.volume_bytes.is_none()
            && opts.word_size.is_none())
        .then(|| Self {
            single_root: roots == 1,
            ..Self::default()
        })
    }

    #[cfg(windows)]
    pub(super) fn direct(hint: &mut Option<Self>, path: &std::path::Path) {
        // With one naked file the encoder already avoids a parallel buffer pool.
        if hint.as_ref().is_some_and(|batch| batch.single_root) {
            *hint = None;
        } else {
            observe(hint, || std::fs::symlink_metadata(path));
        }
    }

    fn add(&mut self, size: u64) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(size);
    }

    pub(super) fn serial(&self) -> bool {
        // Parallel ZIP compression works across members. A single Deflate
        // member cannot use a second member encoder, even if it is large.
        self.files == 1
            || (self.files > 0 && self.files <= SMALL_FILES && self.bytes <= SMALL_BYTES)
    }
}

#[cfg(windows)]
pub(super) fn observe(
    hint: &mut Option<Batch>,
    metadata: impl FnOnce() -> std::io::Result<std::fs::Metadata>,
) {
    let Some(batch) = hint else { return };
    let Some(file) = metadata().ok().filter(|m| m.is_file()) else {
        *hint = None;
        return;
    };
    batch.add(file.len());
    if !batch.serial() {
        *hint = None;
    }
}

#[test]
fn serial_only_for_automatic_single_or_small_deflate() {
    let mut opts = EngineOptions::default();
    assert!(Batch::candidate("zip", &opts, SMALL_FILES + 1).is_none());
    let mut batch = Batch::candidate("zip", &opts, 1).unwrap();
    assert!(batch.single_root);
    assert!(!batch.serial());
    batch.add(u64::MAX);
    assert!(batch.serial());
    batch.add(1);
    assert!(!batch.serial());
    let mut small = Batch::default();
    small.add(SMALL_BYTES);
    small.add(0);
    assert!(small.serial());
    small.add(1);
    assert!(!small.serial());
    let mut empty = Batch::default();
    for _ in 0..=SMALL_FILES {
        empty.add(0);
    }
    assert!(!empty.serial());
    assert!(Batch::candidate("7z", &opts, 1).is_none());
    opts.threads = Some(4);
    assert!(Batch::candidate("zip", &opts, 1).is_none());
    opts.threads = None;
    opts.method = Some("Deflate64".to_owned());
    assert!(Batch::candidate("zip", &opts, 1).is_none());
}
