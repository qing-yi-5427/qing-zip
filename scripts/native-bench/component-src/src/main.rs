//! Console entry point for one matched, independently verified CLI component.
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs::File,
    io::{self, Read},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, Prefix},
    process::ExitCode,
};

const DLL: &str = "qing_zip_cli.dll";
const ENTRY: &str = concat!("qing_zip_cli_v1_", env!("CARGO_PKG_VERSION"), "\0");
const EXPECTED: [u8; 32] = decode(env!("QING_ZIP_CLI_SHA256"));

const fn decode(hex: &str) -> [u8; 32] {
    const fn digit(value: u8) -> u8 {
        match value {
            b'0'..=b'9' => value - b'0',
            b'a'..=b'f' => value - b'a' + 10,
            b'A'..=b'F' => value - b'A' + 10,
            _ => panic!("QING_ZIP_CLI_SHA256 must contain only hexadecimal digits"),
        }
    }
    let bytes = hex.as_bytes();
    assert!(bytes.len() == 64, "Expected exactly 64 SHA-256 digits");
    let mut result = [0; 32];
    let mut i = 0;
    while i < result.len() {
        result[i] = digit(bytes[i * 2]) << 4 | digit(bytes[i * 2 + 1]);
        i += 1;
    }
    result
}

const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;

fn pin(path: &Path, directory: bool) -> io::Result<File> {
    let mut options = File::options();
    if directory {
        options
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
    } else {
        options
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (directory && !meta.is_dir())
        || (!directory && !meta.is_file())
    {
        return Err(io::Error::other("unexpected component path"));
    }
    Ok(file)
}

fn verify(file: &mut File) -> io::Result<()> {
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    let actual: [u8; 32] = hash.finalize().into();
    if actual != EXPECTED {
        return Err(io::Error::other("SHA-256 mismatch"));
    }
    Ok(())
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetModuleFileNameW(module: *mut c_void, path: *mut u16, size: u32) -> u32;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

fn dispatch() -> io::Result<u8> {
    let path = std::env::current_exe()?.with_file_name(DLL);
    let drive = matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
    if !drive || !path.is_absolute() {
        return Err(io::Error::other("expected an absolute drive path"));
    }
    // Hold each directory against renaming and the file against writes or
    // replacement, from verification through the end of the CLI invocation.
    let mut parents = Vec::new();
    let ancestors: Vec<_> = path.ancestors().skip(1).collect();
    for parent in ancestors.into_iter().rev() {
        parents.push(pin(parent, true)?);
    }
    let mut file = pin(&path, false)?;
    verify(&mut file)?;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the exact path is NUL terminated. Only system dependencies are
    // searched. Keep the module loaded for the remainder of process teardown.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut loaded = vec![0; wide.len()];
    // SAFETY: the output buffer length is in UTF-16 code units.
    let size = unsafe { GetModuleFileNameW(module, loaded.as_mut_ptr(), loaded.len() as u32) };
    if size as usize != wide.len() - 1 || loaded != wide {
        return Err(io::Error::other("unexpected loaded component path"));
    }
    // SAFETY: the module stays loaded and ENTRY is a NUL-terminated ASCII name.
    let entry = unsafe { GetProcAddress(module, ENTRY.as_ptr()) };
    if entry.is_null() {
        return Err(io::Error::other("CLI ABI or package version mismatch"));
    }
    // SAFETY: the pinned library exports this exact versioned scalar ABI.
    let status = unsafe {
        let run: unsafe extern "system" fn() -> u32 = std::mem::transmute(entry);
        run()
    };
    u8::try_from(status).map_err(|_| io::Error::other("invalid CLI exit status"))
}

fn main() -> ExitCode {
    match dispatch() {
        Ok(code) => code.into(),
        Err(error) => {
            eprintln!("qzip: cannot start {DLL}: {error}");
            ExitCode::FAILURE
        }
    }
}
