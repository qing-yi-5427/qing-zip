//! Product artwork. Painted once during the build, with no font, filesystem
//! or shell lookups during scrolling. Coordinates are in a 24-unit grid.
use crate::resources::{explorer, png};
use std::{fmt::Write, fs, path::Path};

#[path = "kind.rs"]
mod kind;
use kind::Kind;

pub fn render(out: &Path) {
    let mut lookup = String::from("[\n");
    for &kind in Kind::ALL {
        for dark in [false, true] {
            for size in [36_u32, 176] {
                let svg = artwork(kind, dark, size == 36);
                let image = png(size, svg.as_bytes());
                let name = format!("file-{kind:?}-{dark}-{size}.png");
                fs::write(out.join(&name), image).unwrap();
                writeln!(
                    lookup,
                    r#"include_bytes!(concat!(env!("OUT_DIR"), "/{name}")),"#
                )
                .unwrap();
            }
        }
    }
    lookup.push_str("]\n");
    fs::write(out.join("file-art.rs"), lookup).unwrap();
}

fn artwork(kind: Kind, dark: bool, compact: bool) -> String {
    let content = match kind {
        Kind::Folder => folder(dark, compact),
        Kind::Zip => return archive("zip", dark, compact),
        Kind::SevenZip => return archive("7z", dark, compact),
        Kind::Rar => return archive("rar", dark, compact),
        Kind::Tar => return archive("tar", dark, compact),
        Kind::Archive => return archive("archive", dark, compact),
        _ => sheet(kind, dark, compact),
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{content}</svg>"#
    )
}

fn gradient(name: &str, top: &str, bottom: &str) -> String {
    format!(
        r##"<linearGradient id="{name}" x1=".3" x2=".65" y1="0" y2="1">
      <stop stop-color="#{top}"/><stop offset="1" stop-color="#{bottom}"/>
    </linearGradient>"##
    )
}

fn folder(dark: bool, compact: bool) -> String {
    let (back, face, base, rim) = if dark {
        ("478FD8", "8DD3FF", "4C98F4", "84C3FB")
    } else {
        ("3172C7", "79C4FF", "3989EC", "276CC7")
    };
    let paint = gradient("front", face, base);
    let seam = if compact { 0.65 } else { 0.32 };
    format!(
        r##"<defs>{paint}</defs>
    <path fill="#{back}" d="M1.5 18.5V5.6Q1.5 3.5 3.6 3.5H8Q9 3.5 9.7 4.2L11.2 5.7H20.3Q22.3 5.7 22.3 7.8V18.5Q22.3 20.5 20.3 20.5H3.5Q1.5 20.5 1.5 18.5Z"/>
    <rect x="3" y="7.2" width="17.9" height="10" rx="1" fill="#E3F3FF"/>
    <path fill="url(#front)" stroke="#{rim}" stroke-width="{seam}" d="M1.4 10.9Q1.4 9.4 3 9.4H10Q11.1 9.4 11.8 8.9L12.7 8.2Q13.3 7.7 14.3 7.7H21Q22.6 7.7 22.6 9.3L22.1 18.8Q22 20.7 20 20.7H4Q2 20.7 1.9 18.8Z"/>
    <path fill="none" stroke="white" stroke-opacity=".48" stroke-width=".5" d="M2.1 11Q2.1 10 3.3 10H10.1Q11.3 10 12.1 9.4L13.2 8.6Q13.6 8.3 14.4 8.3H20.8Q22 8.3 22 9.4"/>"##
    )
}

const PAPER: &str = "M4 4Q4 1.8 6.2 1.8H14.7L20 7.1V20Q20 22.2 17.8 22.2H6.2Q4 22.2 4 20Z";
const FOLD: &str = "M14.7 1.8V5.5Q14.7 7.1 16.3 7.1H20";

fn archive(name: &str, dark: bool, compact: bool) -> String {
    let asset = explorer::TYPES
        .iter()
        .find(|item| item.name == name)
        .expect("every in-app archive mark is also an Explorer document");
    // Use the heavier, small-size strokes for list rows. Grid cells share
    // their optical variant with the large system icon.
    asset.for_surface(if compact { 24 } else { 176 }, dark)
}

fn ink(kind: Kind, dark: bool) -> &'static str {
    let (day, night) = match kind {
        Kind::Text | Kind::Blank => ("526985", "BDCDE4"),
        Kind::Document => ("326BD1", "89B5FF"),
        Kind::Sheet => ("138461", "65D7AB"),
        Kind::Slide => ("BF592D", "FAAB73"),
        Kind::Pdf => ("C93D4D", "FF8998"),
        Kind::Code => ("A06020", "F5BC78"),
        Kind::Image => ("118689", "69DDD5"),
        Kind::Music => ("9951AF", "E3A6F3"),
        Kind::Video => ("6D53BB", "B29CFF"),
        Kind::Disk => ("4769B3", "93B3F5"),
        Kind::Program => ("3B62A4", "9ABFF8"),
        Kind::Settings => ("516584", "ADBDD2"),
        Kind::Folder | Kind::Archive | Kind::Zip | Kind::SevenZip | Kind::Rar | Kind::Tar => {
            unreachable!()
        }
    };
    if dark { night } else { day }
}

