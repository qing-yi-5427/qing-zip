//! ZIP file names stored without the UTF-8 flag.
//!
//! macOS Archive Utility, Java and many Linux tools write UTF-8 names without
//! setting general-purpose bit 11. Use UTF-8 when the central directory has
//! unflagged non-ASCII names that need a code page and all of them decode as
//! UTF-8. Members with a valid Info-ZIP Unicode Path already have a name.
//! Some legacy byte sequences are valid UTF-8 too, so an explicit choice wins.

mod guess;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Central directories larger than this are left to the normal code page.
const MAX_DIRECTORY: u64 = 64 * 1024 * 1024;

#[cfg(test)]
pub fn implicit_utf8_names(path: &str) -> bool {
    detect(path) == Encoding::Utf8
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Candidate {
    pub codepage: u32,
    pub preview: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum Encoding {
    #[default]
    Unspecified,
    Utf8,
    Gbk,
    Legacy,
    Detected { page: u32, alternatives: Vec<Candidate> },
}
impl Encoding {
    pub(crate) fn codepage(self, opts: &crate::engine::EngineOptions) -> Option<u32> {
        if matches!(self, Self::Gbk | Self::Legacy | Self::Detected { .. }) {
            if let Some(hint) = &opts.legacy_names {
                hint.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        match self {
            Self::Utf8 => Some(65001),
            Self::Gbk => Some(936),
            Self::Detected { page, alternatives } => {
                if let Some(choices) = &opts.name_choices { let _ = choices.set(alternatives); }
                Some(page)
            }
            _ => None,
        }
    }
}

pub(crate) fn detect(path: &str) -> Encoding {
    detect_controlled(Path::new(path), None)
}

pub(crate) fn detect_controlled(
    path: &Path,
    ctl: Option<&crate::engine::JobControl>,
) -> Encoding {
    // The first volume alone cannot describe a split central directory.
    // zip_volume_view probes the exact captured parts once they are pinned.
    if path.extension().is_some_and(|ext| ext == "001")
        && path.file_stem().and_then(|s| Path::new(s).extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Encoding::Unspecified;
    }
    let Ok(mut file) = crate::engine_stream::open_source_leaf(path) else {
        return Encoding::Unspecified;
    };
    if let Some(ctl) = ctl {
        // Reuse the cancellable reader for both passes over a large directory.
        return detect_parts(&mut [(path.to_owned(), file)], ctl);
    }
    let Ok(meta) = file.metadata() else { return Encoding::Unspecified };
    scan_directory(&mut file, meta.len()).unwrap_or_default()
}

// Seek across the original handles without rebuilding or buffering a ZIP.
// Only the tail, ZIP64 locator and bounded central directory are inspected.
struct Parts<'a> {
    files: &'a mut [(std::path::PathBuf, File)],
    ends: Vec<u64>,
    offset: u64,
    ctl: &'a crate::engine::JobControl,
}

impl Read for Parts<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.ctl.check().map_err(std::io::Error::other)?;
        let index = self.ends.partition_point(|end| *end <= self.offset);
        let Some((_, file)) = self.files.get_mut(index) else { return Ok(0) };
        let start = if index == 0 { 0 } else { self.ends[index - 1] };
        file.seek(SeekFrom::Start(self.offset - start))?;
        let size = (self.ends[index] - self.offset).min(buffer.len() as u64) as usize;
        let n = file.read(&mut buffer[..size])?;
        self.offset += n as u64;
        Ok(n)
    }
}

impl Seek for Parts<'_> {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        self.offset = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.ends.last().and_then(|end| end.checked_add_signed(n)),
            SeekFrom::Current(n) => self.offset.checked_add_signed(n),
        }.ok_or_else(|| std::io::Error::other("invalid ZIP part offset"))?;
        Ok(self.offset)
    }
}

