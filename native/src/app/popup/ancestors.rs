//! Page the hidden part of a breadcrumb on demand. Repeated folder names
//! stay distinguishable by distance and are resolved against the menu owner.
use super::{Action, Item, Menu, Nav, caption, item, leaf};

const PAGE: usize = 12;

pub(super) fn page(folder: &str, visible: usize, offset: usize) -> Vec<Item> {
    let start = visible.saturating_add(offset);
    let mut ancestors = folder.rmatch_indices('/').skip(start).peekable();
    let mut entries = Vec::new();
    if ancestors.peek().is_none() {
        return entries;
    }
    let more = |offset| Action::Menu(Menu::Ancestors { visible, offset });
    if offset > 0 {
        entries.push(item(
            more(offset.saturating_sub(PAGE)),
            "down",
            "更靠近当前目录",
            "›",
        ));
    }
    for (i, (end, _)) in ancestors.by_ref().take(PAGE).enumerate() {
        let path = &folder[..=end];
        let name = format!("上 {} 级    {}", start + i, caption(leaf(path)));
        entries.push(item(
            Action::Navigate(Nav::Folder(path.to_owned())),
            "folder",
            name,
            "",
        ));
    }
    if ancestors.next().is_some() {
        entries.push(item(more(offset + PAGE), "up", "更靠近根目录", "›").group());
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::{Action, Menu, Nav, PAGE, page};

    #[test]
    fn repeated_labels_resolve_to_the_exact_path_and_skip_visible_crumbs() {
        let folder = "甲/乙/甲/当前/";
        let entries = page(folder, 1, 0);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "上 1 级    甲");
        assert_eq!(entries[2].name, "上 3 级    甲");
        assert_eq!(
            entries[0].action,
            Action::Navigate(Nav::Folder("甲/乙/甲/".into()))
        );
        assert_eq!(
            page(folder, 3, 0)[0].action,
            Action::Navigate(Nav::Folder("甲/".into()))
        );
        assert!(page(folder, 4, 0).is_empty());
        assert!(page("", 1, 0).is_empty());
    }

    #[test]
    fn deep_paths_offer_bounded_pages_in_both_directions() {
        let folder = "a/".repeat(4096);
        let first = page(&folder, 3, 0);
        assert_eq!(first.len(), PAGE + 1);
        assert_eq!(
            first[PAGE].action,
            Action::Menu(Menu::Ancestors {
                visible: 3,
                offset: PAGE
            })
        );
        let second = page(&folder, 3, PAGE);
        assert_eq!(second.len(), PAGE + 2);
        assert_eq!(
            second[0].action,
            Action::Menu(Menu::Ancestors {
                visible: 3,
                offset: 0
            })
        );
        assert_eq!(
            second[1].action,
            Action::Navigate(Nav::Folder("a/".repeat(4096 - 3 - PAGE)))
        );
        let last = page(&folder, 3, 4092);
        assert_eq!(last.len(), 2);
        assert_eq!(last[1].action, Action::Navigate(Nav::Folder("a/".into())));
    }
}
