//! Keep the image 0.25.8 thumbnail sampling rules for small RGB(A) images.
//! Precompute the two axes once, then process the channels together with SSE2.
//! Other pixel formats and all reductions use image's normal implementation.
use image::DynamicImage;

pub(super) fn make(image: &DynamicImage) -> DynamicImage {
    const SIDE: u32 = 320;
    #[cfg(target_arch = "x86_64")]
    if image.width().max(image.height()) < SIDE && image.width().min(image.height()) > 0 {
        let scale = f64::from(SIDE) / f64::from(image.width().max(image.height()));
        let scaled = |n| (f64::from(n) * scale).round() as u32;
        let (w, h) = (scaled(image.width()), scaled(image.height()));
        match image {
            DynamicImage::ImageRgba8(src) => return DynamicImage::ImageRgba8(enlarge(src, w, h)),
            DynamicImage::ImageRgb8(src) => return DynamicImage::ImageRgb8(enlarge(src, w, h)),
            _ => {}
        }
    }
    image.thumbnail(SIDE, SIDE)
}

#[cfg(target_arch = "x86_64")]
fn axis(input: usize, output: usize) -> Vec<(usize, usize, f32)> {
    // A cell containing one source sample takes that sample verbatim.
    // Between samples, use the midpoint of the fractional cell endpoints.
    let scale = input as f32 / output as f32;
    (0..output)
        .map(|i| {
            let start = i as f32 * scale;
            let end = start + scale;
            let a = (start.ceil() as usize).min(input - 1);
            let b = (end.ceil() as usize).min(input);
            if a < b {
                (a, a, 0.0)
            } else {
                (a - 1, a, (start.fract() + end.fract()) * 0.5)
            }
        })
        .collect()
}

#[cfg(target_arch = "x86_64")]
fn enlarge<P: image::Pixel<Subpixel = u8> + 'static>(
    source: &image::ImageBuffer<P, Vec<u8>>,
    width: u32,
    height: u32,
) -> image::ImageBuffer<P, Vec<u8>> {
    use image::GenericImageView;
    use std::arch::x86_64::*;
    let channels = usize::from(P::CHANNEL_COUNT);
    let stride = source.width() as usize * channels;
    let columns = axis(source.width() as usize, width as usize);
    let rows = axis(source.height() as usize, height as usize);
    let mut output = source.buffer_with_dimensions(width, height);
    // Only two small rows are needed. All accesses use checked slices.
    let mut samples = Vec::with_capacity(2 * source.width() as usize);
    let target: &mut [u8] = output.as_mut();
    // SAFETY: SSE2 is part of the x86-64 baseline. These intrinsics only
    // operate on registers, with no raw pointer loads or stores.
    unsafe {
        let zero = _mm_setzero_si128();
        for ((y0, y1, y), line) in rows
            .into_iter()
            .zip(target.chunks_exact_mut(width as usize * channels))
        {
            samples.clear();
            for row in [y0, y1] {
                let offset = row * stride;
                for pixel in source.as_raw()[offset..offset + stride].chunks_exact(channels) {
                    let mut bytes = [0; 4];
                    bytes[..channels].copy_from_slice(pixel);
                    let packed = _mm_cvtsi32_si128(i32::from_le_bytes(bytes));
                    let wide = _mm_unpacklo_epi16(_mm_unpacklo_epi8(packed, zero), zero);
                    samples.push(_mm_cvtepi32_ps(wide));
                }
            }
            let (upper, lower) = samples.split_at(source.width() as usize);
            for (&(a, b, x), pixel) in columns.iter().zip(line.chunks_exact_mut(channels)) {
                // Preserve the order of f32 operations and truncate exactly
                // as image does, including the alpha channel.
                let tr = _mm_mul_ps(upper[b], _mm_set1_ps((1.0 - y) * x));
                let br = _mm_mul_ps(lower[b], _mm_set1_ps(y * x));
                let tl = _mm_mul_ps(upper[a], _mm_set1_ps((1.0 - y) * (1.0 - x)));
                let bl = _mm_mul_ps(lower[a], _mm_set1_ps(y * (1.0 - x)));
                let values = _mm_add_ps(_mm_add_ps(_mm_add_ps(tr, br), tl), bl);
                let words = _mm_packs_epi32(_mm_cvttps_epi32(values), zero);
                let packed = _mm_cvtsi128_si32(_mm_packus_epi16(words, zero));
                pixel.copy_from_slice(&packed.to_le_bytes()[..channels]);
            }
        }
    }
    output
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use super::*;

    #[test]
    fn small_image_samples_match_image_crate() {
        for (w, h) in [
            (1, 1),
            (1, 319),
            (317, 1),
            (2, 3),
            (7, 13),
            (16, 16),
            (33, 65),
            (100, 137),
            (128, 128),
            (179, 59),
            (246, 305),
            (319, 319),
            (320, 12),
            (961, 570),
        ] {
            let src = image::RgbaImage::from_fn(w, h, |x, y| {
                image::Rgba([
                    (x * 97 + y) as u8,
                    (y * 71 + x) as u8,
                    (x ^ y) as u8,
                    (x * y * 29) as u8,
                ])
            });
            let rgba = DynamicImage::ImageRgba8(src);
            for input in [DynamicImage::ImageRgb8(rgba.to_rgb8()), rgba] {
                let actual = make(&input);
                let expected = input.thumbnail(320, 320);
                assert_eq!(
                    (
                        actual.width(),
                        actual.height(),
                        actual.color(),
                        actual.color_space()
                    ),
                    (
                        expected.width(),
                        expected.height(),
                        expected.color(),
                        expected.color_space()
                    )
                );
                assert!(
                    actual.as_bytes() == expected.as_bytes(),
                    "different pixels at {w}x{h}"
                );
            }
        }
    }
}
