//! Page changes retain the menu's original target and each parent's own
//! scroll position. A newly displayed level always has a fresh command ID.
use super::{Action, Item, Menu, ScrollArea};

pub(super) struct Levels {
    pub id: u64,
    pub current: Level,
    parents: Vec<Level>,
}

pub(super) struct Level {
    pub entries: Vec<Item>,
    pub cursor: Option<usize>,
    pub scroll: ScrollArea,
}

impl Level {
    fn new(entries: Vec<Item>, child: bool) -> Self {
        let cursor = entries
            .iter()
            .position(|e| e.check == Some(true))
            .or_else(|| child.then_some(0));
        let scroll = ScrollArea::default();
        if let Some(i) = cursor {
            scroll.handle.scroll_to_item(i);
        }
        Self {
            entries,
            cursor,
            scroll,
        }
    }
}

impl Levels {
    pub(super) fn new(id: u64, entries: Vec<Item>) -> Self {
        Self {
            id,
            current: Level::new(entries, false),
            parents: Vec::new(),
        }
    }

    pub(super) fn nested(&self) -> bool {
        !self.parents.is_empty()
    }

    pub(super) fn enter(&mut self, id: u64, index: usize, menu: &Menu, entries: Vec<Item>) {
        // Breadcrumb pages are peers. The two paging commands must never
        // accumulate a history of previous pages while going back and forth.
        let child = !matches!(menu, Menu::Ancestors { .. });
        let mut previous = std::mem::replace(&mut self.current, Level::new(entries, child));
        if child {
            // A pointer or accessibility invocation may not coincide with
            // the keyboard cursor. Remember the branch that was activated.
            previous.cursor = Some(index);
            self.parents.push(previous);
        }
        self.id = id;
    }

    pub(super) fn back(&mut self, id: u64) {
        if let Some(parent) = self.parents.pop() {
            self.id = id;
            self.current = parent;
        }
    }

    pub(super) fn key(&mut self, key: &str) -> Option<Action> {
        match key {
            "tab" => return Some(Action::Hide),
            "escape" | "left" if self.nested() => return Some(Action::MenuBack(self.id)),
            "escape" => return Some(Action::Hide),
            _ => {}
        }
        let page = &mut self.current;
        let n = page.entries.len();
        let i = match key {
            "down" => page.cursor.map_or(0, |i| (i + 1) % n),
            "up" => page.cursor.unwrap_or(0).checked_sub(1).unwrap_or(n - 1),
            "home" => 0,
            "end" => n - 1,
            "enter" | "space" | "right" => {
                let i = page.cursor?;
                if key == "right" && !matches!(page.entries[i].action, Action::Menu(_)) {
                    return None;
                }
                return Some(Action::MenuItem(self.id, i));
            }
            _ => return None,
        };
        page.cursor = Some(i);
        page.scroll.handle.scroll_to_item(i);
        None
    }
}

#[cfg(test)]
mod tests;
