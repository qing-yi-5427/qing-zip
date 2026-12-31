//! Native window-frame appearance. Keep GPUI responsible for the client area.
use std::sync::OnceLock;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE,
    },
    System::SystemInformation::OSVERSIONINFOW,
    UI::WindowsAndMessaging::GetWindowThreadProcessId,
};

#[link(name = "ntdll")]
extern "system" {
    fn RtlGetVersion(version: *mut OSVERSIONINFOW) -> i32;
}

pub(crate) fn windows_build() -> u32 {
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        if unsafe { RtlGetVersion(&mut version) } == 0 {
            version.dwBuildNumber
        } else {
            0
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appearance {
    pub dark: bool,
    pub material: &'static str,
}

fn attribute(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: i32) -> Result<(), String> {
    // Both supported attributes accept a 32-bit BOOL or enum by value.
    unsafe {
        DwmSetWindowAttribute(
            window,
            attribute,
            std::ptr::from_ref(&value).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    }
    .map_err(|error| error.to_string())
}

fn available_material(requested: &str, build: u32) -> Result<&'static str, String> {
    match requested {
        "acrylic" if build >= 22621 => Ok("acrylic"),
        "mica" if build >= 22621 => Ok("mica"),
        "solid" | "mica" | "acrylic" => Ok("solid"),
        _ => Err("不支持的窗口材质".into()),
    }
}

/// Apply once after creating a window, then upon appearance changes. A user
/// changing themes must affect each open window even if they share a UI thread.
pub fn set_appearance(hwnd: isize, dark: bool, material: &str) -> Result<Appearance, String> {
    let window = HWND(hwnd as *mut _);
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
    }
    if pid != std::process::id() {
        return Err("窗口不可用".into());
    }
    let build = windows_build();
    let material = available_material(material, build)?;
    if build >= 22000 {
        attribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, dark.into())?;
    }
    if build >= 22621 {
        let backdrop = match material {
            "acrylic" => DWMSBT_TRANSIENTWINDOW,
            "mica" => DWMSBT_MAINWINDOW,
            _ => DWMSBT_NONE,
        };
        attribute(window, DWMWA_SYSTEMBACKDROP_TYPE, backdrop.0)?;
    }
    Ok(Appearance { dark, material })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_supported_backdrop_per_window() {
        assert_eq!(available_material("mica", 22000).unwrap(), "solid");
        assert_eq!(available_material("acrylic", 22621).unwrap(), "acrylic");
        assert_eq!(available_material("mica", 26100).unwrap(), "mica");
        assert_eq!(available_material("solid", 22621).unwrap(), "solid");
        assert!(available_material("other", 22621).is_err());
        assert!(set_appearance(0, true, "solid").is_err());
    }
}
