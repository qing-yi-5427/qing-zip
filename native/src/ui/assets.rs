use gpui::{prelude::*, *};
use std::borrow::Cow;

pub struct Assets;

/// Render the window mark on the first frame, independent of the background
/// image cache. The PNG is generated from our SVG at build time.
pub fn brand(size: f32, cx: &App) -> Img {
    use std::sync::{Arc, OnceLock};
    static LOGO: OnceLock<Arc<RenderImage>> = OnceLock::new();
    let logo = LOGO.get_or_init(|| {
        let png = include_bytes!(concat!(env!("OUT_DIR"), "/mark-128.png"));
        gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec())
            .to_image_data(cx.svg_renderer())
            .expect("build-time brand asset")
    });
    img(logo.clone()).size(px(size)).flex_none()
}
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "app-icon.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/mark-128.png"
            )))));
        }
        let Some(d) = path_data(path) else {
            return Ok(None);
        };
        let svg = format!(
            r#"<svg viewBox="0 0 24 24" width="24" height="24" xmlns="http://www.w3.org/2000/svg"><path d="{d}" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" fill="none"/></svg>"#
        );
        Ok(Some(Cow::Owned(svg.into_bytes())))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

pub fn icon(name: &'static str, sz: f32, color: Hsla) -> Svg {
    svg().path(name).flex_none().size(px(sz)).text_color(color)
}

mod file_icon;
pub use file_icon::file_icon;

