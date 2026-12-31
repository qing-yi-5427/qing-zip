//! Probe the exact local DirectWrite query used by GPUI 0.2.2, without a UI.
//! Each invocation measures a newly obtained collection and a forced refresh.
//! The labels, weights and families come from qing-zip, never from user files.
use std::time::Instant;
use windows::{Win32::Graphics::DirectWrite::*, core::HSTRING};

fn main() -> windows::core::Result<()> {
    let refresh = match std::env::args().nth(1).as_deref() {
        Some("cached") => false,
        Some("refresh") => true,
        _ => panic!("expected cached or refresh"),
    };
    // SAFETY: the shared factory, collection, owning strings and font sets
    // remain alive on this thread throughout the read-only calls.
    unsafe {
        let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        for check in [refresh, true] {
            let mut output = None;
            let started = Instant::now();
            factory.GetSystemFontCollection(false, &mut output, check)?;
            let micros = started.elapsed().as_micros();
            let fonts = output.expect("DirectWrite collection").GetFontSet()?;
            println!("@\t{check}\t{micros}\t{}", fonts.GetFontCount());
            for family in [
                "Segoe UI Variable",
                "Segoe UI Variable Text",
                "Segoe UI",
                "Microsoft YaHei UI",
                "Consolas",
            ] {
                for weight in [
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_WEIGHT_BOLD,
                ] {
                    let matches = fonts.GetMatchingFonts(
                        &HSTRING::from(family),
                        weight,
                        DWRITE_FONT_STRETCH_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                    )?;
                    let n = matches.GetFontCount();
                    let valid = n > 0 && matches.GetFontFaceReference(0)?.CreateFontFace().is_ok();
                    println!("{family}\t{}\t{n}\t{valid}", weight.0);
                }
            }
        }
    }
    Ok(())
}