fn sheet(kind: Kind, dark: bool, compact: bool) -> String {
    let (top, base, edge, crease) = if dark {
        ("39475A", "263346", "8495AE", "556A86")
    } else {
        ("FFFFFF", "EDF2FA", "899EBB", "DBE5F2")
    };
    let fill = gradient("paper", top, base);
    let glyph = ink(kind, dark);
    let shade = if matches!(kind, Kind::Text | Kind::Blank) {
        0.
    } else {
        0.055
    };
    let border = if compact { 1.05 } else { 0.48 };
    let stroke = if compact { 1.65 } else { 1.13 };
    let mark = mark(kind, compact);
    format!(
        r##"<defs>{fill}</defs>
      <path d="{PAPER}" transform="translate(0 .55)" fill="#172A46" fill-opacity=".12"/>
      <path d="{PAPER}" fill="url(#paper)"/>
      <path d="{PAPER}" fill="#{glyph}" fill-opacity="{shade}"/>
      <path d="{FOLD}Z" fill="#{crease}"/>
      <path d="{PAPER} {FOLD}" fill="none" stroke="#{edge}" stroke-width="{border}" stroke-linecap="round" stroke-linejoin="round"/>
      <g fill="none" stroke="#{glyph}" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">{mark}</g>"##
    )
}

fn mark(kind: Kind, compact: bool) -> &'static str {
    match kind {
        Kind::Blank => "",
        Kind::Text if compact => r#"<path d="M7.5 9H12M7.5 13H16.5M7.5 17H14"/>"#,
        Kind::Text => {
            r#"<path stroke-width="1.55" d="M7.5 7H11.5"/>
        <path stroke-opacity=".88" d="M7.5 10.5H16.5M7.5 13H16.5M7.5 15.5H16.5M7.5 18H13.5"/>"#
        }
        Kind::Document => r#"<path d="M7.5 12V10H16.5V12M12 10V18M10 18H14"/>"#,
        Kind::Sheet => {
            r#"<rect x="7" y="9.5" width="10" height="8.5" rx=".7"/>
        <path d="M7 13H17M11 13V18"/>"#
        }
        Kind::Slide => r#"<path d="M7 9H17M7.7 9V15H16.3V9M12 15V17L9.5 19M12 17L14.5 19"/>"#,
        Kind::Pdf if compact => r#"<path d="M9.5 18V9H12.8A2.7 2.7 0 0 1 12.8 14.4H9.5"/>"#,
        Kind::Pdf => {
            r#"<path stroke-width="1.05" d="M6.3 16.3V11.5H8A1.3 1.3 0 0 1 8 14.1H6.3M10.8 11.5H11.8Q13.8 11.5 13.8 13.9Q13.8 16.3 11.8 16.3H10.8ZM15.3 16.3V11.5H18M15.3 13.9H17.4"/>"#
        }
        Kind::Code => r#"<path d="M9.2 11L6.7 14L9.2 17M14.8 11L17.3 14L14.8 17M13 10L11 18"/>"#,
        Kind::Image => {
            r#"<path d="M6.7 17.3L10 13.1L12 15.1L14.5 11.8L17.3 17.3Z"/>
        <circle cx="9.3" cy="9.5" r=".9"/>"#
        }
        Kind::Music => {
            r#"<path d="M10.5 16.3V10L16 8.8V15M10.5 12.6L16 11.4"/>
        <ellipse cx="9" cy="16.6" rx="1.5" ry="1.1"/><ellipse cx="14.5" cy="15.4" rx="1.5" ry="1.1"/>"#
        }
        Kind::Video => r#"<path stroke-width="1.8" d="M9.3 9.5L16.5 14L9.3 18.5Z"/>"#,
        Kind::Disk => r#"<circle cx="12" cy="13.7" r="4.9"/><circle cx="12" cy="13.7" r=".9"/>"#,
        Kind::Program => {
            r#"<rect x="6.9" y="9.5" width="10.2" height="8.5" rx="1"/><path d="M7 12.5H17"/>"#
        }
        Kind::Settings => r#"<path d="M7.5 11H16.5M7.5 16.5H16.5M10 9V13M14 14.5V18.5"/>"#,
        Kind::Folder | Kind::Archive | Kind::Zip | Kind::SevenZip | Kind::Rar | Kind::Tar => {
            unreachable!()
        }
    }
}