fn path_data(n: &str) -> Option<&'static str> {
    Some(match n {
        "archive" => {
            "M6 2.8H18Q20 2.8 20 5V19Q20 21.2 18 21.2H6Q4 21.2 4 19V5Q4 2.8 6 2.8ZM11 3V6H13V9H11V12H13V14H10.7L10 17.5H14L13 14"
        }
        "folder" => {
            "M3 18.8V5Q3 3.8 4.5 3.8H9L11.7 6.4H19.5Q21 6.4 21 8V18.8Q21 20 19.5 20H4.5Q3 20 3 18.8ZM3 9.4H21"
        }
        "folder-full" => {
            "M2.5 18.5V5.3Q2.5 4 4 4H9.5L12 6.7H20Q21.5 6.7 21.5 8.2V18.5Q21.5 20 20 20H4Q2.5 20 2.5 18.5ZM3 9H21M3.6 11H20.4M3.6 12.4H20.4M3.6 13.8H20.4M3.6 15.2H20.4M3.6 16.6H20.4M3.6 18H20.4M3.6 19H20.4"
        }
        "open" => {
            "M2 18V6Q2 4 4 4H9L11.5 6.6H18Q20 6.6 20 8M2 18L5 10.5H22L19.2 19Q18.8 20 17.5 20H4Q2 20 2 18Z"
        }
        "file" => "M5 4Q5 2.5 6.5 2.5H14L19 7.5V20Q19 21.5 17.5 21.5H6.5Q5 21.5 5 20ZM14 3V8H19",
        "doc" => {
            "M5 4Q5 2.5 6.5 2.5H14L19 7.5V20Q19 21.5 17.5 21.5H6.5Q5 21.5 5 20ZM14 3V8H19M8.5 12H15.5M8.5 15.5H13.5"
        }
        "table" => "M5 4H19Q21 4 21 6V18Q21 20 19 20H5Q3 20 3 18V6Q3 4 5 4ZM3 9H21M3 14H21M10 9V20",
        "image" => {
            "M5 3H19Q21 3 21 5V19Q21 21 19 21H5Q3 21 3 19V5Q3 3 5 3ZM3.5 17L10 10.5L16 16.5M14 14.5L17 11.5L21 15.5M15 7.5a1 1 0 1 0 2 0a1 1 0 1 0-2 0"
        }
        "media" => "M21 12a9 9 0 1 1-18 0a9 9 0 1 1 18 0M10 8L16 12L10 16Z",
        "code" => "M7 7L2 12L7 17M17 7L22 12L17 17M14 4L10 20",
        "plus" => "M5 12H19M12 5V19",
        "close" => "M6 6L18 18M18 6L6 18",
        "completed" => "M21.2 12a9.2 9.2 0 1 1-18.4 0a9.2 9.2 0 1 1 18.4 0M7.6 12l3 3 5.9-6.1",
        "attention" => {
            "M10.3 4.5Q12 1.5 13.7 4.5L21.5 18Q22.8 20.5 20 20.5H4Q1.2 20.5 2.5 18ZM12 9V13.4M12 16.7V17"
        }
        "stopped" => "M21.2 12a9.2 9.2 0 1 1-18.4 0a9.2 9.2 0 1 1 18.4 0M9 9h6v6H9Z",
        "failed" => "M21.2 12a9.2 9.2 0 1 1-18.4 0a9.2 9.2 0 1 1 18.4 0M9 9l6 6M15 9l-6 6",
        "check" => "M4.5 12L9.5 17L19.5 6.8",
        "instant" => "M13.7 2.5L4.8 13.1H11L10.3 21.5L19.2 10.9H13Z",
        "extract" => {
            "M12 3V15M7.5 10.5L12 15L16.5 10.5M3.5 14.5V18Q3.5 20.5 6 20.5H18Q20.5 20.5 20.5 18V14.5"
        }
        "create" => "M3 8L12 3L21 8V17L12 22L3 17ZM3 8L12 13L21 8M12 13V22M8 5.5L17 10.5",
        "shield" => "M4 6L12 2.8L20 6V11Q19 18 12 21.5Q5 18 4 11ZM8.5 11.8L11 14.3L15.8 9.5",
        "search" => "M17 10.5A6.5 6.5 0 1 1 4 10.5A6.5 6.5 0 1 1 17 10.5M15 15L20.5 20.5",
        "left" => "M14.5 5.5L8 12L14.5 18.5",
        "right" => "M9.5 5.5L16 12L9.5 18.5",
        "down" => "M5.5 9L12 15.5L18.5 9",
        "up" => "M5.5 15L12 8.5L18.5 15",
        "back" => "M20 12H4M11 5L4 12L11 19",
        "forward" => "M4 12H20M13 5L20 12L13 19",
        "parent" => "M12 20V4M5 11L12 4L19 11",
        "more" => "M4.5 11.9a.7.7 0 1 1 0 .2M11.5 11.9a.7.7 0 1 1 0 .2M18.5 11.9a.7.7 0 1 1 0 .2",
        "menu" => "M4 6.5H20M4 12H20M4 17.5H20",
        "list" => "M8 6H21M8 12H21M8 18H21M3 6H4M3 12H4M3 18H4",
        "tasks" => {
            "M4 5L5.8 6.8L9 3.6M12 5H21M4 12L5.8 13.8L9 10.6M12 12H21M4 19L5.8 20.8L9 17.6M12 19H21"
        }
        "tools" => "M3.5 3.5H10V10H3.5ZM14 3.5H20.5V10H14ZM3.5 14H10V20.5H3.5ZM14 14H20.5V20.5H14Z",
        "settings" => {
            "M3 6H7M11 6H21M3 12H14M18 12H21M3 18H6M10 18H21M7 6a2 2 0 1 0 4 0a2 2 0 1 0-4 0M14 12a2 2 0 1 0 4 0a2 2 0 1 0-4 0M6 18a2 2 0 1 0 4 0a2 2 0 1 0-4 0"
        }
        "home" => "M2.5 11L12 3L21.5 11M5 9V20H10V14H14V20H19V9",
        "history" => "M3 5V10H8M3.4 9A9 9 0 1 1 4 16M12 7V12L15 14",
        "refresh" => "M4 4V9H9M4 9A8.5 8.5 0 0 1 20 9M20 20V15H15M20 15A8.5 8.5 0 0 1 4 15",
        "side" => "M5 4H19Q21 4 21 6V18Q21 20 19 20H5Q3 20 3 18V6Q3 4 5 4ZM9 4V20",
        "dual" => "M5 4H19Q21 4 21 6V18Q21 20 19 20H5Q3 20 3 18V6Q3 4 5 4ZM12 4V20",
        "undo" => "M8 5 3 10 8 15M4 10H14.5A6 6 0 0 1 20.5 16V19",
        "redo" => "M16 5 21 10 16 15M20 10H9.5A6 6 0 0 0 3.5 16V19",
        "cut" => {
            "M9 6.5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M9 17.5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M8.5 8 21 20M8.5 16 21 4"
        }
        "select-all" => {
            "M4 7V4H7M10.5 4H13.5M17 4H20V7M20 10.5V13.5M20 17V20H17M13.5 20H10.5M7 20H4V17M4 13.5V10.5M8 8H16V16H8Z"
        }
        "paste" => {
            "M8 5H6Q4 5 4 7V19Q4 21 6 21H11 M16 5H18Q20 5 20 7V9 M10 3H14Q16 3 16 5V7H8V5Q8 3 10 3Z M13 13Q13 12 14 12H20Q21 12 21 13V20Q21 21 20 21H14Q13 21 13 20Z"
        }
        "copy" => "M9 8H19Q21 8 21 10V19Q21 21 19 21H9Q7 21 7 19V10Q7 8 9 8ZM3 15V5Q3 3 5 3H15",
        "edit" => "M4 16L16.5 3.5Q18 2 19.5 3.5L20.5 4.5Q22 6 20.5 7.5L8 20L3 21ZM14 6L18 10",
        "trash" => "M3 6H21M9 6V3H15V6M5 6L6 20Q6 21 8 21H16Q18 21 18 20L19 6M10 10V17M14 10V17",
        "lock" => {
            "M6 10H18Q20 10 20 12V19Q20 21 18 21H6Q4 21 4 19V12Q4 10 6 10ZM7.5 10V7A4.5 4.5 0 1 1 16.5 7V10M12 14V17"
        }
        "key" => "M12 13A6 6 0 1 1 15 16L10 21H3V17L12 8M17 7H17.2",
        "info" => "M21 12a9 9 0 1 1-18 0a9 9 0 1 1 18 0M12 11V16M12 7.7V8",
        "eye" => "M2 12Q12-2 22 12Q12 26 2 12ZM15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
        "moon" => "M20.7 14.3A9 9 0 1 1 9.7 3.3C8.5 9.8 14.2 15.5 20.7 14.3Z",
        "sun" => {
            "M17 12a5 5 0 1 1-10 0a5 5 0 1 1 10 0M12 2V4M12 20V22M2 12H4M20 12H22M5 5L6.5 6.5M17.5 17.5L19 19M5 19L6.5 17.5M17.5 6.5L19 5"
        }
        "display" => "M4 4H20Q21 4 21 5V16Q21 17 20 17H4Q3 17 3 16V5Q3 4 4 4ZM12 17V21M8 21H16",
        "min" => "M4 12H20",
        "max" => "M5 5H19V19H5Z",
        "restore" => "M5 8H16V19H5ZM8 8V5H19V16H16",
        "split" => {
            "M3 6H6Q9 6 12 12T18 18H21M17 14L21 18L17 22M3 18H6Q9 18 12 12T18 6H21M17 2L21 6L17 10"
        }
        "merge" => "M3 5H5Q8 5 11 12H21M3 19H5Q8 19 11 12M17 8L21 12L17 16",
        "layers" => "M2.7 7L12 2.7L21.3 7L12 11.3ZM2.7 12L12 16.3L21.3 12M2.7 17L12 21.3L21.3 17",
        "sliders" => {
            "M4 6H7M11 6H20M4 12H13M17 12H20M4 18H8M12 18H20M11 6a2 2 0 1 1-4 0a2 2 0 1 1 4 0M17 12a2 2 0 1 1-4 0a2 2 0 1 1 4 0M12 18a2 2 0 1 1-4 0a2 2 0 1 1 4 0"
        }
        "mouse" => "M5 9a7 7 0 0 1 14 0v6a7 7 0 0 1-14 0ZM12 2V10H19",
        "linked-file" => {
            "M10 21H6Q4 21 4 19V5Q4 3 6 3H13L19 9V10M13 3V9H19M14 16L16.5 13.5A3 3 0 0 1 20.7 17.7L19 19.4M17.8 17L15.3 19.5A3 3 0 0 1 11.1 15.3L12.7 13.6"
        }
        "repair-volume" => {
            "M4 8V5Q4 3 6 3H18Q20 3 20 5V8ZM5 8V18Q5 20 7 20H17Q19 20 19 18V8M12 11V17M9 14H15"
        }
        "speed" => "M3 18A10 10 0 1 1 21 18ZM12 14L17 9M6 12H7M12 6V7",
        "repair" => {
            "M21 7A6 6 0 0 1 13 14L6 21A2.1 2.1 0 0 1 3 18L10 11A6 6 0 0 1 17 3L13 7L17 11Z"
        }
        "hash" => "M9 3L6 21M18 3L15 21M3 9H21M2 15H20",
        "save" => "M3.5 3.5H16L20.5 8V20H3.5ZM8 3.5V9H16V3.5M8 20V13H16V20",
        "pop" => "M14 3H21V10M21 3L11 13M9 5H4V20H19V15",
        _ => return None,
    })
}
