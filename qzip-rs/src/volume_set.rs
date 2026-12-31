//! Explain split archive failures when a volume is missing or a later one was opened.
//!
//! The engines only report "Unexpected end of archive" or "Cannot open the file
//! as archive" for a set like `photos.zip.001` .. `.004` with `.002` absent.
//! Name the missing volume instead, from the sibling file names alone.

use std::path::Path;

/// Volume naming schemes: `name.001`, `name.part1.rar`, `name.z01` (+ `name.zip`).
fn parse(file: &str) -> Option<(String, String, usize, usize)> {
    let lower = file.to_ascii_lowercase();
    if let Some((stem, digits)) = lower.rsplit_once('.') {
        if digits.len() >= 3 && digits.bytes().all(|b| b.is_ascii_digit()) {
            return Some((file[..stem.len() + 1].to_owned(), String::new(), digits.parse().ok()?, digits.len()));
        }
        if digits.len() >= 3 && digits.starts_with('z') && digits[1..].bytes().all(|b| b.is_ascii_digit()) {
            return Some((file[..stem.len() + 1].to_owned() + "z", String::new(), digits[1..].parse().ok()?, 2));
        }
    }
    let rar = lower.strip_suffix(".rar")?;
    let at = rar.rfind(".part")?;
    let digits = &rar[at + 5..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((file[..at + 5].to_owned(), file[rar.len()..].to_owned(), digits.parse().ok()?, digits.len()))
}

fn name(prefix: &str, suffix: &str, number: usize, width: usize) -> String {
    format!("{prefix}{number:0width$}{suffix}")
}

fn rar_problem(path: &Path, reported_missing: bool) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "rar" && !(ext.len() == 3 && (ext.starts_with('r')
        || (matches!(ext.as_bytes()[0], b's'..=b'z') && path.with_extension("rar").is_file()))) {
        return None;
    }
    crate::rar_family::Family::discover(path)?.problem(reported_missing)
}

/// A missing or truncated volume for the set that `path` belongs to, if any.
pub fn problem(path: &str) -> Option<String> {
    let path = Path::new(path);
    let file = path.file_name()?.to_str()?;
    if let Some(problem) = rar_problem(path, false) { return Some(problem); }
    let terminal = path.extension()?.eq_ignore_ascii_case("zip");
    let (prefix, suffix, current, width) = if terminal {
        (format!("{}.z", path.file_stem()?.to_str()?), String::new(), 0, 2)
    } else {
        parse(file)?
    };
    let zip_disks = prefix.to_ascii_lowercase().ends_with(".z");
    let width = if width > current.to_string().len() || terminal {
        width
    } else if zip_disks {
        2
    } else if suffix.is_empty() {
        3
    } else {
        1
    };
    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut present = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(parent).ok()?.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let Some(other) = entry.file_name().to_str().map(str::to_owned) else { continue };
        if let Some((p, s, number, digits)) = parse(&other) {
            if number > 0 && digits == width.max(number.to_string().len())
                && p.eq_ignore_ascii_case(&prefix) && s.eq_ignore_ascii_case(&suffix)
            {
                present.insert(number);
            }
        }
    }
    let last = *present.last()?;
    if terminal && crate::engine_stream::open_source_leaf(path).ok().is_some_and(|mut file| {
        crate::engine::zip_volume_view::single_disk_record(&mut file).is_ok_and(|record| record.is_some())
    }) {
        return None;
    }
    // Keep the diagnostic bounded even for very sparse numerical suffixes.
    // WinZip-style sets end with name.zip after name.z01 .. name.zNN.
    let mut gaps = (1..last).filter(|n| !present.contains(n))
        .map(|gap| name(&prefix, &suffix, gap, width));
    let mut names = gaps.by_ref().take(8).collect::<Vec<_>>();
    if gaps.next().is_some() {
        names.push("…".into());
    } else if zip_disks && !terminal {
        let final_name = format!("{}zip", &prefix[..prefix.len() - 1]);
        if !parent.join(&final_name).is_file() { names.push(final_name); }
    }
    if !names.is_empty() { return Some(format!("missing archive volume: {}", names.join("、"))); }
    if zip_disks { return None; }
    // Raw numbered chunks have no individual volume ID. Keep the selected
    // file, and only suggest the first one after an open failure. Missing
    // first or interior parts have already been identified above.
    let numbered_archive = path.file_stem().and_then(|stem| Path::new(stem).extension())
        .is_some_and(|ext| ["zip", "7z", "tar", "gz", "gzip", "tgz", "xz", "txz", "bz2",
            "bzip2", "tbz", "tbz2", "zst", "zstd", "tzst"].iter().any(|known| ext.eq_ignore_ascii_case(known)));
    if numbered_archive && suffix.is_empty() && current > 1 && present.contains(&current) {
        return Some(format!("open the first archive volume: {}", name(&prefix, &suffix, 1, width)));
    }
    Some(format!("archive volumes may be incomplete after: {}", name(&prefix, &suffix, last, width)))
}

