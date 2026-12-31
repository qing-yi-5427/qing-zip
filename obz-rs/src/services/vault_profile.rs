//! Prevent an isolated process that inherited the signed-in shell's
//! LOCALAPPDATA from even reading the user's password book.
use std::path::{Component, Path};

fn local_siblings(local: &Path, roaming: &Path, temp: &Path) -> bool {
    let Some(profile) = local.parent() else {
        return false;
    };
    // Desktop benchmarks use local/roaming/temp. CLI packaging and unit
    // tests also use LOCALAPPDATA/APPDATA/TEMP. Names are not the boundary.
    if profile.parent().is_none()
        || profile
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("AppData"))
    {
        return false;
    }
    let paths = [local, roaming, temp];
    paths.iter().enumerate().all(|(i, path)| {
        path.is_absolute()
            && path.parent() == Some(profile)
            && path.file_name().is_some()
            && !path.components().any(|c| matches!(c, Component::ParentDir))
            && paths[..i]
                .iter()
                .all(|other| !path.as_os_str().eq_ignore_ascii_case(other.as_os_str()))
    })
}

pub(super) fn check(local: &Path) -> Result<(), String> {
    if std::env::var_os("QING_ZIP_ISOLATED").is_none() {
        return Ok(());
    }
    let roaming = std::env::var_os("APPDATA").unwrap_or_default();
    let temp = std::env::var_os("TEMP").unwrap_or_default();
    if local_siblings(local, Path::new(&roaming), Path::new(&temp)) {
        Ok(())
    } else {
        Err("隔离模式需要独立配置和临时目录，未访问密码本。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::local_siblings;
    use std::path::Path;

    #[test]
    fn supports_bench_and_test_driver_profiles() {
        let root = Path::new(if cfg!(windows) {
            r"C:\fixture\own"
        } else {
            "/fixture/own"
        });
        for (local, roaming, temp) in [
            ("local", "roaming", "temp"),
            ("LOCALAPPDATA", "APPDATA", "TEMP"),
            ("local-data", "other-data", "scratch"),
        ] {
            assert!(local_siblings(
                &root.join(local),
                &root.join(roaming),
                &root.join(temp)
            ));
        }
    }

    #[test]
    fn rejects_inherited_partial_and_relative_profiles() {
        let root = Path::new(if cfg!(windows) {
            r"C:\fixture\own"
        } else {
            "/fixture/own"
        });
        let inherited = root.join("AppData");
        let local = inherited.join("Local");
        let roaming = inherited.join("Roaming");
        let temp = local.join("Temp");
        assert!(!local_siblings(&local, &roaming, &temp));
        assert!(!local_siblings(&local, &roaming, &inherited.join("Temp")));
        assert!(!local_siblings(
            &local,
            &root.join("roaming"),
            &root.join("temp")
        ));
        assert!(!local_siblings(&root.join("local"), &roaming, &temp));
        assert!(!local_siblings(
            &root.join("local"),
            &root.join("LOCAL"),
            &root.join("temp")
        ));
        assert!(!local_siblings(
            Path::new("local"),
            Path::new("roaming"),
            Path::new("temp")
        ));
    }
}
