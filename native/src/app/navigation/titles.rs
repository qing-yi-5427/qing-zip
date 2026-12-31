//! Tab labels are display-only. In particular, a nested archive is identified
//! by its public source trail, never by the location of its working copy.
use super::{SharedString, Tab, caption, desktop};
mod labels;

pub(in crate::app) struct Title {
    pub base: SharedString,
    measured: labels::Measured,
    pub label: SharedString,
    detail: Option<SharedString>,
    pub location: SharedString,
}

impl Title {
    pub(super) fn new(name: &str, path: &str, nested: Option<&(u64, String)>) -> Self {
        let base: SharedString = caption(name).into();
        // archive_location uses try_lock and only consults the session map.
        let location = if let Some((id, member)) = nested {
            desktop::nested::archive_location(*id, path)
                .map(|source| caption(&source.display))
                .unwrap_or_else(|_| caption(member))
        } else {
            caption(path)
        };
        Self {
            label: base.clone(),
            measured: Default::default(),
            base,
            detail: None,
            location: location.into(),
        }
    }
}

/// Only re-evaluate affected peers when an archive is added or removed.
/// Switching, scrolling and painting never perform a path comparison.
pub(super) fn update(tabs: &mut [Tab], base: &SharedString) {
    let mut peers = tabs.iter_mut().filter(|t| &t.title.base == base);
    let Some(first) = peers.next() else { return };
    let Some(second) = peers.next() else {
        first.title.label = base.clone();
        if first.title.detail.take().is_some() {
            first.title.measured = Default::default();
        }
        return;
    };
    let peers = [first, second].into_iter().chain(peers).collect::<Vec<_>>();
    let labels = parents(peers.iter().map(|t| (t.id, t.title.location.as_ref())));
    for (tab, detail) in peers.into_iter().zip(labels) {
        if tab
            .title
            .detail
            .as_ref()
            .is_some_and(|d| d.as_ref() == detail.as_str())
        {
            continue;
        }
        tab.title.measured = Default::default();
        tab.title.label = format!("{base}  ·  {detail}").into();
        tab.title.detail = Some(detail.into());
    }
}

// Split display components only. A separator in a literal name or a sanitized
// control character can produce identical trails, so keep a stable tie-breaker.
pub(in crate::app) fn parents<'a>(sources: impl Iterator<Item = (u64, &'a str)>) -> Vec<String> {
    let mut paths = sources
        .enumerate()
        .map(|(index, (id, path))| {
            let parts = path
                .rsplit(" › ")
                .flat_map(|s| s.rsplit(['\\', '/']))
                .filter(|s| !s.is_empty())
                .skip(1)
                .collect::<Vec<_>>();
            (parts, index, id)
        })
        .collect::<Vec<_>>();
    paths.sort_unstable();
    let mut labels = vec![String::new(); paths.len()];
    // The longest shared prefix of these reversed paths is necessarily
    // shared with a sorted neighbor. Don't compare all pairs of tabs.
    for (i, (parts, index, id)) in paths.iter().enumerate() {
        let shared = [i.checked_sub(1), Some(i + 1)]
            .into_iter()
            .flatten()
            .filter_map(|j| paths.get(j))
            .map(|(peer, _, _)| parts.iter().zip(peer).take_while(|(x, y)| x == y).count())
            .max()
            .unwrap_or(0);
        let mut parent = parts
            .iter()
            .take(shared + 1)
            .rev()
            .copied()
            .collect::<Vec<_>>()
            .join("\\");
        if shared == parts.len() {
            if !parent.is_empty() {
                parent.push(' ');
            }
            parent.push_str(&format!("#{id}"));
        }
        labels[*index] = parent;
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::{Title, parents};

    #[test]
    fn shortest_unambiguous_parent_is_chosen_per_tab() {
        let paths = [
            (9, r"C:\甲\资料\a.zip"),
            (2, r"D:\交接\a.zip"),
            (6, r"E:\乙\资料\a.zip"),
            (3, "F:/乙/资料/a.zip"),
        ];
        assert_eq!(
            parents(paths.into_iter()),
            [r"甲\资料", "交接", r"E:\乙\资料", r"F:\乙\资料"]
        );
    }

    #[test]
    fn nested_and_sanitized_sources_still_have_distinct_names() {
        let paths = [
            (1, r"C:\外.zip › 资料/内.zip"),
            (8, r"C:\资料\内.zip"),
            (6, "甲.zip › 内.zip"),
            (5, "甲.zip › 内.zip"),
            (7, "内.zip"),
        ];
        assert_eq!(
            parents(paths.into_iter()),
            [r"外.zip\资料", r"C:\资料", "甲.zip #6", "甲.zip #5", "#7"]
        );
    }

    #[test]
    fn missing_nested_session_does_not_reveal_the_private_path() {
        let member = "资料/内\u{202e}.zip".to_string();
        let title = Title::new(
            "内\u{202e}.zip",
            r"C:\private\copy.zip",
            Some(&(u64::MAX, member)),
        );
        assert_eq!(title.location.as_ref(), "资料/内�.zip");
        assert_eq!(title.label.as_ref(), "内�.zip");
    }
}