/// Replace an engine failure on a split archive with the volume problem, when
/// the failure is what a missing or short volume produces.
pub fn explain(path: &str, error: String) -> String {
    // What a short or absent volume produces; listing failures also echo the
    // first volume's records ("Volume Index").
    if matches!(error.as_str(), "RAR archive is missing a required volume" | "missing archive volume")
        || (error.starts_with("archive engine failed") && error.lines().any(|line| {
            let line = line.trim().strip_prefix("ERROR = ").unwrap_or(line.trim());
            line.starts_with("Missing volume : ") || line.starts_with("Missing volume: ")
        })) {
        return rar_problem(Path::new(path), true).or_else(|| problem(path)).unwrap_or(error);
    }
    let truncated = matches!(error.as_str(), "missing final ZIP volume" | "ZIP volume is outside the contiguous family")
        || ["Unexpected end of archive", "Cannot open the file as", "Can't open as archive", "Headers Error"]
        .iter().any(|marker| error.contains(marker))
        || (error.starts_with("archive engine failed") && error.contains("Volume Index"));
    let damaged = truncated || ["CRC Failed", "Data Error"].iter().any(|marker| error.contains(marker));
    if !damaged { return error; }
    match problem(path) {
        // A gap in the numbering explains any damage report.
        Some(problem) if problem.starts_with("missing") => problem,
        // Without a gap, report a first-volume hint or possible truncation only on an open/truncation error.
        Some(problem) if truncated => problem,
        _ => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_numbered_archives_name_the_first_volume_on_open_failure() {
        let dir = tempfile::tempdir().unwrap();
        for stem in ["假期.ZIP", "backup.7z", "a.tar", "a.tar.gz", "report.txt.xz", "report.txt.bz2", "a.tar.zst"] {
            let first = format!("{stem}.001");
            let path = dir.path().join(format!("{stem}.002"));
            std::fs::write(&path, b"chunk").unwrap();
            let selected = path.to_str().unwrap();
            let failure = "Cannot open the file as archive";
            assert_eq!(explain(selected, failure.into()), format!("missing archive volume: {first}"));
            std::fs::write(dir.path().join(&first), b"first chunk").unwrap();
            assert_eq!(explain(selected, failure.into()), format!("open the first archive volume: {first}"));
            for other in ["CRC Failed", "incorrect password or damaged encrypted archive", "operation cancelled"] {
                assert_eq!(explain(selected, other.into()), other);
            }
            std::fs::write(dir.path().join(format!("{stem}.004")), b"chunk").unwrap();
            assert_eq!(explain(selected, failure.into()), format!("missing archive volume: {stem}.003"));
        }
    }

    #[test]
    fn lists_multiple_numbered_and_zip_disk_gaps_without_guessing() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["set.7z.001", "set.7z.004", "old.z01", "old.z04"] {
            std::fs::write(dir.path().join(file), b"chunk").unwrap();
        }
        let message = |name| problem(dir.path().join(name).to_str().unwrap()).unwrap();
        assert_eq!(message("set.7z.001"), "missing archive volume: set.7z.002、set.7z.003");
        assert_eq!(message("old.z01"), "missing archive volume: old.z02、old.z03、old.zip");
    }

    #[test]
    fn names_missing_middle_and_possibly_missing_last_volumes() {
        let dir = tempfile::tempdir().unwrap();
        let touch = |name: &str| std::fs::write(dir.path().join(name), b"x").unwrap();
        let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        for name in ["v.zip.001", "v.zip.003", "v.zip.004"] { touch(name); }
        assert_eq!(problem(&path("v.zip.001")).unwrap(), "missing archive volume: v.zip.002");
        for name in ["s.7z.001", "s.7z.002"] { touch(name); }
        assert_eq!(problem(&path("s.7z.001")).unwrap(), "archive volumes may be incomplete after: s.7z.002");
        for name in ["r.part1.rar", "r.part3.rar"] { touch(name); }
        assert_eq!(problem(&path("r.part1.rar")).unwrap(), "missing archive volume: r.part2.rar");
        for name in ["w.z01", "w.z02"] { touch(name); }
        assert_eq!(problem(&path("w.z01")).unwrap(), "missing archive volume: w.zip");
        assert_eq!(explain(&path("w.z01"), "missing final ZIP volume".into()), "missing archive volume: w.zip");
        for name in ["x.zip", "x.z01", "x.z03"] { touch(name); }
        std::fs::create_dir(path("x.z02")).unwrap();
        assert_eq!(explain(&path("x.zip"), "Cannot open the file as archive".into()), "missing archive volume: x.z02");
        touch("plain.zip");
        assert!(problem(&path("plain.zip")).is_none());
        let engine = "archive engine failed (2): ERRORS:\nUnexpected end of archive".to_string();
        assert_eq!(explain(&path("v.zip.001"), engine.clone()), "missing archive volume: v.zip.002");
        assert_eq!(explain(&path("plain.zip"), engine.clone()), engine);
        // Plain corruption of a complete-looking set is not blamed on volumes.
        assert_eq!(explain(&path("s.7z.001"), "archive CRC verification failed: CRC Failed".into()), "archive CRC verification failed: CRC Failed");
        assert_eq!(explain(&path("v.zip.001"), "ERROR: CRC Failed : a".into()), "missing archive volume: v.zip.002");
        assert_eq!(explain(&path("v.zip.001"), "incorrect password or damaged encrypted archive".into()),
            "incorrect password or damaged encrypted archive");
    }
}