pub(crate) fn detect_parts(
    files: &mut [(std::path::PathBuf, File)],
    ctl: &crate::engine::JobControl,
) -> Encoding {
    let mut ends = Vec::with_capacity(files.len());
    let mut length = 0u64;
    for (_, file) in files.iter() {
        if ctl.check().is_err() { return Encoding::Unspecified; }
        let Some(end) = file.metadata().ok().and_then(|m| length.checked_add(m.len())) else {
            return Encoding::Unspecified;
        };
        length = end;
        ends.push(end);
    }
    scan_directory(&mut Parts { files, ends, offset: 0, ctl }, length).unwrap_or_default()
}

fn scan_directory(file: &mut (impl Read + Seek), length: u64) -> std::io::Result<Encoding> {
    let mut signature = [0u8; 4];
    file.read_exact(&mut signature)?;
    if &signature != b"PK\x03\x04" && &signature != b"PK\x05\x06" {
        return Ok(Encoding::Unspecified);
    }
    let Ok(Some(end)) = crate::engine::zip_volume_view::single_disk_record_from(file, length) else {
        return Ok(Encoding::Unspecified);
    };
    let (offset, size, entries, boundary) = if end.zip64 {
        let Some(locator) = end.end_record.checked_sub(20) else {
            return Ok(Encoding::Unspecified);
        };
        let mut record = [0u8; 20];
        file.seek(SeekFrom::Start(locator))?;
        file.read_exact(&mut record)?;
        let offset64 = le64(&record, 8);
        if offset64
            .checked_add(56)
            .is_none_or(|minimum_end| minimum_end > locator)
        {
            return Ok(Encoding::Unspecified);
        }
        let mut end64 = [0u8; 56];
        file.seek(SeekFrom::Start(offset64))?;
        file.read_exact(&mut end64)?;
        if end64[..4] != *b"PK\x06\x06"
            || offset64
                .checked_add(12)
                .and_then(|header| header.checked_add(le64(&end64, 4)))
                != Some(locator)
            || end64[16..24] != [0; 8]
            || end64[24..32] != end64[32..40]
        {
            return Ok(Encoding::Unspecified);
        }
        (
            le64(&end64, 48),
            le64(&end64, 40),
            le64(&end64, 32),
            offset64,
        )
    } else {
        (
            u64::from(end.directory),
            u64::from(end.directory_size),
            u64::from(end.entries),
            end.end_record,
        )
    };
    if size > MAX_DIRECTORY || offset.checked_add(size) != Some(boundary) {
        return Ok(Encoding::Unspecified);
    }
    file.seek(SeekFrom::Start(offset))?;
    decide(BufReader::new(file), size, entries)
}

fn le64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

/// APPNOTE 4.6.9. Only disregard the raw name if the decoder can use the
/// Unicode Path field instead. A stale CRC, for instance, needs a code page.
fn has_unicode_path(mut extra: &[u8], name: &[u8]) -> bool {
    while extra.len() >= 4 {
        let tag = u16::from_le_bytes([extra[0], extra[1]]);
        let len = usize::from(u16::from_le_bytes([extra[2], extra[3]]));
        let Some((value, rest)) = extra[4..].split_at_checked(len) else {
            return false;
        };
        if tag == 0x7075 {
            return value.len() > 5
                && value[0] == 1
                && value[1..5] == crc32fast::hash(name).to_le_bytes()
                && std::str::from_utf8(&value[5..]).is_ok();
        }
        extra = rest;
    }
    false
}

// Some very short CP936 labels happen to be legal UTF-8. Only prefer
// GBK for a run of Han characters when the *same* bytes decode as an
// implausible mix of scripts or modifier/fraction characters. One accented
// letter, normal Latin words, CJK, emoji, or another convincing UTF-8 name
// in the archive must not trigger this fallback.
fn ambiguous_gbk(bytes: &[u8], text: &str) -> bool {
    let mut extended = false;
    let mut other = false;
    let mut count = 0;
    for c in text.chars().filter(|c| !c.is_ascii()) {
        count += 1;
        match c as u32 {
            0x100..=0x24f => extended = true,
            0xa0..=0xbf | 0x250..=0x3ff => other = true,
            _ => return false,
        }
    }
    if count < 2 || !extended || !other { return false; }
    let Ok(candidate) = crate::util::decode_codepage(bytes, 936) else { return false };
    candidate.chars().filter(|c| !c.is_ascii()).all(|c| matches!(c as u32, 0x4e00..=0x9fff))
        && crate::util::encode_codepage(&candidate, 936).as_deref() == Some(bytes)
}

