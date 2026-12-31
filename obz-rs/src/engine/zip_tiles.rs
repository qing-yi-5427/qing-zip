//! An optional reader for small, independent thumbnail payloads. The engine
//! directory and full safe-path walk must finish before opening this reader.
//! It borrows the same pinned file for the entire callback, never reopens it.
use super::{
    control, ordinary_zip_file_layout, verified_zip_order, EngineOptions, Entry, JobControl,
};
use crate::machine_policy;
use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive};

const MAX_MEMBERS: usize = 512;
const MAX_BYTES: u64 = 1024 * 1024;
const CHUNK: usize = 64 * 1024;
const INTEGRITY: &str = "ZIP preview size or CRC mismatch";

fn small_image(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        [
            "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "avif",
        ]
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

fn eligible(names: &[&str], options: &EngineOptions) -> bool {
    (2..=8).contains(&names.len())
        && names.iter().all(|name| small_image(name))
        && options
            .reviewed_archive
            .as_ref()
            .is_some_and(|value| !value.is_empty())
        && options.password.is_none()
        && options.codepage.is_none()
        && !options.zip_salvage
        && !machine_policy::scope().restricted()
}

pub(super) struct Batch<'a> {
    archive: ZipArchive<BufReader<&'a mut File>>,
    selected: Vec<(&'a str, usize)>,
    control: JobControl,
}

impl<'a> Batch<'a> {
    pub(super) fn prepare(
        source: &'a mut File,
        path: &Path,
        entries: &'a [Entry],
        names: &[&str],
        options: &EngineOptions,
    ) -> Result<Option<Self>, String> {
        // Avoid random header reads on very large catalogs. Unsupported
        // layouts and credentials always use the original engine.
        if entries.len() > MAX_MEMBERS
            || !eligible(names, options)
            || path.with_extension("z01").try_exists().unwrap_or(true)
            || entries.iter().any(|e| {
                e.encrypted
                    || !e.size_known
                    || (e.is_dir && e.size != 0)
                    || (!e.is_dir && e.crc.len() != 8)
            })
        {
            return Ok(None);
        }
        let control = control(options);
        control.check()?;
        let Ok(true) = ordinary_zip_file_layout(source, entries, &control) else {
            control.check()?;
            return Ok(None);
        };
        let Ok(mut archive) = ZipArchive::new(BufReader::new(source)) else {
            control.check()?;
            return Ok(None);
        };
        // A coding/metadata discrepancy disqualifies this reader. Only a
        // cancellation is terminal before any member read has started.
        let Ok(Some(order)) = verified_zip_order(&mut archive, entries, &control) else {
            control.check()?;
            return Ok(None);
        };
        let mut selected = Vec::with_capacity(names.len());
        for (ordinal, index) in order.into_iter().enumerate() {
            control.check()?;
            let item = &entries[index];
            let Ok(member) = archive.by_index_data(ordinal) else {
                return Ok(None);
            };
            let Ok(raw) = std::str::from_utf8(member.name_raw()) else {
                return Ok(None);
            };
            // verified_zip_order checks the normalized path. Require an
            // exact spelling too, except for the OS path separator.
            let name = raw.strip_suffix('/').unwrap_or(raw);
            if name.contains('\\')
                || name
                    .split('/')
                    .any(|s| s.is_empty() || s == "." || s == "..")
                || item.name.trim_end_matches(['/', '\\']).replace('\\', "/") != name
                || member.compressed_size() != item.packed_size
                || !item.is_dir
                    && !matches!(
                        (member.compression(), item.method.as_str()),
                        (CompressionMethod::Stored, "Store")
                            | (CompressionMethod::Deflated, "Deflate")
                    )
            {
                return Ok(None);
            }
            if !item.is_dir && names.iter().any(|&v| v == name || v == item.name) {
                if item.size > MAX_BYTES || item.packed_size > MAX_BYTES {
                    return Ok(None);
                }
                selected.push((item.name.as_str(), ordinal));
            }
        }
        if selected.len() != names.len() {
            return Ok(None);
        }
        Ok(Some(Self {
            archive,
            selected,
            control,
        }))
    }

    pub(super) fn read(&mut self, item: &Entry, limit: u64) -> Result<Vec<u8>, String> {
        self.control.check()?;
        let policy = machine_policy::scope();
        let (_, ordinal) = self
            .selected
            .iter()
            .find(|(name, _)| *name == item.name)
            .ok_or("preview entry not found")?;
        if item.size > limit || item.size > MAX_BYTES || item.packed_size > MAX_BYTES {
            return Err("preview exceeds size limit".into());
        }
        let mut member = self
            .archive
            .by_index_raw(*ordinal)
            .map_err(|e| e.to_string())?;
        let mut bytes = vec![0u8; item.packed_size as usize];
        for chunk in bytes.chunks_mut(CHUNK) {
            self.control.check()?;
            member.read_exact(chunk).map_err(|e| e.to_string())?;
        }
        if member.read(&mut [0]).map_err(|e| e.to_string())? != 0 {
            return Err(INTEGRITY.into());
        }
        let decoded = match member.compression() {
            CompressionMethod::Stored => bytes,
            CompressionMethod::Deflated => inflate(&bytes, item.size as usize, &self.control)?,
            _ => return Err(INTEGRITY.into()),
        };
        if decoded.len() as u64 != item.size || crc32fast::hash(&decoded) != member.crc32() {
            return Err(INTEGRITY.into());
        }
        self.control.check()?;
        policy.validate_output()?;
        Ok(decoded)
    }
}

/// Bound both sides of the stream. Size and CRC alone would not detect
/// a truncated final marker or unconsumed bytes inside a Deflate range.
fn inflate(data: &[u8], size: usize, control: &JobControl) -> Result<Vec<u8>, String> {
    use miniz_oxide::{
        inflate::stream::{inflate, InflateState},
        DataFormat, MZFlush, MZStatus,
    };
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut bytes = vec![0; size + 1];
    let (mut input, mut output) = (0usize, 0usize);
    loop {
        control.check()?;
        let result = inflate(
            &mut state,
            &data[input..(input + CHUNK).min(data.len())],
            &mut bytes[output..(output + CHUNK).min(size + 1)],
            MZFlush::None,
        );
        input += result.bytes_consumed;
        output += result.bytes_written;
        if output > size {
            return Err(INTEGRITY.into());
        }
        match result.status {
            Ok(MZStatus::StreamEnd) if input == data.len() && output == size => {
                bytes.truncate(size);
                return Ok(bytes);
            }
            Ok(MZStatus::Ok) if result.bytes_consumed + result.bytes_written > 0 => {}
            _ => return Err(INTEGRITY.into()),
        }
    }
}

#[cfg(all(test, windows))]
mod tests;

#[cfg(all(test, windows))]
mod parity;
