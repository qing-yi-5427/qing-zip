//! Jobs share the registry lock when admitted. Compare the actual output roots,
//! not just the directory typed in the dialog. Never trust a UI-provided layout.
use qzip_core::operations::{projected_extraction_location, Request};
use std::path::{Path, PathBuf};

pub(super) enum Slot {
    Listing,
    Extraction {
        source: PathBuf,
        output: PathBuf,
        numbered: bool,
    },
    ExclusiveExtraction,
    Other,
}

// Resolve the existing part even if the user has chosen a new subdirectory.
// An uncertain layout still works alone, with the usual engine path checks.
fn key(path: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(path).ok()?;
    for ancestor in absolute.ancestors() {
        match ancestor.canonicalize() {
            Ok(mut existing) => {
                for part in absolute.strip_prefix(ancestor).ok()?.components() {
                    let std::path::Component::Normal(name) = part else {
                        return None;
                    };
                    let name = name.to_str()?.trim_end_matches([' ', '.']);
                    if name.is_empty() {
                        return None;
                    }
                    existing.push(name);
                }
                return Some(existing.to_str()?.to_uppercase().into());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
    }
    None
}

// Dedicated deep output uses "name (2)", "name (3)", ... if occupied.
// Reserve those siblings too, including a competing task's nested output.
fn covers(root: &Path, numbered: bool, path: &Path) -> bool {
    if path.starts_with(root) {
        return true;
    }
    if !numbered {
        return false;
    }
    let Some(parent) = root.parent() else {
        return false;
    };
    let Some(stem) = root.file_name().and_then(|part| part.to_str()) else {
        return false;
    };
    path.strip_prefix(parent)
        .ok()
        .and_then(|tail| tail.iter().next()?.to_str())
        .and_then(|name| {
            name.strip_prefix(stem)?
                .strip_prefix(" (")?
                .strip_suffix(')')
        })
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (2..10000).contains(&n))
}

impl Slot {
    pub(super) fn for_request(request: &Request) -> Self {
        match request.operation.as_str() {
            "list" => Self::Listing,
            "extract" | "deep-extract" => {
                Self::extraction(request).unwrap_or(Self::ExclusiveExtraction)
            }
            "deep-resume" | "deep-discard" => Self::ExclusiveExtraction,
            _ => Self::Other,
        }
    }

    fn extraction(request: &Request) -> Option<Self> {
        let deep = request.operation == "deep-extract";
        if request.path.is_empty()
            || request.dest.is_empty()
            || (deep && (!request.inputs.is_empty() || !request.deep.as_ref()?.dedicated_output))
        {
            return None;
        }
        let source = key(Path::new(&request.path))?;
        let mut dest = PathBuf::from(&request.dest);
        if deep || request.smart {
            // With a matching top-level wrapper the engine retains it, so the
            // occupied root has the same name even if it didn't add a folder.
            dest.push(projected_extraction_location(&request.path, true, &[], None).ok()?);
        }
        Some(Self::Extraction {
            source,
            output: key(&dest)?,
            numbered: deep,
        })
    }

    fn compatible(&self, other: &Self) -> Result<(), String> {
        match (self, other) {
            (Self::Listing | Self::Other, _) | (_, Self::Listing | Self::Other) => Ok(()),
            (Self::ExclusiveExtraction, _) | (_, Self::ExclusiveExtraction) => {
                Err("此任务需要单独解压，请等当前解压完成。".into())
            }
            (
                Self::Extraction {
                    source,
                    output,
                    numbered,
                },
                Self::Extraction {
                    source: active,
                    output: dest,
                    numbered: deep,
                },
            ) => {
                if source == active {
                    return Err("这个压缩包正在解压。".into());
                }
                if covers(output, *numbered, dest)
                    || covers(dest, *deep, output)
                    || covers(output, *numbered, active)
                    || covers(dest, *deep, source)
                {
                    return Err(
                        "解压路径与运行中的任务重叠，请选择其他输出目录或等当前解压完成。".into(),
                    );
                }
                Ok(())
            }
        }
    }

    pub(super) fn admit<'a>(&self, running: impl Iterator<Item = &'a Self>) -> Result<(), String> {
        let mut total = 1;
        let mut lists = usize::from(matches!(self, Self::Listing));
        let mut extracts = usize::from(matches!(self, Self::Extraction { .. }));
        for slot in running {
            total += 1;
            self.compatible(slot)?;
            match slot {
                Self::Listing => lists += 1,
                Self::Extraction { .. } => extracts += 1,
                _ => (),
            }
        }
        // Keep opening tabs possible even with both extraction slots occupied.
        if total <= 2 || (total == 3 && lists == 1 && extracts == 2) {
            return Ok(());
        }
        Err("已有两个任务运行，请等待完成后重试。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn task(source: &str, dest: &str, numbered: bool) -> Slot {
        Slot::Extraction {
            source: source.into(),
            output: dest.into(),
            numbered,
        }
    }

    #[test]
    fn two_extractions_and_one_listing_in_either_order() {
        let (a, b, c) = (
            task("a.zip", "A", false),
            task("b.zip", "B", false),
            task("c.zip", "C", false),
        );
        assert!(a.admit([&b].into_iter()).is_ok());
        assert!(Slot::Listing.admit([&a, &b].into_iter()).is_ok());
        assert!(a.admit([&Slot::Listing, &b].into_iter()).is_ok());
        assert!(c.admit([&a, &b].into_iter()).is_err());
        assert!(Slot::Other.admit([&a, &b].into_iter()).is_err());
    }

    #[test]
    fn conflicting_destinations_sources_and_recovery_are_exclusive() {
        let a = task("in/source.zip", "out", true);
        for b in [
            task("in/source.zip", "elsewhere", false),
            task("b.zip", "out", false),
            task("b.zip", "out/sub", false),
            task("b.zip", "out (23)/sub", false),
            task("out/b.zip", "other", false),
            task("b.zip", "in", false),
            Slot::ExclusiveExtraction,
        ] {
            assert!(a.compatible(&b).is_err());
            assert!(b.compatible(&a).is_err());
        }
        assert!(a.compatible(&task("b.zip", "output", false)).is_ok());
    }

    #[test]
    fn smart_siblings_reserve_distinct_roots_under_the_same_parent() {
        let dir = tempfile::tempdir().unwrap();
        let plan = |name: &str, smart| {
            Slot::for_request(&Request {
                operation: "extract".into(),
                path: dir.path().join(name).display().to_string(),
                dest: dir.path().display().to_string(),
                smart,
                ..Default::default()
            })
        };
        let a = plan("Alpha.tar.gz", true);
        assert!(a.compatible(&plan("beta.7z.001", true)).is_ok());
        assert!(a.compatible(&plan("alpha.zip", true)).is_err());
        assert!(a.compatible(&plan("beta.zip", false)).is_err());
    }
}
