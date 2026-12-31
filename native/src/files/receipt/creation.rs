//! Compare the worker's response with the creation form as submitted.
//! Never probe the resulting path or traverse a link on the UI thread.
use super::LinkKind;
use qing_model::LocalEntry;
use serde_json::Value;
use std::{path::Path, sync::Arc};

pub(in crate::files) enum Creation {
    Item { pane: usize, directory: bool },
    Link { kind: LinkKind, target: String },
}

#[derive(Clone)]
pub(in crate::files) enum Reveal {
    Item { pane: usize, entry: Arc<LocalEntry> },
    Link(String),
    Published(Arc<super::Published>),
}

impl Reveal {
    pub(in crate::files) fn for_pane(&self, index: usize) -> Option<Self> {
        match self {
            Self::Item { pane, .. } if *pane != index => None,
            Self::Published(_) => None, // Only on explicit request, never on refresh.
            // A link can be created in a different, explicitly chosen folder.
            _ => Some(self.clone()),
        }
    }
}

impl Creation {
    pub(super) fn confirm(&self, folder: &str, name: &str, value: &Value) -> Option<Reveal> {
        let path = value["path"].as_str()?;
        if Path::new(path) != Path::new(folder).join(name) {
            return None;
        }
        match self {
            Self::Item { pane, directory } => {
                if value["name"] != name
                    || value["is_dir"] != *directory
                    || value["linked"] != false
                {
                    return None;
                }
                let revision = value["revision"].as_str().filter(|s| !s.is_empty())?;
                Some(Reveal::Item {
                    pane: *pane,
                    entry: Arc::new(LocalEntry {
                        path: path.to_owned(),
                        name: name.to_owned(),
                        is_dir: *directory,
                        linked: false,
                        size: value["size"].as_u64()?,
                        revision: revision.to_owned(),
                    }),
                })
            }
            Self::Link { kind, target } => {
                let actual = value["target"].as_str()?;
                let returned = serde_json::from_value::<LinkKind>(value["kind"].clone()).ok()?;
                // WSL targets are literal Linux path text, including slashes,
                // case, repeated separators and relative components.
                let confirmed = returned == *kind
                    && if *kind == LinkKind::Wsl {
                        actual == target
                    } else {
                        Path::new(actual) == Path::new(target)
                    };
                confirmed.then(|| Reveal::Link(path.to_owned()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Intent, Outcome, Output, summarize};
    use super::*;
    use serde_json::json;

    fn check(object: Creation, value: Value) -> Result<(), String> {
        let intent = Intent::Created {
            folder: "target".into(),
            name: "创建".into(),
            object,
        };
        match summarize(&intent, "创建链接", Ok(Output::Receipt(value)))? {
            Outcome::Report {
                reveal: Some(reveal),
                warning: false,
                ..
            } => {
                let path = match &reveal {
                    Reveal::Item { entry, .. } => &entry.path,
                    Reveal::Link(path) => path,
                    Reveal::Published(_) => panic!("unexpected transfer receipt"),
                };
                assert_eq!(path, "target/创建");
                Ok(())
            }
            _ => panic!("only an exact receipt should reveal the result"),
        }
    }

    #[test]
    fn local_creation_requires_the_requested_name_type_and_location() {
        for directory in [false, true] {
            let item = || Creation::Item { pane: 1, directory };
            let result = json!({
                "path":"target/创建", "name":"创建", "is_dir":directory,
                "linked":false, "size":0, "revision":"32:0:99"
            });
            check(item(), result.clone()).unwrap();
            for (key, replacement) in [
                ("path", json!("other/创建")),
                ("path", json!("target/sub/创建")),
                ("path", json!("target/other")),
                ("name", json!("other")),
                ("is_dir", json!(!directory)),
                ("linked", json!(true)),
                ("size", json!(null)),
                ("revision", json!("")),
                ("partial", json!(true)),
            ] {
                let mut invalid = result.clone();
                invalid[key] = replacement;
                assert!(check(item(), invalid).is_err(), "{key}");
            }
        }
    }

    #[test]
    fn link_creation_binds_every_kind_to_source_and_destination() {
        for kind in [
            LinkKind::Hard,
            LinkKind::Junction,
            LinkKind::SymbolicDirectory,
            LinkKind::SymbolicFile,
            LinkKind::Wsl,
        ] {
            let link = || Creation::Link {
                kind,
                target: "source/原始".into(),
            };
            let result = json!({"path":"target/创建","target":"source/原始","kind":kind});
            check(link(), result.clone()).unwrap();
            let other = if kind == LinkKind::Hard {
                LinkKind::Wsl
            } else {
                LinkKind::Hard
            };
            for (key, replacement) in [
                ("path", json!("other/创建")),
                ("target", json!("source/其他")),
                ("target", json!(null)),
                ("kind", json!(other)),
                ("kind", json!(null)),
            ] {
                let mut invalid = result.clone();
                invalid[key] = replacement;
                assert!(check(link(), invalid).is_err(), "{kind:?} {key}");
            }
            if kind == LinkKind::Wsl {
                for target in [
                    r"source\原始",
                    "source//原始",
                    "SOURCE/原始",
                    "source/./原始",
                ] {
                    let mut altered = result.clone();
                    altered["target"] = json!(target);
                    assert!(check(link(), altered).is_err());
                }
            }
        }
    }
}
