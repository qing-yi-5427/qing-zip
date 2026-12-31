//! Render PNG-in-ICO directories with optical variants for small list sizes.
//! Explorer documents remain separate from the application resource group.
#[path = "artwork/explorer.rs"]
pub(crate) mod explorer;
use resvg::{tiny_skia, usvg};
use sha2::{Digest, Sha256};
use std::{fmt::Write, fs, path::Path};

const SIZES: [u32; 12] = [16, 20, 24, 28, 32, 36, 40, 48, 64, 96, 128, 256];

pub(crate) fn png(n: u32, src: &[u8]) -> Vec<u8> {
    let tree = usvg::Tree::from_data(src, &usvg::Options::default()).expect("parse vector icon");
    let mut bitmap = tiny_skia::Pixmap::new(n, n).unwrap();
    let scale = n as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut bitmap.as_mut(),
    );
    bitmap.encode_png().unwrap()
}

fn ico(image: impl Fn(u32) -> Vec<u8>) -> Vec<u8> {
    let mut data = vec![0u8, 0, 1, 0, SIZES.len() as u8, 0];
    let mut payload = Vec::new();
    for n in SIZES {
        let png = image(n);
        data.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        data.extend((png.len() as u32).to_le_bytes());
        data.extend(((6 + 16 * SIZES.len() + payload.len()) as u32).to_le_bytes());
        payload.extend(png);
    }
    data.extend(payload);
    data
}

pub fn render(dir: &Path) {
    let logo = ico(|n| {
        let file = if n <= 24 {
            "artwork/mark-small.svg"
        } else {
            "artwork/mark.svg"
        };
        let image = png(n, &fs::read(file).expect("read qing-zip artwork"));
        if matches!(n, 16 | 24 | 32 | 48 | 128 | 256) {
            fs::write(dir.join(format!("mark-{n}.png")), &image).unwrap();
        }
        image
    });
    fs::write(dir.join("qing-zip.ico"), logo).unwrap();
    let documents = dir.join("assets/icons");
    fs::create_dir_all(&documents).unwrap();
    let mut hashes = String::from("&[\n");
    for kind in explorer::TYPES {
        let bytes = ico(|n| png(n, kind.document(n).as_bytes()));
        let hash: [u8; 32] = Sha256::digest(&bytes).into();
        fs::write(documents.join(format!("{}.ico", kind.name)), bytes).unwrap();
        writeln!(hashes, "({:?}, {:?}),", kind.name, hash).unwrap();
    }
    hashes.push_str("]\n");
    fs::write(dir.join("icon-digests.rs"), hashes).unwrap();
}