fn decide(
    mut central: BufReader<impl Read + Seek>,
    size: u64,
    entries: u64,
) -> std::io::Result<Encoding> {
    let mut evidence = guess::Evidence::default();
    let complete = visit_names(&mut central, size, entries, |name| { evidence.add(name); true })?;
    if !complete { return Ok(Encoding::Unspecified); }
    let sampled = evidence.sampled();
    let mut choice = evidence.decide();
    if let Encoding::Detected { page, alternatives } = &mut choice {
        // Sampling ranks languages. The final choice must round-trip every
        // unmarked member, including names outside that bounded sample.
        if sampled {
            central.seek_relative(-(size as i64))?;
            let reversible = visit_names(&mut central, size, entries, |name| {
                let Some(_) = guess::reversible(name, *page) else { return false; };
                alternatives.retain(|c| c.codepage == *page || guess::reversible(name, c.codepage).is_some());
                true
            })?;
            if !reversible { return Ok(Encoding::Legacy); }
        }
    }
    Ok(choice)
}

/// Read at most one member's name and extra fields at a time.
fn visit_names(
    central: &mut BufReader<impl Read + Seek>,
    mut remaining: u64,
    entries: u64,
    mut visit: impl FnMut(&[u8]) -> bool,
) -> std::io::Result<bool> {
    let mut header = [0u8; 46];
    let mut name = Vec::new();
    let mut extra = Vec::new();
    for _ in 0..entries {
        if remaining < header.len() as u64 {
            return Ok(false);
        }
        central.read_exact(&mut header)?;
        if header[..4] != *b"PK\x01\x02" {
            return Ok(false);
        }
        let u16_at = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]);
        let name_len = u16_at(28) as usize;
        let extra_len = usize::from(u16_at(30));
        let comment_len = usize::from(u16_at(32));
        let record_size = (header.len() + name_len + extra_len + comment_len) as u64;
        if record_size > remaining {
            return Ok(false);
        }
        let mut skip = name_len + extra_len + comment_len;
        if u16_at(8) & 0x800 == 0 {
            name.resize(name_len, 0);
            central.read_exact(&mut name)?;
            skip -= name_len;
            if !name.is_ascii() {
                extra.resize(extra_len, 0);
                central.read_exact(&mut extra)?;
                skip -= extra_len;
                if !has_unicode_path(&extra, &name) && !visit(&name) {
                    return Ok(false);
                }
            }
        }
        central.seek_relative(skip as i64)?;
        remaining -= record_size;
    }
    Ok(remaining == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(names: &[(&[u8], u16)]) -> Encoding {
        let mut out = Vec::new();
        for (name, flags) in names {
            let mut record = vec![0u8; 46];
            record[..4].copy_from_slice(b"PK\x01\x02");
            record[8..10].copy_from_slice(&flags.to_le_bytes());
            record[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend(record);
            out.extend_from_slice(name);
        }
        let size = out.len() as u64;
        decide(
            BufReader::new(std::io::Cursor::new(out)),
            size,
            names.len() as u64,
        )
        .unwrap()
    }

    fn detected(names: &[(&[u8], u16)]) -> bool { decision(names) == Encoding::Utf8 }

    #[test]
    fn one_unsampled_name_can_veto_a_lossy_code_page() {
        let good = b"\xb1\xa8\xb1\xed.txt".as_slice();
        let mut files = vec![(good, 0); 180];
        assert!(matches!(decision(&files), Encoding::Detected { page: 936, .. }));
        let mut bad = vec![b'x'; 2050];
        bad.push(0x81);
        files.push((&bad, 0));
        assert_eq!(decision(&files), Encoding::Legacy);
    }

    #[test]
    fn unflagged_utf8_names_are_detected_and_legacy_names_are_not() {
        let utf8 = "报表/数据.txt".as_bytes();
        let gbk = b"\xb1\xa8\xb1\xed.txt"; // 报表.txt in GBK
        assert!(detected(&[(utf8, 0), (b"a.txt", 0)]));
        assert!(!detected(&[(gbk, 0)]));
        assert!(!detected(&[(utf8, 0), (gbk, 0)]));
        assert!(!detected(&[(b"plain.txt", 0)]));
        // Flagged names are already UTF-8; a legacy neighbour still decides.
        assert!(!detected(&[(utf8, 0x800)]));
        assert!(detected(&[(utf8, 0x800), ("日本.txt".as_bytes(), 0)]));
        assert!(!detected(&[(utf8, 0x800), (gbk, 0)]));
    }

    #[test]
    fn unicode_path_requires_version_one_and_original_name_crc() {
        let name = b"caf\x82.txt";
        let unicode = "café.txt".as_bytes();
        let mut field = vec![0x75, 0x70];
        field.extend((5 + unicode.len() as u16).to_le_bytes());
        field.push(1);
        field.extend(crc32fast::hash(name).to_le_bytes());
        field.extend(unicode);
        assert!(has_unicode_path(&field, name));
        assert!(!has_unicode_path(&field, b"renamed.txt"));
        field[4] = 2;
        assert!(!has_unicode_path(&field, name));
    }

    #[test]
    fn reads_real_archives_including_zip64() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        for zip64 in [false, true] {
            let path = dir.path().join(format!("names-{zip64}.zip"));
            let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
            if zip64 {
                writer.set_raw_zip64_extensible_data_sector(Box::new([]));
            }
            let options = zip::write::SimpleFileOptions::default().large_file(zip64);
            writer.start_file("a.txt", options).unwrap();
            writer.write_all(b"a").unwrap();
            writer.finish().unwrap();
            // The zip crate sets the UTF-8 flag only for non-ASCII names; patch one in raw.
            let mut bytes = std::fs::read(&path).unwrap();
            assert_eq!(
                bytes.windows(4).any(|signature| signature == b"PK\x06\x07"),
                zip64
            );
            assert!(!implicit_utf8_names(path.to_str().unwrap()));
            let name = "a.txt".as_bytes();
            let at = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
            let start = at + 46;
            assert_eq!(&bytes[start..start + name.len()], name);
            bytes[start..start + 3].copy_from_slice("éx".as_bytes());
            let comment = b"contains PK\x05\x06 within the archive comment";
            let comment_size = bytes.len() - 2;
            bytes[comment_size..].copy_from_slice(&(comment.len() as u16).to_le_bytes());
            bytes.extend(comment);
            std::fs::write(&path, &bytes).unwrap();
            assert!(implicit_utf8_names(path.to_str().unwrap()), "zip64={zip64}");
            let scan = crate::engine::JobControl::new();
            assert_eq!(detect_controlled(&path, Some(&scan)), Encoding::Utf8);
            scan.cancel();
            assert_eq!(detect_controlled(&path, Some(&scan)), Encoding::Unspecified);
            // Force the directory and ZIP64 records to cross several chunks.
            let mut parts = bytes.chunks(13).enumerate().map(|(index, chunk)| {
                let part = dir.path().join(format!("test-{zip64}.zip.{:03}", index + 1));
                std::fs::write(&part, chunk).unwrap();
                (part.clone(), File::open(part).unwrap())
            }).collect::<Vec<_>>();
            let ctl = crate::engine::JobControl::new();
            assert!((detect_parts(&mut parts, &ctl) == Encoding::Utf8), "split zip64={zip64}");
            parts.pop();
            assert!(!(detect_parts(&mut parts, &ctl) == Encoding::Utf8));
        }
        let other = dir.path().join("not.zip");
        std::fs::write(&other, b"7z\xbc\xaf\x27\x1c").unwrap();
        assert!(!implicit_utf8_names(other.to_str().unwrap()));
    }
}
