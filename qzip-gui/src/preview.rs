//! Bounded archive previews. Text is returned as data, never rendered/executed here.
//! Original images are decoded for validation and exported with their original bytes.
mod thumbnail;
mod reviewed;
mod cache;
pub use reviewed::{ImageBatch, Reviewed, retire};
use qzip_core::{
    engine::EngineOptions,
    operations,
};
use serde::Serialize;
use std::os::windows::{
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::{
    collections::{hash_map::RandomState, VecDeque},
    fs::{self, File, OpenOptions},
    hash::BuildHasher,
    io::{Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

const TEXT_LIMIT: u64 = 2 * 1024 * 1024;
const IMAGE_LIMIT: u64 = 32 * 1024 * 1024;
const PIXEL_MEMORY_LIMIT: u64 = 192 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 40_000;
const CACHE_LIMIT: usize = 64 * 1024 * 1024;
const MINIMIZED_CACHE_LIMIT: usize = 4 * 1024 * 1024;
const THUMBNAIL_SOURCE_CACHE_LIMIT: usize = 1024 * 1024;
const CACHE_ENTRIES: usize = 64;
const EXPORT_LIMIT: u64 = 512 * 1024 * 1024;
const MARKER: &[u8] = b"OpenArchive original image preview v1\n";
static CACHE: Mutex<Option<ArchiveCache>> = Mutex::new(None);
static WINDOW_MINIMIZED: AtomicBool = AtomicBool::new(false);
static PASSWORD_HASH: OnceLock<RandomState> = OnceLock::new();
static VOLATILE: AtomicU64 = AtomicU64::new(1);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static ACTIVE: Mutex<Option<(u64, qzip_core::engine::JobControl)>> = Mutex::new(None);
static EXPORTS: Mutex<ExportState> = Mutex::new(ExportState {
    bytes: 0, last_scan: None, recent: VecDeque::new(),
});

struct ExportState {
    bytes: u64,
    last_scan: Option<Instant>,
    recent: VecDeque<(String, PathBuf)>,
}

#[derive(PartialEq, Eq)]
struct Identity {
    format_policy: String,
    path: PathBuf,
    len: u64,
    modified: u64,
    volume: u32,
    index: u64,
    password: u64,
    codepage: Option<u32>,
    revision: Option<qzip_core::engine::PreviewRevision>,
    volatile: u64,
}
struct ArchiveCache {
    epoch: u64,
    identity: Identity,
    raw: VecDeque<(String, Vec<u8>)>,
    raw_bytes: usize,
}

impl ArchiveCache {
    fn trim(&mut self, bytes: usize, entries: usize) {
        while self.raw_bytes > bytes || self.raw.len() > entries {
            let Some((_, oldest)) = self.raw.pop_front() else { break };
            self.raw_bytes -= oldest.len();
        }
    }
}

pub fn set_window_minimized(minimized: bool) {
    let was_minimized = WINDOW_MINIMIZED.swap(minimized, Ordering::Relaxed);
    if minimized && !was_minimized {
        let _ = std::thread::Builder::new().name("preview-trim".into()).spawn(|| {
            let Ok(mut guard) = CACHE.lock() else { return };
            let Some(cache) = guard.as_mut() else { return };
            if WINDOW_MINIMIZED.load(Ordering::Relaxed) {
                cache.trim(MINIMIZED_CACHE_LIMIT, CACHE_ENTRIES);
            }
        });
    }
}

fn no_links(path: &Path) -> Result<(), String> {
    for parent in path.ancestors() {
        match fs::symlink_metadata(parent) {
            Ok(m) if m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0 => {
                return Err("预览路径不能包含链接或重解析点".into())
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}
fn source(path: &str, options: &EngineOptions) -> Result<(File, Identity), String> {
    if path.is_empty()
        || path.contains('\0')
        || path.starts_with(r"\\.\")
        || path.starts_with(r"\\?\")
    {
        return Err("无效的归档路径".into());
    }
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    no_links(&path)?;
    // Deny concurrent write/delete while listing, decoding and validating this request.
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
        return Err("请选择普通压缩文件".into());
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(|e| e.to_string())?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let reusable = ext == "zip"
        && !path.with_extension("z01").exists()
        && qzip_core::engine::direct_preview_zip(&mut file)?;
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    let revision = if reusable { qzip_core::engine::PreviewRevision::read(&file, index) } else { None };
    let volatile = revision.is_none();
    let identity = Identity {
        format_policy: qzip_core::machine_policy::scope().cache_token().to_owned(),
        path,
        len: meta.len(),
        modified: meta.last_write_time(),
        volume: info.dwVolumeSerialNumber,
        index,
        revision,
        password: PASSWORD_HASH
            .get_or_init(RandomState::new)
            .hash_one(&options.password),
        codepage: options.codepage,
        volatile: if volatile {
            VOLATILE.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        },
    };
    Ok((file, identity))
}
fn safe_name(name: &str) -> Result<PathBuf, String> {
    // Match the core's permitted leading ./ normalization, then use its shared policy.
    let normalized = name
        .replace('\\', "/")
        .split('/')
        .filter(|part| *part != ".")
        .collect::<Vec<_>>()
        .join("/");
    qzip_core::extract::relative_path(&normalized)
}
pub fn text_name(name: &str) -> bool {
    let leaf = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if [
        "readme",
        "license",
        "notice",
        "changelog",
        "authors",
        "makefile",
        "dockerfile",
        ".gitignore",
        ".editorconfig",
        ".env",
    ]
    .contains(&leaf.as_str())
    {
        return true;
    }
    let ext = leaf.rsplit('.').next().unwrap_or("");
    [
        "txt",
        "md",
        "markdown",
        "log",
        "csv",
        "tsv",
        "json",
        "jsonl",
        "xml",
        "yaml",
        "yml",
        "toml",
        "ini",
        "cfg",
        "conf",
        "config",
        "properties",
        "html",
        "htm",
        "css",
        "js",
        "mjs",
        "cjs",
        "ts",
        "tsx",
        "jsx",
        "rs",
        "py",
        "java",
        "c",
        "h",
        "cpp",
        "hpp",
        "cs",
        "sql",
        "sh",
        "bat",
        "ps1",
        "svg",
        "srt",
        "ass",
        "vtt",
        "tex",
        "vue",
        "go",
        "kt",
        "dart",
        "rb",
        "php",
    ]
    .contains(&ext)
}
fn image_kind(name: &str) -> Option<image::ImageFormat> {
    use image::ImageFormat::*;
    let (_, extension) = name.rsplit_once('.')?;
    [
        ("png", Png), ("jpg", Jpeg), ("jpeg", Jpeg), ("gif", Gif),
        ("webp", WebP), ("bmp", Bmp), ("tif", Tiff), ("tiff", Tiff),
        ("ico", Ico), ("avif", Avif),
    ].into_iter().find(|(ext, _)| extension.eq_ignore_ascii_case(ext)).map(|(_, kind)| kind)
}
pub fn image_name(name: &str) -> bool {
    image_kind(name).is_some()
}
fn image_format(name: &str) -> Result<image::ImageFormat, String> {
    image_kind(name).ok_or_else(|| "支持 PNG、JPEG、GIF、WebP、BMP、TIFF、ICO 和 AVIF 图片。".into())
}
type MemberReader<'a> = dyn FnMut(&str, u64, bool) -> Result<(Vec<u8>, bool), String> + 'a;

fn with_member_reader<T>(
    path: &str, options: &EngineOptions, epoch: u64, names: &[&str],
    retained_member_limit: usize,
    read: impl FnOnce(&mut MemberReader<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let policy = qzip_core::machine_policy::scope();
    let control = options.control.clone().unwrap_or_default();
    let check = || cache::current(epoch, &EPOCH, &control.cancelled);
    check()?;
    let (_source, identity) = source(path, options)?;
    let mut guard = CACHE.lock().map_err(|_| "预览缓存不可用")?;
    check()?;
    *ACTIVE.lock().map_err(|_| "预览不可用")? = Some((epoch, control.clone()));
    check()?;
    let options = &EngineOptions { control: Some(control.clone()), ..options.clone() };
    let request = cache::Request::begin(&mut guard, epoch, identity, names);
    let all_cached = request.all_cached();
    let cache = &mut *request.cache;
    // Cache hits still prove the live revision before using plaintext.
    if all_cached {
        let result = read(&mut |name, limit, prefix| {
            check()?;
            cached_bytes(cache, name, limit, prefix).ok_or("此文件超过预览限制，请解压后查看".into())
        })?;
        return request.finish(result, check, || policy.validate_output());
    }
    let mut callback = Some(read);
    let result = match qzip_core::engine::with_preview_batch(path, names, options, |reader| {
        callback.take().unwrap()(&mut |name, limit, prefix| {
            check()?;
            safe_name(name)?;
            if let Some(bytes) = cached_bytes(cache, name, limit, prefix) {
                return Ok(bytes);
            }
            let (bytes, truncated) = reader(name, limit, prefix)?;
            check()?;
            if !truncated { cache_bytes(cache, name, &bytes, retained_member_limit); }
            Ok((bytes, truncated))
        })
    })? {
        Some(result) => result,
        None => {
            let mut entries = None;
            callback.take().unwrap()(&mut |name, limit, prefix| {
                check()?;
                let relative = safe_name(name)?;
                if let Some(bytes) = cached_bytes(cache, name, limit, prefix) {
                    return Ok(bytes);
                }
                if entries.is_none() { entries = Some(operations::list_archive(path, options)?); }
                let entry = entries.as_ref().unwrap().iter()
                    .find(|e| !e.is_dir && safe_name(&e.name).is_ok_and(|candidate| candidate == relative))
                    .ok_or("找不到要预览的文件")?;
                if entry.size_known && entry.size > limit {
                    return Err(format!("preview exceeds {} MiB limit", limit / 1024 / 1024));
                }
                let bytes = if !entry.size_known {
                    qzip_core::engine::preview_raw_stream(path, &entry.name, options, limit)?
                } else {
                    operations::preview_archive_limited(path, &entry.name, options, limit)?
                };
                check()?;
                if bytes.len() as u64 > limit || (entry.size_known && bytes.len() as u64 != entry.size) {
                    return Err("预览大小与清单不一致".into());
                }
                cache_bytes(cache, name, &bytes, retained_member_limit);
                Ok((bytes, false))
            })?
        }
    };
    request.finish(result, check, || policy.validate_output())
}

fn cached_bytes(cache: &mut ArchiveCache, name: &str, limit: u64, prefix: bool) -> Option<(Vec<u8>, bool)> {
    let index = cache.raw.iter().position(|(key, bytes)| key == name && (prefix || bytes.len() as u64 <= limit))?;
    let item = cache.raw.remove(index)?;
    let length = item.1.len().min(limit as usize);
    let result = (item.1[..length].to_vec(), length < item.1.len());
    cache.raw.push_back(item);
    Some(result)
}

fn cache_bytes(cache: &mut ArchiveCache, name: &str, bytes: &[u8], retained_member_limit: usize) {
    cache.store(name, bytes, retained_member_limit, WINDOW_MINIMIZED.load(Ordering::Relaxed));
}

fn bytes_for(
    path: &str, name: &str, options: &EngineOptions, limit: u64, epoch: u64,
) -> Result<Vec<u8>, String> {
    with_member_reader(path, options, epoch, &[name], CACHE_LIMIT, |reader| reader(name, limit, false).map(|(bytes, _)| bytes))
}
#[cfg(test)]
fn decode_text(bytes: &[u8], encoding: Option<&str>) -> Result<(String, String), String> {
    decode_text_prefix(bytes, encoding, false)
}
fn decode_text_prefix(bytes: &[u8], encoding: Option<&str>, truncated: bool) -> Result<(String, String), String> {
    use encoding_rs::{DecoderResult, Encoding};
    let decode = |codec: &'static Encoding, source: &[u8]| {
        let mut decoder = codec.new_decoder_without_bom_handling();
        let size = decoder.max_utf8_buffer_length_without_replacement(source.len()).ok_or("预览文本大小无效")?;
        let mut text = String::with_capacity(size);
        let (result, _) = decoder.decode_to_string_without_replacement(source, &mut text, !truncated);
        if result != DecoderResult::InputEmpty {
            return Err("文本编码无法可靠识别，请选择其他编码");
        }
        Ok(text)
    };
    use encoding_rs::{GBK, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252};
    let choice = encoding.unwrap_or("auto");
    let (text, label) = if choice == "auto" && bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        (
            decode(UTF_8, &bytes[3..])?,
            "UTF-8 BOM".to_string(),
        )
    } else if choice == "auto" && bytes.starts_with(&[0xff, 0xfe]) {
        (decode(UTF_16LE, &bytes[2..])?, "UTF-16LE BOM".into())
    } else if choice == "auto" && bytes.starts_with(&[0xfe, 0xff]) {
        (decode(UTF_16BE, &bytes[2..])?, "UTF-16BE BOM".into())
    } else if choice == "utf-8" || choice == "auto" && std::str::from_utf8(bytes).map_or_else(|err| truncated && err.error_len().is_none(), |_| true) {
        (
            decode(UTF_8, bytes)?,
            "UTF-8".into(),
        )
    } else {
        let (codec, label) = match choice {
            "auto" => (GBK, "GBK（自动推测）"),
            "gbk" => (GBK, "GBK"),
            "utf-16le" => (UTF_16LE, "UTF-16LE"),
            "utf-16be" => (UTF_16BE, "UTF-16BE"),
            "windows-1252" => (WINDOWS_1252, "Windows-1252"),
            _ => return Err("不支持此文本编码".into()),
        };
        (decode(codec, bytes)?.trim_start_matches('\u{feff}').to_string(), label.into())
    };
    if text
        .chars()
        .any(|c| c == '\0' || c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}'))
    {
        return Err("文件包含二进制控制内容，不能作为文本预览".into());
    }
    Ok((text, label))
}
fn decoded_image(name: &str, bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let expected = image_format(name)?;
    let actual = image::guess_format(bytes).map_err(|_| "不是受支持的图像文件")?;
    if actual != expected {
        return Err("图像内容与文件扩展名不一致，已拒绝打开".into());
    }
    if actual == image::ImageFormat::Avif {
        return decoded_wic(bytes, "AVIF");
    }
    decoded_portable_image(bytes, actual)
}
fn check_image_budget(width: u32, height: u32, bytes: u64) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > MAX_IMAGE_SIDE
        || height > MAX_IMAGE_SIDE
        || u64::from(width) * u64::from(height) > 40_000_000
    {
        return Err("图像尺寸超过 4000 万像素预览限制".into());
    }
    if bytes > PIXEL_MEMORY_LIMIT {
        return Err("图像解码像素超过 192 MiB 预览限制".into());
    }
    Ok(())
}

fn decoded_portable_image(
    bytes: &[u8],
    actual: image::ImageFormat,
) -> Result<image::DynamicImage, String> {
    use image::ImageDecoder;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(PIXEL_MEMORY_LIMIT);
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), actual);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| format!("图像无法安全解码：{e}"))?;
    let (width, height) = decoder.dimensions();
    check_image_budget(width, height, decoder.total_bytes())?;
    image::DynamicImage::from_decoder(decoder).map_err(|e| format!("图像无法安全解码：{e}"))

}
fn decoded_wic(bytes: &[u8], label: &str) -> Result<image::DynamicImage, String> {
    use windows::Win32::{Graphics::Imaging::*, System::Com::*, UI::Shell::SHCreateMemStream};
    // Windows codec availability differs between installations. Decode actual pixels,
    // not just the container signature, before handing an image to the default viewer.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let _com = Com;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
        let stream = SHCreateMemStream(Some(bytes)).ok_or("无法创建有界图像流")?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .map_err(|_| {
                format!("系统缺少可用的 {label} 解码器或图像损坏。可解压后在支持这种格式的程序中查看。")
            })?;
        let frame = decoder.GetFrame(0).map_err(|e| e.to_string())?;
        let (mut width, mut height) = (0, 0);
        frame
            .GetSize(&mut width, &mut height)
            .map_err(|e| e.to_string())?;
        let rgba_bytes = (u64::from(width) * u64::from(height)).saturating_mul(4);
        check_image_budget(width, height, rgba_bytes)?;
        let converter = factory.CreateFormatConverter().map_err(|e| e.to_string())?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| e.to_string())?;
        let mut pixels = vec![0u8; rgba_bytes as usize];
        converter
            .CopyPixels(std::ptr::null(), width * 4, &mut pixels)
            .map_err(|e| format!("{label} 图像无法完整解码：{e}"))?;
        Ok(image::DynamicImage::ImageRgba8(
            image::RgbaImage::from_raw(width, height, pixels).ok_or("图像像素长度不一致")?,
        ))
    }
}
#[derive(Serialize)]
pub struct Preview {
    pub format_policy: String,
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png: Option<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}
fn preview_inner(
    path: &str, name: &str, options: &EngineOptions, kind: &str,
    text_encoding: Option<&str>, epoch: u64,
) -> Result<Preview, String> {
    let _policy = qzip_core::machine_policy::scope();
    let limit = match kind {
        "text" if text_name(name) => TEXT_LIMIT,
        "text" => return Err("此文件类型不支持文本预览".into()),
        "thumbnail" => { image_format(name)?; IMAGE_LIMIT },
        _ => return Err("不支持的预览方式".into()),
    };
    let retain = if kind == "thumbnail" { THUMBNAIL_SOURCE_CACHE_LIMIT } else { CACHE_LIMIT };
    with_member_reader(path, options, epoch, &[name], retain, |reader| {
        let (bytes, truncated) = reader(name, limit, kind == "text")?;
        render_preview(name, kind, text_encoding, bytes, truncated)
    })
}
fn render_preview(
    name: &str,
    kind: &str,
    text_encoding: Option<&str>,
    bytes: Vec<u8>,
    truncated: bool,
) -> Result<Preview, String> {
    let policy = qzip_core::machine_policy::scope();
    let mut result = Preview {
        format_policy: policy.cache_token().to_owned(),
        kind: kind.into(),
        name: name.into(),
        text: None,
        encoding: None,
        truncated,
        png: None,
        width: None,
        height: None,
    };
    match kind {
        "text" => {
            let (text, encoding) = decode_text_prefix(&bytes, text_encoding, truncated)?;
            result.text = Some(text);
            result.encoding = Some(encoding);
        }
        "thumbnail" => {
            let image = decoded_image(name, &bytes)?;
            result.width = Some(image.width());
            result.height = Some(image.height());
            let mut png = Cursor::new(Vec::new());
            thumbnail::make(&image)
                .write_to(&mut png, image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            result.png = Some(png.into_inner());
        }
        _ => return Err("不支持的预览方式".into()),
    }
    policy.validate_output()?;
    Ok(result)
}
pub fn preview_policy_token() -> String {
    qzip_core::machine_policy::scope().cache_token().to_owned()
}

pub fn preview_entry(
    path: String,
    name: String,
    password: Option<String>,
    codepage: Option<u32>,
    kind: String,
    text_encoding: Option<String>,
    use_password_book: Option<bool>,
) -> Result<Preview, String> {
    let epoch = EPOCH.load(Ordering::SeqCst);
    let options = EngineOptions { password, codepage, ..Default::default() };
    crate::password_book::require_explicit_selection(use_password_book)?;
    preview_inner(&path, &name, &options, &kind, text_encoding.as_deref(), epoch)
}
#[derive(Serialize)]
#[serde(untagged)]
pub enum ThumbnailResult {
    Ready(Preview),
    Failed { name: String, error: String },
}

pub fn preview_thumbnails(
    path: String, names: Vec<String>, password: Option<String>, codepage: Option<u32>,
) -> Result<Vec<ThumbnailResult>, String> {
    let options = EngineOptions { password, codepage, ..Default::default() };
    let results = read_images(&path, &names, &options, EPOCH.load(Ordering::SeqCst), |name, bytes| {
        render_preview(name, "thumbnail", None, bytes, false)
    })?;
    Ok(names.into_iter().zip(results).map(|(name, result)| match result {
        Ok(preview) => ThumbnailResult::Ready(preview),
        Err(error) => ThumbnailResult::Failed { name, error },
    }).collect())
}

/// Pixel frames shared with native renderers. The decoder still owns the
/// format whitelist, bounded input reader, pixel limits and policy check.
/// No temporary PNG, external viewer or clipboard is involved.
pub struct NativeImage {
    pub original_width: u32,
    pub original_height: u32,
    pub frame: image::Frame,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImageUse { Grid, DenseGrid, Preview }

pub fn native_images(
    path: &str,
    names: &[String],
    password: Option<String>,
    codepage: Option<u32>,
    purpose: ImageUse,
) -> Result<Vec<Result<NativeImage, String>>, String> {
    let options = EngineOptions { password, codepage, ..Default::default() };
    native_images_at(path, names, &options, purpose, EPOCH.load(Ordering::SeqCst))
}

fn native_images_at(
    path: &str,
    names: &[String],
    options: &EngineOptions,
    purpose: ImageUse,
    epoch: u64,
) -> Result<Vec<Result<NativeImage, String>>, String> {
    if purpose == ImageUse::Preview && names.len() != 1 {
        return Err("大图预览一次只能读取一个文件".into());
    }
    read_images(path, names, options, epoch, |name, bytes| {
        let image = decoded_image(name, &bytes)?;
        let (original_width, original_height) = (image.width(), image.height());
        let side = match purpose {
            ImageUse::Grid => 192,
            ImageUse::DenseGrid => 176,
            ImageUse::Preview => 1920,
        };
        let scaled = if original_width.max(original_height) > side {
            image.thumbnail(side, side)
        } else {
            image
        };
        Ok(NativeImage {
            original_width,
            original_height,
            frame: image::Frame::new(scaled.into_rgba8()),
        })
    })
}

fn read_images<T>(
    path: &str,
    names: &[String],
    options: &EngineOptions,
    epoch: u64,
    decode: impl Fn(&str, Vec<u8>) -> Result<T, String>,
) -> Result<Vec<Result<T,String>>,String> {
    if names.is_empty() || names.len() > 8 { return Err("一次最多预览 8 张图片".into()); }
    let policy = qzip_core::machine_policy::scope();
    let cancelled = || EPOCH.load(Ordering::SeqCst) != epoch
        || options.control.as_ref().is_some_and(|job| job.cancelled.load(Ordering::Acquire));
    let render = |read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>| -> Result<_, String> {
        let mut results = Vec::with_capacity(names.len());
        for name in names {
            if cancelled() { return Err("预览已取消".into()); }
            results.push(image_format(name).and_then(|_| read(name))
                .and_then(|bytes| decode(name, bytes)));
        }
        if cancelled() { return Err("预览已取消".into()); }
        policy.validate_output()?;
        Ok(results)
    };
    let requested: Vec<_> = names.iter().map(String::as_str).collect();
    with_member_reader(path, options, epoch, &requested, THUMBNAIL_SOURCE_CACHE_LIMIT, |reader| {
        render(&mut |name| reader(name, IMAGE_LIMIT, false).map(|(bytes, _)| bytes))
    })
}

pub fn clear_preview_cache() -> Result<(), String> {
    EPOCH.fetch_add(1, Ordering::SeqCst);
    if let Some((_, control)) = ACTIVE.lock().map_err(|_| "预览不可用")?.take() {
        control.cancel();
    }
    *CACHE.lock().map_err(|_| "预览缓存不可用")? = None;
    Ok(())
}

/// Only recognizes our flat, marker-bearing image export directories. Never recurses.
fn owned_exports(root: &Path) -> Result<Vec<(PathBuf, Vec<PathBuf>, u64, SystemTime)>, String> {
    no_links(root)?;
    let mut result = Vec::new();
    for item in fs::read_dir(root).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let path = item.path();
        if !item.file_name().to_string_lossy().starts_with("image-")
            || no_links(&path).is_err()
            || !path.is_dir()
        {
            continue;
        }
        let marker = path.join(".open-archive-preview");
        if no_links(&marker).is_err()
            || fs::metadata(&marker).map(|m| m.len()).ok() != Some(MARKER.len() as u64)
            || fs::read(&marker).ok().as_deref() != Some(MARKER)
        {
            continue;
        }
        let mut files = Vec::new();
        let mut bytes = 0u64;
        let mut valid = true;
        for entry in fs::read_dir(&path).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let p = entry.path();
            let m = fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
            if !m.is_file() || m.file_attributes() & 0x400 != 0 || files.len() >= 2 {
                valid = false;
                break;
            }
            if p != marker && image_format(&p.to_string_lossy()).is_err() {
                valid = false;
                break;
            }
            bytes = bytes.saturating_add(m.len());
            files.push(p);
        }
        if valid {
            result.push((
                path,
                files,
                bytes,
                fs::metadata(marker).and_then(|m| m.modified()).unwrap_or(SystemTime::now()),
            ));
        }
    }
    Ok(result)
}
fn refresh_exports(root: &Path, exports: &mut ExportState) -> Result<(), String> {
    let mut used = 0u64;
    for (directory, files, size, modified) in owned_exports(root)? {
        if SystemTime::now().duration_since(modified).unwrap_or_default() > Duration::from_secs(7 * 86400) {
            // A viewer that denies deletion keeps its file and the next sweep
            // retries it. The flat owned marker is required on every pass.
            let marker = directory.join(".open-archive-preview");
            let mut removed = true;
            for file in files.iter().filter(|p| **p != marker) {
                removed &= no_links(file).is_ok() && fs::remove_file(file).is_ok();
            }
            if removed {
                let _ = fs::remove_file(marker);
                let _ = fs::remove_dir(directory);
                continue;
            }
        }
        used = used.saturating_add(size.max(4096));
    }
    exports.bytes = used;
    exports.last_scan = Some(Instant::now());
    Ok(())
}

fn export_original(root: &Path, name: &str, bytes: &[u8], zone: Option<&qzip_core::motw::ZoneIdentifier>) -> Result<PathBuf, String> {
    no_links(root)?;
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    no_links(root)?;
    let directory = tempfile::Builder::new()
        .prefix("image-")
        .tempdir_in(root)
        .map_err(|e| e.to_string())?;
    let leaf = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("图像名称无效")?;
    let path = directory.path().join(leaf);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(1)
        .open(&path)
        .map_err(|e| e.to_string())?;
    output.write_all(bytes).map_err(|e| e.to_string())?;
    qzip_core::motw::apply_to_file(&output, zone)?;
    output.sync_all().map_err(|e| e.to_string())?;
    drop(output);
    fs::write(directory.path().join(".open-archive-preview"), MARKER).map_err(|e| e.to_string())?;
    let _ = directory.keep();
    Ok(path)
}
fn reuse_export(path: &Path, bytes: &[u8], zone: &qzip_core::motw::ZoneIdentifier) -> Option<File> {
    no_links(path).ok()?;
    let mut file = OpenOptions::new().read(true).share_mode(1).custom_flags(0x0020_0000).open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() != bytes.len() as u64 || metadata.file_attributes() & 0x400 != 0 {
        return None;
    }
    if !qzip_core::motw::preview_export_matches(&file, zone).ok()? { return None; }
    file.rewind().ok()?;
    let mut buffer = [0; 65536];
    for chunk in bytes.chunks(buffer.len()) {
        file.read_exact(&mut buffer[..chunk.len()]).ok()?;
        if &buffer[..chunk.len()] != chunk { return None; }
    }
    Some(file)
}

#[derive(Serialize)]
pub struct OpenedImage {
    pub path: String,
    pub opened: bool,
}
pub fn open_archive_image(
    path: String,
    name: String,
    password: Option<String>,
    codepage: Option<u32>,
    use_password_book: Option<bool>,
) -> Result<OpenedImage, String> {
    open_original_at(path, name, password, codepage, use_password_book, EPOCH.load(Ordering::SeqCst))
}

fn open_original_at(
    path: String,
    name: String,
    password: Option<String>,
    codepage: Option<u32>,
    use_password_book: Option<bool>,
    epoch: u64,
) -> Result<OpenedImage, String> {
    image_format(&name)?;
    let zone = qzip_core::motw::archive_context(Path::new(&path))?;
    let options = EngineOptions { password, codepage, ..Default::default() };
    crate::password_book::require_explicit_selection(use_password_book)?;
    let bytes = bytes_for(&path, &name, &options, IMAGE_LIMIT, epoch)?;
    if EPOCH.load(Ordering::SeqCst) != epoch {
        return Err("预览已取消".into());
    }
    let policy = qzip_core::machine_policy::scope();
    let mut exports = EXPORTS.lock().map_err(|_| "原图预览不可用")?;
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA 不可用")?)
        .join("OpenArchive")
        .join("PreviewFiles");
    let candidate = exports.recent.iter().rev().find_map(|(previous, path)| {
        (previous == &name && path.starts_with(&root))
            .then(|| reuse_export(path, &bytes, &zone))
            .flatten().map(|pin| (path.clone(), Some(pin)))
    });
    let (exported, _viewer_pin) = if let Some(candidate) = candidate {
        // Refresh the last handoff time after exact content and MOTW
        // verification, so a just-opened viewer keeps its file.
        if let Some(parent) = candidate.0.parent() {
            let marker = parent.join(".open-archive-preview");
            if no_links(&marker).is_ok() {
                if let Ok(mut marker) = OpenOptions::new().read(true).write(true).share_mode(1)
                    .custom_flags(0x0020_0000).open(marker)
                {
                    let mut contents = [0; MARKER.len()];
                    if marker.metadata().is_ok_and(|m| m.is_file() && m.len() == MARKER.len() as u64
                        && m.file_attributes() & 0x400 == 0)
                        && marker.read_exact(&mut contents).is_ok() && contents == MARKER
                    {
                        let _ = marker.set_modified(SystemTime::now());
                    }
                }
            }
        }
        candidate
    } else {
        decoded_image(&name, &bytes)?;
        if exports.last_scan.is_none_or(|time| time.elapsed() >= Duration::from_secs(15 * 60)) {
            no_links(&root)?;
            fs::create_dir_all(&root).map_err(|e| e.to_string())?;
            refresh_exports(&root, &mut exports)?;
        }
        let cost = (bytes.len() as u64 + MARKER.len() as u64).max(4096);
        if exports.bytes.saturating_add(cost) > EXPORT_LIMIT {
            // A viewer may have released a previously in-use file.
            refresh_exports(&root, &mut exports)?;
            if exports.bytes.saturating_add(cost) > EXPORT_LIMIT {
                return Err("原图预览临时文件已达 512 MiB，请清理本机 OpenArchive/PreviewFiles 后重试".into());
            }
        }
        let exported = export_original(&root, &name, &bytes, Some(&zone))?;
        exports.bytes += cost;
        (exported, None)
    };
    exports.recent.retain(|(_, path)| path != &exported);
    if exports.recent.len() >= 256 { exports.recent.pop_front(); }
    exports.recent.push_back((name, exported.clone()));
    if EPOCH.load(Ordering::SeqCst) != epoch { return Err("预览已取消".into()); }
    policy.validate_output()?;
    let wide: Vec<u16> = exported
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let verb: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
    let status = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if status.0 as isize <= 32 {
        return Err("系统默认看图程序未能启动，请检查图片文件关联".into());
    }
    Ok(OpenedImage {
        path: exported.to_string_lossy().into_owned(),
        opened: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // These two integration tests inspect the process-wide preview cache and
    // epoch across several calls. Keep their scenarios atomic within this test
    // binary while allowing all independent preview tests to run in parallel.
    pub(super) static CACHE_SCENARIO: Mutex<()> = Mutex::new(());
    #[test]
    fn thumbnail_batch_keeps_good_images_when_a_neighbor_is_corrupt() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut image = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 3).write_to(&mut image, image::ImageFormat::Png).unwrap();
        let good = temp.path().join("good.png");
        let bad = temp.path().join("bad.png");
        let large = temp.path().join("large.bmp");
        fs::write(&good, image.into_inner()).unwrap();
        fs::write(&bad, b"corrupt").unwrap();
        let mut bmp = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(900, 600).write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let bmp = bmp.into_inner();
        assert!(bmp.len() > THUMBNAIL_SOURCE_CACHE_LIMIT);
        fs::write(&large, &bmp).unwrap();
        let path = temp.path().join("sample.zip").display().to_string();
        let inputs = [bad, good, large].map(|file| file.display().to_string());
        qzip_core::engine::create(&path, &inputs, "zip", &Default::default()).unwrap();
        {
            let invalid = preview_thumbnails(path.clone(), vec!["good.png".into(); 9], None, None);
            assert!(invalid.is_err());
            let rows = preview_thumbnails(path.clone(), vec!["bad.png".into(), "good.png".into(), "large.bmp".into()], None, None).unwrap();
            assert!(matches!(&rows[0], ThumbnailResult::Failed { name, .. } if name == "bad.png"));
            assert!(matches!(&rows[1], ThumbnailResult::Ready(p) if p.name == "good.png" && p.height == Some(3)));
            assert!(matches!(&rows[2], ThumbnailResult::Ready(p) if p.name == "large.bmp" && p.height == Some(600)));
            let names = ["bad.png".into(), "large.bmp".into()];
            let tiles = native_images(&path, &names, None, None, ImageUse::Grid).unwrap();
            assert!(tiles[0].is_err());
            let tile = tiles[1].as_ref().unwrap();
            assert_eq!((tile.original_width, tile.original_height), (900, 600));
            assert_eq!(tile.frame.buffer().dimensions(), (192, 128));
            assert!(native_images(&path, &names, None, None, ImageUse::Preview).is_err());
            let image = native_images(&path, &names[1..], None, None, ImageUse::Preview).unwrap();
            assert_eq!(image[0].as_ref().unwrap().frame.buffer().dimensions(), (900, 600));
            let single = preview_entry(path.clone(), "large.bmp".into(), None, None, "thumbnail".into(), None, None).unwrap();
            assert!(single.png.as_ref().unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
            assert_eq!(single.png, match &rows[2] { ThumbnailResult::Ready(p) => p.png.clone(), _ => None });
            {
                let guard = CACHE.lock().unwrap();
                let raw = &guard.as_ref().unwrap().raw;
                assert!(raw.iter().any(|(name, _)| name == "good.png"));
                assert!(!raw.iter().any(|(name, _)| name == "large.bmp"));
            }
            assert_eq!(bytes_for(&path, "large.bmp", &Default::default(), IMAGE_LIMIT, EPOCH.load(Ordering::SeqCst)).unwrap(), bmp);
            assert!(CACHE.lock().unwrap().as_ref().unwrap().raw.iter().any(|(name, _)| name == "large.bmp"));
            clear_preview_cache().unwrap();
        };
    }
    #[test]
    fn tar_and_zipx_gallery_batches_preserve_individual_image_results() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut image = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 3).write_to(&mut image, image::ImageFormat::Png).unwrap();
        let names: Vec<_> = (0..8).map(|index| format!("photo{index}.png")).collect();
        let inputs: Vec<_> = names.iter().enumerate().map(|(index, name)| {
            let path = temp.path().join(name);
            let data: &[u8] = if index == 2 { b"corrupt" } else { image.get_ref() };
            fs::write(&path, data).unwrap();
            path.display().to_string()
        }).collect();
        for format in ["zipx", "tar", "tgz", "tzst"] {
            let path = temp.path().join(format!("album.{format}")).display().to_string();
            qzip_core::engine::create(&path, &inputs, format, &Default::default()).unwrap();
            {
                let results = preview_thumbnails(path.clone(), names.clone(), None, None).unwrap();
                assert_eq!(results.len(), names.len());
                for (index, row) in results.iter().enumerate() {
                    if index == 2 {
                        assert!(matches!(row, ThumbnailResult::Failed { name, .. } if name == &names[index]));
                    } else {
                        assert!(matches!(row, ThumbnailResult::Ready(p) if p.name == names[index] && p.width == Some(4) && p.height == Some(3)));
                    }
                }
                clear_preview_cache().unwrap();
            };
        }
    }
    #[test]
    fn text_decoding_preserves_unicode_and_refuses_binary() {
        assert_eq!(
            decode_text("中文 😀".as_bytes(), None).unwrap().0,
            "中文 😀"
        );
        assert_eq!(
            decode_text(&[0xff, 0xfe, 0x2d, 0x4e, 0x87, 0x65], None)
                .unwrap()
                .0,
            "中文"
        );
        assert_eq!(
            decode_text(&[0xd6, 0xd0, 0xce, 0xc4], None).unwrap().0,
            "中文"
        );
        assert!(decode_text(b"a\0b", None).is_err());
        assert!(decode_text(&[0xff], Some("utf-8")).is_err());
        assert_eq!(
            decode_text(b"<script>alert(1)</script>", None).unwrap().0,
            "<script>alert(1)</script>"
        );
    }
    #[test]
    fn image_validation_rejects_active_corrupt_or_mislabeled_data() {
        assert!(decoded_image("fake.png", b"<svg onload='x'>").is_err());
        assert!(decoded_image("fake.jpg", b"\xff\xd8\xff").is_err());
        let image = image::DynamicImage::new_rgb8(2, 3);
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert_eq!(
            decoded_image("real.png", png.get_ref()).unwrap().height(),
            3
        );
        assert!(decoded_image("wrong.jpg", png.get_ref()).is_err());
        assert!(image_format("file.svg").is_err());
    }
    #[test]
    fn ico_rgba_and_corrupt_payload_validation() {
        let icon = |rgba: bool| {
            let image = if rgba {
                image::DynamicImage::new_rgba8(16, 16)
            } else {
                image::DynamicImage::new_rgb8(16, 16)
            };
            let mut png = Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).unwrap();
            assert_eq!(png.get_ref()[25], if rgba { 6 } else { 2 });
            let mut ico = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
            ico.extend_from_slice(&(png.get_ref().len() as u32).to_le_bytes());
            ico.extend_from_slice(&22u32.to_le_bytes());
            ico.extend_from_slice(png.get_ref());
            ico
        };
        let rgba = icon(true);
        let decoded = decoded_image("rgba.ico", &rgba).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (16, 16));
        assert!(decoded_image("truncated.ico", &rgba[..30]).is_err());
        assert!(decoded_image("disguised.png", &rgba).is_err());
        // A classic 32bpp BGRA DIB icon with the separate AND mask remains supported.
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&16i32.to_le_bytes());
        dib.extend_from_slice(&32i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&[0u8; 24]);
        for _ in 0..16 * 16 {
            dib.extend_from_slice(&[30, 20, 10, 255]);
        }
        dib.extend_from_slice(&[0u8; 64]);
        let mut bmp_icon = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
        bmp_icon.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        bmp_icon.extend_from_slice(&22u32.to_le_bytes());
        bmp_icon.extend_from_slice(&dib);
        let bmp = decoded_image("classic.ico", &bmp_icon).unwrap();
        assert_eq!((bmp.width(), bmp.height()), (16, 16));
        assert_eq!(bmp.to_rgba8().get_pixel(0, 0).0, [10, 20, 30, 255]);
        // The pinned portable decoder follows the ICO PNG 32bpp ARGB restriction.
        // A system codec can be more tolerant, but must produce pixels before use.
        assert!(decoded_portable_image(&icon(false), image::ImageFormat::Ico).is_err());
        eprintln!(
            "RGB PNG ICO through WIC: {:?}",
            decoded_wic(&icon(false), "ICO").map(|image| (image.width(), image.height()))
        );
        if let Some(root) = std::env::var_os("OA_PREVIEW_FIXTURE_DIR") {
            for name in ["sample.ico", "sample.avif"] {
                let path = PathBuf::from(&root).join(name);
                if !path.exists() {
                    continue;
                }
                let bytes = fs::read(&path).unwrap();
                eprintln!(
                    "Fixture {name}: {:?}",
                    decoded_image(name, &bytes).map(|image| (image.width(), image.height()))
                );
            }
        }
    }
    #[test]
    fn preview_names_share_core_traversal_policy() {
        for name in [
            "../secret.txt",
            "/root.txt",
            "C:/file.txt",
            "a:b.txt",
            "CON.txt",
            "x/../a.png",
            "file.png ",
        ] {
            assert!(safe_name(name).is_err(), "{name}");
        }
        assert!(safe_name("中文/图像.png").is_ok());
        assert!(text_name("folder/README"));
        assert!(!text_name("file.exe"));
    }
    #[test]
    fn exported_original_bytes_and_unowned_directories_are_preserved() {
        let root = tempfile::tempdir().unwrap();
        let bytes = b"validated original bytes";
        let unowned = root.path().join("image-unowned");
        fs::create_dir(&unowned).unwrap();
        fs::write(unowned.join("keep.txt"), b"keep").unwrap();
        let out = export_original(root.path(), "original.png", bytes, None).unwrap();
        assert_eq!(fs::read(out).unwrap(), bytes);
        assert_eq!(owned_exports(root.path()).unwrap().len(), 1);
        assert_eq!(fs::read(unowned.join("keep.txt")).unwrap(), b"keep");
    }
    #[test]
    fn exported_images_keep_archive_internet_zone() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.zip");
        fs::write(&source, b"source archive").unwrap();
        let zone_bytes = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        fs::write(format!("{}:Zone.Identifier", source.display()), zone_bytes).unwrap();
        let zone = qzip_core::motw::from_archive(&source).unwrap().unwrap();
        let output = export_original(root.path(), "original.png", b"original bytes", Some(&zone)).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"original bytes");
        assert_eq!(fs::read(format!("{}:Zone.Identifier", output.display())).unwrap(), zone_bytes);
    }
    pub(super) fn stored_zip(path: &Path, payload: &[u8]) {
        let member = path.with_file_name("member.txt");
        fs::write(&member, payload).unwrap();
        qzip_core::zipfmt::create_zip(path.to_str().unwrap(), &[member.display().to_string()], true)
            .unwrap();
    }

    #[test]
    fn invalid_zip_suffix_never_grants_cache_reuse() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("invalid.zip");
        fs::write(&path, b"first").unwrap();
        let options = EngineOptions::default();
        let (_, before) = source(path.to_str().unwrap(), &options).unwrap();
        let (_, after) = source(path.to_str().unwrap(), &options).unwrap();
        assert!(before.revision.is_none() && before != after);
    }

    #[test]
    fn source_identity_changes_with_password_and_content() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("file.zip");
        stored_zip(&path, b"one");
        let name = path.to_str().unwrap();
        let (handle, a) = source(name, &EngineOptions::default()).unwrap();
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        drop(handle);
        let (_, b) = source(
            name,
            &EngineOptions {
                password: Some("different".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(a.revision.is_some() && a != b);
        fs::remove_file(&path).unwrap();
        stored_zip(&path, b"longer");
        let (_, c) = source(name, &EngineOptions::default()).unwrap();
        assert!(a != c);
    }
    #[test]
    fn source_revision_detects_same_size_rewrite_with_restored_timestamp() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("rewrite.zip");
        let replacement = temp.path().join("replacement.zip");
        stored_zip(&path, b"first");
        stored_zip(&replacement, b"other");
        let name = path.to_str().unwrap();
        let options = EngineOptions::default();
        let (handle, before) = source(name, &options).unwrap();
        let modified = handle.metadata().unwrap().modified().unwrap();
        drop(handle);
        assert!(before.revision.is_some() && before == source(name, &options).unwrap().1);
        let mut writer = OpenOptions::new().write(true).open(&path).unwrap();
        writer.write_all(&fs::read(&replacement).unwrap()).unwrap();
        writer.set_modified(modified).unwrap();
        drop(writer);
        let (_, after) = source(name, &options).unwrap();
        assert_eq!((before.index, before.modified, before.len), (after.index, after.modified, after.len));
        assert!(after.revision.is_some() && before != after);
    }
    #[test]
    fn archive_cache_only_keeps_requested_members_and_invalidates_after_replacement() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("input");
        fs::create_dir(&input).unwrap();
        fs::write(input.join("one.txt"), b"first").unwrap();
        fs::write(input.join("two.txt"), b"second").unwrap();
        let archive = root.path().join("sample.zip");
        let path = archive.to_str().unwrap();
        qzip_core::engine::create(
            path,
            &[input.to_string_lossy().into_owned()],
            "zip",
            &EngineOptions::default(),
        )
        .unwrap();
        let names = operations::list_archive(path, &EngineOptions::default()).unwrap();
        let one = &names
            .iter()
            .find(|e| e.name.ends_with("one.txt"))
            .unwrap()
            .name;
        let two = &names
            .iter()
            .find(|e| e.name.ends_with("two.txt"))
            .unwrap()
            .name;
        let epoch = EPOCH.load(Ordering::SeqCst);
        let options = EngineOptions::default();
        assert_eq!(
            bytes_for(path, &one.replace('\\', "/"), &options, TEXT_LIMIT, epoch).unwrap(),
            b"first"
        );
        {
            let mut guard = CACHE.lock().unwrap();
            let cache = guard.as_mut().unwrap();
            let name = one.replace('\\', "/");
            assert!(cache.raw.iter().all(|(key, _)| key == &name));
            cache_bytes(cache, "large.bin", &vec![0; MINIMIZED_CACHE_LIMIT + 1], CACHE_LIMIT);
            assert_eq!(cached_bytes(cache, &name, TEXT_LIMIT, false).unwrap().0, b"first");
            cache.trim(MINIMIZED_CACHE_LIMIT, CACHE_ENTRIES);
            assert_eq!(cache.raw_bytes, b"first".len());
            assert_eq!(cache.raw.len(), 1);
        }
        assert_eq!(
            bytes_for(path, &two.replace('\\', "/"), &options, TEXT_LIMIT, epoch).unwrap(),
            b"second"
        );
        fs::remove_file(&archive).unwrap();
        fs::write(input.join("one.txt"), b"changed content").unwrap();
        qzip_core::engine::create(
            path,
            &[input.to_string_lossy().into_owned()],
            "zip",
            &options,
        )
        .unwrap();
        assert_eq!(
            bytes_for(path, one, &options, TEXT_LIMIT, epoch).unwrap(),
            b"changed content"
        );
        EPOCH.fetch_add(1, Ordering::SeqCst);
        assert!(bytes_for(path, one, &options, TEXT_LIMIT, epoch).is_err());
        *CACHE.lock().unwrap() = None;
    }

    #[test]
    fn large_text_preview_reports_a_prefix_without_splitting_utf8() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.zip");
        let input = dir.path().join("note.txt");
        let mut bytes = vec![b'a'; TEXT_LIMIT as usize - 1];
        bytes.extend_from_slice("中文 and remaining text".as_bytes());
        fs::write(&input, bytes).unwrap();
        let path = path.to_str().unwrap();
        let options = EngineOptions::default();
        qzip_core::engine::create(path, &[input.display().to_string()], "zip", &options).unwrap();
        let before = fs::read(path).unwrap();
        let epoch = EPOCH.load(Ordering::SeqCst);
        let result = preview_inner(path, "note.txt", &options, "text", None, epoch).unwrap();
        assert!(result.truncated);
        assert_eq!(result.encoding.as_deref(), Some("UTF-8"));
        assert_eq!(result.text.unwrap(), "a".repeat(TEXT_LIMIT as usize - 1));
        assert_eq!(fs::read(path).unwrap(), before);
    }

    #[test]
    fn original_export_reuse_requires_exact_unchanged_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.zip");
        fs::write(&source, b"source").unwrap();
        let zone = qzip_core::motw::archive_context(&source).unwrap();
        let path = export_original(dir.path(), "picture.png", b"valid bytes", Some(&zone)).unwrap();
        let pin = reuse_export(&path, b"valid bytes", &zone).unwrap();
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        drop(pin);
        fs::write(&path, b"other bytes").unwrap();
        assert!(reuse_export(&path, b"valid bytes", &zone).is_none());
    }

    #[test]
    fn raw_unknown_length_preview_keeps_per_type_limits_without_whole_stage() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("sample.txt");
        let data = vec![b'a'; 3 * 1024 * 1024];
        fs::write(&input, &data).unwrap();
        for (format, extension, level) in [
            ("brotli", "br", 1), ("lz4", "lz4", 1), ("lz5", "lz5", 1),
            ("lizard", "liz", 10), ("zstd", "zst", 3),
        ] {
            let archive = root.path().join(format!("sample.txt.{extension}"));
            let path = archive.to_str().unwrap();
            let options = EngineOptions { level: Some(level), threads: Some(1), ..Default::default() };
            qzip_core::engine::create(path, &[input.to_string_lossy().into_owned()], format, &options).unwrap();
            let epoch = EPOCH.load(Ordering::SeqCst);
            assert!(bytes_for(path, "sample.txt", &options, TEXT_LIMIT, epoch).unwrap_err().contains("limit"));
            assert_eq!(bytes_for(path, "sample.txt", &options, IMAGE_LIMIT, epoch).unwrap(), data);
            // A larger successful image-style preview must not bypass a later text limit.
            assert!(bytes_for(path, "sample.txt", &options, TEXT_LIMIT, epoch).is_err());
        }
        *CACHE.lock().unwrap() = None;
    }
}
