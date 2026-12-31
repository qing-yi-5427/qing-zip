//! The x64 distribution shares the application code between two Windows
//! subsystems. No command forwarding, secondary process, or PATH lookup.
use std::{ffi::c_void, os::windows::ffi::OsStrExt, process::ExitCode};

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

fn dispatch(desktop: bool) -> std::io::Result<u8> {
    let path = std::env::current_exe()?.with_file_name("qing_zip_app.dll");
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // Load only the explicit sibling. Its dependencies are system libraries.
    // Keep the module loaded until exit, including during TLS cleanup.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
    let module = unsafe {
        LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
    };
    if module.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let name = concat!("qing_zip_dispatch_v1_", env!("CARGO_PKG_VERSION"), "\0");
    let entry = unsafe { GetProcAddress(module, name.as_ptr()) };
    if entry.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the versioned export in qzip-gui/src/lib.rs uses the same
    // Windows ABI and accepts only a scalar selector. No Rust types cross it.
    let run: unsafe extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(entry) };
    Ok(unsafe { run(u32::from(desktop)) } as u8)
}

pub fn launch(desktop: bool) -> ExitCode {
    match dispatch(desktop) {
        Ok(code) => code.into(),
        Err(error) => {
            eprintln!("qing-zip: cannot load qing_zip_app.dll: {error}");
            // Installer actions and the shell server must never block on a dialog.
            if desktop && !std::env::args_os().nth(1).is_some_and(|arg| arg.to_string_lossy().starts_with("--")) {
                #[link(name = "user32")]
                extern "system" {
                    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, title: *const u16, flags: u32) -> i32;
                }
                let message: Vec<_> = format!(
                    "无法加载同目录的 qing_zip_app.dll。请重新解压完整的便携包，或重新安装 qing-zip。\n\n{error}"
                ).encode_utf16().chain([0]).collect();
                let title: Vec<_> = "qing-zip\0".encode_utf16().collect();
                unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), 0x10); }
            }
            ExitCode::FAILURE
        }
    }
}
