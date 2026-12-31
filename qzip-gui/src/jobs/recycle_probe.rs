//! A handler can list data embedded in a larger file. It is safe to browse
//! that data, but not to recycle its host. Match the actual, pinned beginning
//! of the source with the engine's report, in addition to a complete decode.
use super::{check_cancel, JobControl};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const UNKNOWN: &str = "无法确认原文件是受支持的独立单卷压缩包，已保留原文件。";
const EXTRA: &str = "压缩包含有前缀、尾部数据或长度不符，已保留原文件。";
const SPLIT: &str = "检测到分卷或无法确认单卷，已保留原包。";

pub(super) fn identify(
    mut source: &File,
    path: &Path,
    control: &JobControl,
) -> Result<&'static str, String> {
    let len = source.metadata().map_err(|e| e.to_string())?.len();
    let mut head = [0u8; 36];
    let head = &mut head[..len.min(36) as usize];
    source
        .rewind()
        .and_then(|_| source.read_exact(head))
        .map_err(|e| e.to_string())?;
    if head.starts_with(b"MZ") {
        return Err("程序、安装包和自解压文件不自动回收。".into());
    }
    if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
        // The normal route proves this earlier. A failed start record must
        // never be accepted on the strength of an engine type string.
        return qzip_core::engine::standalone_7z_source(source)?
            .then_some("7z")
            .ok_or_else(|| EXTRA.into());
    }
    if head.starts_with(b"Rar!\x1a\x07\x01\x00") && len >= 16 {
        return Ok("rar5");
    }
    if head.starts_with(b"Rar!\x1a\x07\x00") && len >= 20 {
        return Ok("rar");
    }
    if head.starts_with(b"MSCF") && len >= 36 {
        let bytes = u32::from_le_bytes(head[8..12].try_into().unwrap());
        if u64::from(bytes) != len {
            return Err(EXTRA.into());
        }
        // Previous/next cabinet bits and non-first cabinet index.
        if head[30] & 3 != 0 || head[34..36] != [0, 0] {
            return Err(SPLIT.into());
        }
        return Ok("cab");
    }
    if head.get(2..5) == Some(b"-lh") {
        check_lzh(source, len, control)?;
        return Ok("lzh");
    }
    if head.starts_with(&[0x1f, 0x8b, 8]) && len >= 18 && head[3] & 0xe0 == 0 {
        return Ok("gzip");
    }
    if head.starts_with(b"BZh") && len >= 14 && matches!(head[3], b'1'..=b'9') {
        return Ok("bzip2");
    }
    if head.starts_with(b"\xfd7zXZ\0") && len >= 32 {
        return Ok("xz");
    }
    if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) && len >= 9 && head[4] & 0x18 == 0 {
        return Ok("zstd");
    }
    if head.starts_with(&[0x04, 0x22, 0x4d, 0x18]) && len >= 11 && head[4] >> 6 == 1 {
        return Ok("lz4");
    }
    // NanaZip's LZ5/Lizard output starts with a skippable size record.
    // Require the actual subsequent frame signature and its complete span.
    if len >= 23 && head.starts_with(b"\x50\x2a\x4d\x18\x04\0\0\0") {
        let bytes = u32::from_le_bytes(head[8..12].try_into().unwrap());
        if u64::from(bytes) + 12 != len || head[16] >> 6 != 1 {
            return Err(EXTRA.into());
        }
        return match &head[12..16] {
            b"\x05\x22\x4d\x18" => Ok("lz5"),
            b"\x06\x22\x4d\x18" => Ok("lizard"),
            _ => Err(UNKNOWN.into()),
        };
    }
    // LZMA-alone has no magic. Only an explicitly declared compressed TAR
    // with a plausible properties/dictionary header can take this route.
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if len >= 18
        && (name.ends_with(".tlz") || name.ends_with(".tar.lzma"))
        && head[0] < 225
        && head[13] == 0
    {
        let dict = u32::from_le_bytes(head[1..5].try_into().unwrap());
        if dict >= 4096
            && (dict.is_power_of_two() || (dict % 3 == 0 && (dict / 3).is_power_of_two()))
        {
            return Ok("lzma");
        }
    }
    if qzip_core::engine::ustar_source(source)? {
        if len < 1536 || len % 512 != 0 {
            return Err(EXTRA.into());
        }
        let mut end = [0; 1024];
        source
            .seek(SeekFrom::End(-1024))
            .and_then(|_| source.read_exact(&mut end))
            .map_err(|e| e.to_string())?;
        if end != [0; 1024] {
            return Err(EXTRA.into());
        }
        return Ok("tar");
    }
    Err(UNKNOWN.into())
}

