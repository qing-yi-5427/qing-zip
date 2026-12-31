//! A password picker has its own cursor. The archive or pending member
//! underneath it never changes as the user navigates these public labels.
use crate::ui::vault;

pub(super) struct Picker {
    entries: Vec<(String, String)>,
    selected: Option<usize>,
}

impl Picker {
    pub(super) fn new(items: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut entries = items.into_iter().collect::<Vec<_>>();
        let labels = vault::labels(
            entries
                .iter()
                .map(|(id, label)| (id.as_str(), label.as_str())),
        );
        for ((_, name), label) in entries.iter_mut().zip(labels) {
            *name = label;
        }
        Self {
            entries,
            selected: None,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn label(&self, i: usize) -> Option<&str> {
        self.entries.get(i).map(|(_, name)| name.as_str())
    }

    pub(super) fn id(&self, i: usize) -> Option<&str> {
        self.entries.get(i).map(|(id, _)| id.as_str())
    }

    pub(super) fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(super) fn navigate(&mut self, key: &str) -> Option<usize> {
        let i = target(self.selected, self.len(), key)?;
        self.selected = Some(i);
        Some(i)
    }
}

pub(super) fn target(current: Option<usize>, count: usize, key: &str) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let i = current.unwrap_or(0).min(last);
    Some(match key {
        "home" => 0,
        "end" => last,
        "up" if current.is_none() => last,
        "down" if current.is_none() => 0,
        "up" => i.saturating_sub(1),
        "down" => (i + 1).min(last),
        "pageup" => i.saturating_sub(6),
        "pagedown" => i.saturating_add(6).min(last),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picker() -> Picker {
        Picker::new(
            [
                ("legacy", ""),
                ("a", "同名"),
                ("b", "同名"),
                ("c", "同名 · 1"),
            ]
            .map(|(id, name)| (id.to_string(), name.to_string())),
        )
    }

    #[test]
    fn opening_is_not_a_selection_and_generated_names_never_become_ids() {
        let mut p = picker();
        assert_eq!(p.selected(), None);
        assert_eq!(p.navigate("enter"), None);
        assert_eq!(p.selected(), None);
        assert_eq!(p.label(0), Some("legacy"));
        assert_eq!(p.label(1), Some("同名 · 2"));
        assert_eq!(p.label(2), Some("同名 · 3"));
        assert_eq!(p.label(3), Some("同名 · 1"));
        assert_eq!(p.navigate("down"), Some(0));
        assert_eq!(p.navigate("down"), Some(1));
        assert_eq!(p.selected().and_then(|i| p.id(i)), Some("a"));
        assert_eq!(p.id(3), Some("c"));
        assert_eq!(p.id(4), None);
        assert_eq!(picker().selected(), None);
    }

    #[test]
    fn keys_reach_both_edges_without_reusing_a_previous_cursor() {
        let mut p = picker();
        assert_eq!(p.navigate("up"), Some(3));
        assert_eq!(p.navigate("down"), Some(3));
        assert_eq!(p.navigate("home"), Some(0));
        assert_eq!(p.navigate("end"), Some(3));
        assert_eq!(p.navigate("pageup"), Some(0));
        assert_eq!(p.navigate("pagedown"), Some(3));
        assert_eq!(target(Some(2), 24, "pagedown"), Some(8));
        assert_eq!(target(Some(4), 0, "home"), None);
    }
}
