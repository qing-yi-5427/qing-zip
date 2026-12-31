//! One visible row carries its ordinal among all siblings. PositionInSet
//! is zero-based in AccessKit and converted to one-based on Windows.
use accesskit::{Action, Node};
use qing_model::TreeRow;

#[derive(Clone, Copy)]
pub(super) struct TreeInfo {
    pub focused: bool,
    level: usize,
    position: usize,
    siblings: usize,
    expanded: Option<bool>,
}

impl TreeInfo {
    pub fn new(row: TreeRow<'_>, focused: bool) -> Self {
        Self {
            focused,
            level: row.depth + 1,
            position: row.position,
            siblings: row.siblings,
            expanded: row.has_children.then_some(row.expanded),
        }
    }

    pub fn apply(self, node: &mut Node) {
        node.add_action(Action::Focus);
        node.set_level(self.level);
        node.set_position_in_set(self.position.saturating_sub(1));
        if let Some(expanded) = self.expanded {
            node.set_expanded(expanded);
        }
        // The Windows adapter exposes FullDescription but has no native
        // Level or ExpandCollapse mapping. SizeOfSet comes from a parent
        // container and cannot represent several virtualized sibling sets.
        let state = match self.expanded {
            Some(true) => "，已展开",
            Some(false) => "，已折叠",
            None => "",
        };
        node.set_description(format!(
            "第 {} 级，同级第 {} 项，共 {} 项{state}",
            self.level, self.position, self.siblings,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::Role;

    #[test]
    fn virtual_branch_exposes_logical_position_and_separate_focus() {
        let branch = TreeRow {
            path: "private/name/",
            leaf: "name",
            depth: 1,
            expanded: false,
            has_children: true,
            position: 50000,
            siblings: 50000,
        };
        let info = TreeInfo::new(branch, true);
        assert!(info.focused);
        let mut node = Node::new(Role::TreeItem);
        node.set_selected(false);
        info.apply(&mut node);
        assert_eq!(node.level(), Some(2));
        assert_eq!(node.position_in_set(), Some(49999));
        assert_eq!(node.is_selected(), Some(false));
        assert_eq!(node.is_expanded(), Some(false));
        assert!(node.supports_action(Action::Focus));
        assert_eq!(
            node.description(),
            Some("第 2 级，同级第 50000 项，共 50000 项，已折叠")
        );
    }

    #[test]
    fn a_leaf_is_never_described_as_collapsible() {
        let mut node = Node::new(Role::TreeItem);
        TreeInfo::new(
            TreeRow {
                path: "child/",
                leaf: "child",
                depth: 2,
                expanded: false,
                has_children: false,
                position: 1,
                siblings: 1,
            },
            false,
        )
        .apply(&mut node);
        assert_eq!(node.position_in_set(), Some(0));
        assert_eq!(node.is_expanded(), None);
        assert_eq!(node.description(), Some("第 3 级，同级第 1 项，共 1 项"));
    }
}
