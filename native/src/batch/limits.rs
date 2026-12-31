//! Preferences and the worker use exact bytes. The workbench and batch
//! editor share a decimal GiB representation, including legacy byte limits.
const GIB: u64 = 1 << 30;

pub fn display_gib(bytes: u64) -> String {
    if bytes.is_multiple_of(GIB) {
        return (bytes / GIB).to_string();
    }
    // Exact decimal even for profiles that set non-MiB-aligned limits.
    format!(
        "{}.{:030}",
        bytes / GIB,
        u128::from(bytes % GIB) * 5u128.pow(30)
    )
    .trim_end_matches('0')
    .to_owned()
}

/// In an editable field the parser rounds to the nearest byte. Ten decimal
/// places keep the maximum round-trip error below 0.054 bytes even for
/// non-MiB-aligned profiles. Avoid floats so this holds through u64::MAX.
pub fn edit_gib(bytes: u64) -> String {
    let whole = bytes / GIB;
    let remainder = bytes % GIB;
    if remainder == 0 {
        return whole.to_string();
    }
    let scaled = (remainder * 10_000_000_000 + GIB / 2) / GIB;
    format!("{whole}.{scaled:010}")
        .trim_end_matches('0')
        .to_owned()
}

pub fn parse_gib(s: &str) -> Option<u64> {
    let (whole, part) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() && part.is_empty()
        || part.len() > 30
        || !whole
            .bytes()
            .chain(part.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let n = if whole.is_empty() {
        0
    } else {
        whole.parse::<u64>().ok()?
    };
    let scale = part.len() as u32;
    let digits = if part.is_empty() {
        0
    } else {
        part.parse::<u128>().ok()?
    };
    let divisor = 5u128.pow(scale);
    let fraction = ((digits << (30 - scale)) + divisor / 2) / divisor;
    n.checked_mul(GIB)?
        .checked_add(u64::try_from(fraction).ok()?)
}

#[cfg(test)]
mod tests {
    use super::{GIB, display_gib, edit_gib, parse_gib};

    #[test]
    fn compact_editor_text_round_trips_every_sample_to_the_same_byte() {
        for whole in [0, 1, 50, u64::MAX / GIB] {
            for n in (0..GIB)
                .step_by(1_000_003)
                .chain([GIB - 1, GIB / 2 + 19, 1])
            {
                let bytes = whole * GIB + n;
                let text = edit_gib(bytes);
                assert!(
                    text.split_once('.')
                        .is_none_or(|(_, fraction)| fraction.len() <= 10)
                );
                assert_eq!(parse_gib(&text), Some(bytes));
            }
        }
        assert_eq!(edit_gib(3 << 29), "1.5");
        assert_eq!(edit_gib(20 * GIB), "20");
    }
    #[test]
    fn exact_limits_survive_gib_editing() {
        for b in [
            0,
            1,
            (1 << 20) - 1,
            GIB - 1,
            GIB,
            GIB + 1,
            (3 << 30) + 512,
            u64::MAX - 1,
            u64::MAX,
        ] {
            assert_eq!(parse_gib(&display_gib(b)), Some(b));
        }
        assert_eq!(parse_gib(".5"), Some(GIB / 2));
        assert_eq!(parse_gib("0.0000000004"), Some(0));
        assert_eq!(parse_gib("0.0000000005"), Some(1));
        assert_eq!(display_gib(1), "0.000000000931322574615478515625");
        assert_eq!(display_gib(3 << 29), "1.5");
        for invalid in [
            "",
            "-0.5",
            "0x10",
            "3e19",
            "1.0.2",
            "NaN",
            "17179869184",
            "17179869183.999999999999999999",
        ] {
            assert_eq!(parse_gib(invalid), None, "{invalid}");
        }
    }
}