// Some LHA handlers count arbitrary bytes after the terminator as part of
// Physical Size. Walk the explicit spans of classic headers, never payloads.
fn check_lzh(mut file: &File, length: u64, control: &JobControl) -> Result<(), String> {
    let mut offset = 0;
    let mut bytes = [0u8; 257];
    while offset < length {
        check_cancel(control)?;
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read_exact(&mut bytes[..1]))
            .map_err(|e| e.to_string())?;
        if bytes[0] == 0 {
            return if offset != 0 && offset + 1 == length {
                Ok(())
            } else {
                Err(EXTRA.into())
            };
        }
        let size = usize::from(bytes[0]) + 2;
        if size < 24 || size as u64 > length - offset {
            return Err(UNKNOWN.into());
        }
        file.read_exact(&mut bytes[1..size])
            .map_err(|e| e.to_string())?;
        if &bytes[2..5] != b"-lh"
            || bytes[6] != b'-'
            || bytes[20] > 1
            || bytes[2..size].iter().copied().fold(0u8, u8::wrapping_add) != bytes[1]
        {
            return Err(UNKNOWN.into());
        }
        let packed = u32::from_le_bytes(bytes[7..11].try_into().unwrap());
        offset = offset
            .checked_add(size as u64 + u64::from(packed))
            .ok_or(EXTRA)?;
    }
    Err(EXTRA.into())
}

pub(super) fn validate_archive_header(header: &str, source_size: u64) -> Result<String, String> {
    let mut types = Vec::new();
    let (mut single, mut count, mut exact) = (false, false, false);
    for line in header.lines() {
        let Some((key, value)) = line.split_once(" = ") else {
            continue;
        };
        let value = value.trim().to_ascii_lowercase();
        match key.trim().to_ascii_lowercase().as_str() {
            "multivolume" if value == "-" => single = true,
            "volumes" if value == "1" => count = true,
            "multivolume" | "volumes" => return Err(SPLIT.into()),
            "volume index" | "volumeindex" if value != "0" => return Err(SPLIT.into()),
            "offset" | "tail size" if value != "0" => return Err(EXTRA.into()),
            "physical size" => {
                if value.parse::<u64>().ok() != Some(source_size) || source_size == 0 {
                    return Err(EXTRA.into());
                }
                exact = true;
            }
            "type" if value == "split" => return Err(SPLIT.into()),
            "type" => types.push(value),
            _ => {}
        }
    }
    let Some(first) = types.first() else {
        return Err(UNKNOWN.into());
    };
    let stream = matches!(
        first.as_str(),
        "gzip" | "bzip2" | "xz" | "zstd" | "lzma" | "lz4" | "lz5" | "lizard"
    );
    if types.len() != 1 && !(stream && types.len() == 2 && types[1] == "tar") {
        return Err(UNKNOWN.into());
    }
    match first.as_str() {
        "rar" | "rar5" if !(single && count && exact) => return Err(SPLIT.into()),
        "cab" if !count => return Err(SPLIT.into()),
        "tar" | "cab" | "lzh" if !exact => return Err(EXTRA.into()),
        "rar" | "rar5" | "zip" | "7z" | "tar" | "cab" | "lzh" => {}
        _ if stream => {}
        _ => return Err(UNKNOWN.into()),
    }
    Ok(types.remove(0))
}
