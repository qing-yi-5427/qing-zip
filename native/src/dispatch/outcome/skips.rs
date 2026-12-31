//! A skip receipt can be viewed even when it cannot be retried. Never
//! infer the missing targets or fall back to extracting the full archive.
use serde_json::Value;
use std::path::Path;

pub struct Skipped<'a> {
    pub revision: &'a str,
    pub destination: &'a str,
    members: &'a [Value],
}

impl Skipped<'_> {
    pub fn names(&self) -> Vec<String> {
        self.members
            .iter()
            .map(|s| s.as_str().expect("members validated by skipped").to_owned())
            .collect()
    }
}

pub fn skipped(v: &Value) -> Option<Skipped<'_>> {
    let count = usize::try_from(v["skipped"].as_u64()?).ok()?;
    if count == 0
        || v["cancelled"] == true
        || v["finished"] == false
        || v["output_unconfirmed"] == true
        || v["archive_verified"] == false
    {
        return None;
    }
    let revision = v["archive_revision"].as_str().filter(|r| !r.is_empty())?;
    let destination = v["destination"]
        .as_str()
        .filter(|p| Path::new(p).is_absolute())?;
    let paths = v["skipped_paths"].as_array()?;
    let members = v["skipped_members"].as_array()?;
    if paths.len() != count || members.len() != count {
        return None;
    }
    if !members.iter().zip(paths).all(|(name, path)| {
        name.as_str().is_some_and(|s| !s.is_empty())
            && path.as_str().is_some_and(|s| Path::new(s).is_absolute())
    }) {
        return None;
    }
    Some(Skipped {
        revision,
        destination,
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_retry_needs_the_complete_selection_and_resolved_root() {
        let root = std::env::current_dir().unwrap();
        let valid = json!({
            "skipped":2, "archive_revision":"as-reviewed", "destination":root,
            "skipped_members":["outer/a.txt","outer/b.txt"],
            "skipped_paths":[root.join("a.txt"),root.join("b.txt")],
            "output_directory":root.join("outer")
        });
        let retry = skipped(&valid).unwrap();
        assert_eq!(retry.names(), ["outer/a.txt", "outer/b.txt"]);
        assert_eq!(Path::new(retry.destination), root);
        assert_eq!(retry.revision, "as-reviewed");
        for (key, bad) in [
            ("skipped", json!(1)),
            ("skipped_paths", Value::Null),
            ("skipped_paths", json!(["a"])),
            ("skipped_paths", json!(["a", ""])),
            ("skipped_members", json!(["a"])),
            ("skipped_members", json!(["a", null])),
            ("skipped_members", json!(["", "b"])),
            ("archive_revision", json!("")),
            ("destination", json!("relative")),
            ("output_unconfirmed", json!(true)),
            ("archive_verified", json!(false)),
            ("cancelled", json!(true)),
            ("finished", json!(false)),
        ] {
            let mut v = valid.clone();
            v[key] = bad;
            assert!(skipped(&v).is_none(), "{key}");
        }
    }
}
