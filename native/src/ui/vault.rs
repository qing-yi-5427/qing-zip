//! Turn public vault metadata into unambiguous picker and confirmation text.
//! Neither display order nor generated suffixes are record identifiers.
use std::collections::HashMap;

pub fn labels<'a>(entries: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let names = entries
        .into_iter()
        .map(|(id, label)| {
            if label.trim().is_empty() {
                super::caption(id)
            } else {
                super::caption(label)
            }
        })
        .collect::<Vec<_>>();
    // Reserve every sanitized name first, including manual labels ending
    // in a number. Only colliding groups receive generated suffixes.
    let mut reserved = HashMap::new();
    for name in &names {
        *reserved.entry(name.as_str()).or_insert(0usize) += 1;
    }
    let mut next = HashMap::new();
    names
        .iter()
        .map(|name| {
            if reserved[name.as_str()] == 1 {
                return name.clone();
            }
            let ordinal = next.entry(name.as_str()).or_insert(0usize);
            loop {
                *ordinal += 1;
                let candidate = format!("{name} · {ordinal}");
                if !reserved.contains_key(candidate.as_str()) {
                    return candidate;
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::labels;

    #[test]
    fn manual_suffixes_are_reserved_even_when_they_follow_duplicates() {
        let entries = [
            ("a", "资料"),
            ("b", "资料"),
            ("c", "资料 · 1"),
            ("d", "资料 · 3"),
        ];
        assert_eq!(
            labels(entries),
            ["资料 · 2", "资料 · 4", "资料 · 1", "资料 · 3"]
        );
        assert_eq!(labels([]), Vec::<String>::new());
    }

    #[test]
    fn blank_legacy_and_sanitized_labels_share_one_namespace() {
        let entries = [
            ("legacy", " "),
            ("b", "legacy"),
            ("c", "标题\n"),
            ("d", "标题�"),
            ("e", "标题� · 1"),
        ];
        assert_eq!(
            labels(entries),
            [
                "legacy · 1",
                "legacy · 2",
                "标题� · 2",
                "标题� · 3",
                "标题� · 1"
            ]
        );
    }
}
