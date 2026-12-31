//! Exact duplicates can be removed immediately. A case-folded string can
//! group several different Windows names, so use it only to narrow the
//! background checks to ambiguous inputs.
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

pub(in crate::app::forms) enum Additions {
    Ready(Vec<String>),
    Review(Review),
}

pub(in crate::app::forms) struct Review {
    existing: Vec<String>,
    files: Vec<String>,
    verify: Vec<bool>,
}

fn bucket(name: &str) -> String {
    name.trim_end_matches(['/', '\\'])
        .replace('/', "\\")
        .to_lowercase()
        .to_uppercase()
}

pub(in crate::app::forms) fn prepare(existing: &[String], files: Vec<String>) -> Additions {
    if existing.is_empty() && files.len() == 1 && !files[0].is_empty() {
        return Additions::Ready(files);
    }
    // Borrow all original strings during indexing. Move the chosen names
    // rather than cloning every existing path on each append.
    let mut seen: HashSet<&Path> = existing.iter().map(Path::new).collect();
    let fresh: Vec<_> = files
        .iter()
        .map(|s| !s.is_empty() && seen.insert(Path::new(s)))
        .collect();
    drop(seen);
    let files: Vec<_> = files
        .into_iter()
        .zip(fresh)
        .filter_map(|(path, fresh)| fresh.then_some(path))
        .collect();
    if files.is_empty() {
        return Additions::Ready(files);
    }
    let mut verify = vec![false; files.len()];
    let mut index = HashMap::with_capacity(files.len());
    for (i, name) in files.iter().enumerate() {
        if let Some(previous) = index.insert(bucket(name), i) {
            verify[previous] = true;
            verify[i] = true;
        }
    }
    let mut prior = vec![];
    for name in existing {
        if let Some(&i) = index.get(&bucket(name)) {
            prior.push(name.clone());
            verify[i] = true;
        }
    }
    if verify.contains(&true) {
        Additions::Review(Review {
            existing: prior,
            files,
            verify,
        })
    } else {
        Additions::Ready(files)
    }
}

impl Review {
    pub(in crate::app::forms) fn resolve(
        self,
        mut canonical: impl FnMut(&Path) -> Result<String, String>,
    ) -> Result<Vec<String>, String> {
        // Keep the user's original paths for the engine and for display.
        // Compare only verified filesystem spellings. No partial append if
        // one of the candidates is inaccessible or changes during review.
        let mut seen = HashSet::new();
        for name in self.existing {
            seen.insert(PathBuf::from(canonical(Path::new(&name))?));
        }
        let mut additions = Vec::with_capacity(self.files.len());
        for (name, needed) in self.files.into_iter().zip(self.verify) {
            if !needed || seen.insert(PathBuf::from(canonical(Path::new(&name))?)) {
                additions.push(name);
            }
        }
        Ok(additions)
    }
}

#[cfg(test)]
mod tests {
    use super::{Additions, prepare};

    #[test]
    fn exact_paths_and_unrelated_sources_do_not_require_io() {
        let old = [r"G:\项目\手册.txt".to_owned()];
        let files = ["g:/项目/手册.txt", r"G:\项目\图像", "g:/项目/图像/", ""].map(String::from);
        let Additions::Ready(new) = prepare(&old, files.into()) else {
            panic!("Unnecessary source check")
        };
        assert_eq!(new, [r"G:\项目\图像"]);
    }

    #[test]
    fn only_verified_aliases_are_omitted_and_the_first_spelling_stays() {
        let old = [r"G:\项目\Book.zip".into(), r"G:\项目\Other.txt".into()];
        let files = [
            "g:/项目/book.zip",
            r"G:\项目\手册",
            r"G:\项目\NEXT.txt",
            "g:/项目/Next.TXT",
            "G:\\项目\\İ.txt",
            "G:\\项目\\i\u{307}.txt",
        ]
        .map(String::from);
        let Additions::Review(review) = prepare(&old, files.clone().into()) else {
            panic!("Unresolved source aliases")
        };
        let mut calls = 0;
        let added = review
            .resolve(|p| {
                calls += 1;
                let path = p.to_str().unwrap();
                assert_ne!(path, old[1]);
                assert_ne!(path, files[1]);
                Ok(match path {
                    "g:/项目/book.zip" => old[0].clone(),
                    "g:/项目/Next.TXT" => files[2].clone(),
                    _ => path.to_owned(),
                })
            })
            .unwrap();
        assert_eq!(calls, 6);
        assert_eq!(
            added,
            [&files[1], &files[2], &files[4], &files[5]].map(String::as_str)
        );
    }

    #[test]
    fn separate_case_sensitive_names_survive_and_lookup_failure_appends_nothing() {
        let old = [r"G:\项目\Book.zip".into()];
        let files = [r"G:\其他.txt".to_owned(), r"G:\项目\book.zip".to_owned()];
        let resolve = || {
            let Additions::Review(review) = prepare(&old, files.clone().into()) else {
                panic!("Expected source review")
            };
            review
        };
        assert_eq!(
            resolve()
                .resolve(|p| Ok(p.to_str().unwrap().into()))
                .unwrap(),
            files
        );
        assert!(resolve().resolve(|_| Err("不可用".into())).is_err());
    }
}
