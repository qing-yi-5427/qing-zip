//! UI Automation bridge. GPUI supplies the physical hit rectangles each frame.
//! The platform receives only rendered rows, never an entire archive tree.
use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Rect, Role, Tree, TreeUpdate,
};
use accesskit_windows::{HWND, SubclassingAdapter};
use async_channel::{Receiver, Sender};
use gpui::{prelude::*, *};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, atomic::Ordering};
use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
};

mod archive;
mod controls;
mod tree;
use super::input::menu as text_menu;
pub use controls::SavedFocus;
use tree::TreeInfo;

enum Detail {
    Control(FocusHandle, accesskit::Toggled),
    MenuCheck(bool),
    ListCursor(bool, Option<archive::Description>),
    Progress(u8),
    Tree(TreeInfo),
    Edit(text_menu::Item),
}

fn list_priority(selected: bool, detail: Option<&Detail>) -> u8 {
    match detail {
        Some(Detail::ListCursor(true, _)) => 5,
        Some(Detail::ListCursor(false, _)) => 0,
        _ if selected => 5,
        _ => 0,
    }
}

const ROOT: NodeId = NodeId(0);
struct Handler(Sender<Option<ActionRequest>>, Arc<AtomicBool>);
impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.1.store(true, Ordering::Release);
        let _ = self.0.try_send(None);
        None
    }
}
impl ActionHandler for Handler {
    fn do_action(&mut self, r: ActionRequest) {
        let _ = self.0.try_send(Some(r));
    }
}
#[derive(Clone)]
enum Target<T> {
    Control {
        command: Option<T>,
        focus: Option<FocusHandle>,
    },
    Edit(text_menu::Item),
}
struct Frame<T> {
    entries: Vec<(NodeId, Node)>,
    focus: Option<NodeId>,
    priority: u8,
    commands: HashMap<NodeId, Target<T>>,
    controls: controls::Controls,
    scope: u64,
}
pub struct Accessibility<T> {
    adapter: Rc<RefCell<SubclassingAdapter>>,
    frame: Rc<RefCell<Frame<T>>>,
    active: Arc<AtomicBool>,
}
impl<T: Clone + std::fmt::Debug + 'static> Accessibility<T> {
    pub fn new(hwnd: isize) -> (Self, Receiver<Option<ActionRequest>>) {
        let (tx, rx) = async_channel::bounded(128);
        let active = Arc::new(AtomicBool::new(false));
        let adapter = SubclassingAdapter::new(
            HWND(hwnd as _),
            Handler(tx.clone(), active.clone()),
            Handler(tx, active.clone()),
        );
        (
            Self {
                adapter: Rc::new(RefCell::new(adapter)),
                frame: Rc::new(RefCell::new(Frame {
                    entries: vec![],
                    focus: None,
                    priority: 0,
                    commands: HashMap::new(),
                    controls: controls::Controls::default(),
                    scope: 0,
                })),
                active,
            },
            rx,
        )
    }
    pub fn begin(&self) {
        self.scope(0);
    }
    pub fn current_scope(&self) -> u64 {
        self.frame.borrow().scope
    }
    pub fn scope(&self, scope: u64) {
        let mut f = self.frame.borrow_mut();
        f.entries.clear();
        f.commands.clear();
        f.focus = None;
        f.priority = 0;
        f.scope = scope;
    }
    pub fn command(&self, event: &ActionRequest, w: &mut Window, cx: &mut App) -> Option<T> {
        if !matches!(
            event.action,
            accesskit::Action::Click | accesskit::Action::Focus
        ) {
            return None;
        }
        let target = self.frame.borrow().commands.get(&event.target)?.clone();
        match target {
            Target::Edit(item) => {
                if event.action == accesskit::Action::Click {
                    text_menu::invoke(item, w, cx);
                }
                None
            }
            Target::Control { command, focus } => {
                if event.action == accesskit::Action::Focus
                    && let Some(handle) = focus
                {
                    w.focus(&handle);
                    return None;
                }
                command
            }
        }
    }
    /// Expose headings, static content and live status without inventing
    /// actionable commands. Callers pass public labels, never field contents.
    pub fn text(&self, label: String, role: Role) -> impl IntoElement + use<T> {
        self.text_in(self.current_scope(), label, role)
    }
    /// Uniform list rows are built during layout, after a menu may have taken
    /// over the current scope. Bind these labels to the owner of the list.
    pub fn text_in(&self, scope: u64, label: String, role: Role) -> impl IntoElement + use<T> {
        self.node(scope, label, None, false, role, None)
    }
    pub fn progress(&self, label: String, amount: Option<u8>) -> impl IntoElement + use<T> {
        self.node(
            self.current_scope(),
            label,
            None,
            false,
            Role::ProgressIndicator,
            amount.map(Detail::Progress),
        )
    }
    /// Still discoverable via UI Automation, without an invokable action.
    pub fn disabled_button(&self, label: String) -> impl IntoElement + use<T> {
        self.node(self.current_scope(), label, None, false, Role::Button, None)
    }
    pub fn target(&self, label: String, command: T, selected: bool) -> impl IntoElement + use<T> {
        self.target_as(label, command, selected, Role::Button)
    }
    /// A cursor can move over a menu without changing the active option.
    /// Only checkable commands expose a Toggle pattern, even when unchecked.
    pub fn menu_item(
        &self,
        label: String,
        command: T,
        focused: bool,
        check: Option<bool>,
    ) -> impl IntoElement + use<T> {
        self.node(
            self.current_scope(),
            label,
            Some(command),
            focused,
            Role::MenuItem,
            check.map(Detail::MenuCheck),
        )
    }
    pub fn target_as(
        &self,
        label: String,
        command: T,
        selected: bool,
        role: Role,
    ) -> impl IntoElement + use<T> {
        let scope = self.frame.borrow().scope;
        self.target_in(scope, label, command, selected, role)
    }
    /// For an item constructed by a deferred list, retain the scope at
    /// declaration time so rows behind a modal cannot become actionable.
    pub fn target_in(
        &self,
        scope: u64,
        label: String,
        command: T,
        selected: bool,
        role: Role,
    ) -> impl IntoElement + use<T> {
        self.node(scope, label, Some(command), selected, role, None)
    }
    /// Virtual rows may remain selected in both panes. Only a row under
    /// the active keyboard cursor can own focus, even if it is unselected.
    /// While a pane is loading, pass no command to disable both actions.
    pub fn list_item(
        &self,
        label: String,
        command: Option<T>,
        selected: bool,
        focused: bool,
    ) -> impl IntoElement + use<T> {
        self.list_item_in(0, label, command, selected, focused)
    }
    /// Virtual rows in a dialog must keep the scope of the form that
    /// declared the list, even if a different form is active during layout.
    pub fn list_item_in(
        &self,
        scope: u64,
        label: String,
        command: Option<T>,
        selected: bool,
        focused: bool,
    ) -> impl IntoElement + use<T> {
        self.node(
            scope,
            label,
            command,
            selected,
            Role::ListBoxOption,
            Some(Detail::ListCursor(focused, None)),
        )
    }
    /// Keep the public name and Target stable. Screen readers can request
    /// position and file sizes without adding a node for each visible column.
    pub fn archive_item(
        &self,
        command: Option<T>,
        row: qing_model::Row<'_>,
        index: usize,
        total: usize,
        selected: bool,
        focused: bool,
    ) -> impl IntoElement + use<T> {
        let description = self
            .active
            .load(Ordering::Acquire)
            .then(|| archive::Description::new(row, index, total));
        self.node(
            0,
            super::caption(row.name),
            command,
            selected,
            Role::ListBoxOption,
            Some(Detail::ListCursor(focused, description)),
        )
    }

    /// A tree cursor can move independently from the open directory.
    /// These rows are virtualized in the workspace, never part of a modal.
    pub fn tree_item(
        &self,
        label: String,
        command: T,
        row: qing_model::TreeRow<'_>,
        selected: bool,
        focused: bool,
    ) -> impl IntoElement + use<T> {
        self.node(
            0,
            label,
            Some(command),
            selected,
            Role::TreeItem,
            Some(Detail::Tree(TreeInfo::new(row, focused))),
        )
    }
    fn node(
        &self,
        scope: u64,
        label: String,
        command: Option<T>,
        selected: bool,
        role: Role,
        detail: Option<Detail>,
    ) -> impl IntoElement + use<T> {
        let reveal = match &detail {
            Some(Detail::Control(focus, _)) => self.frame.borrow().controls.reveal(Some(focus)),
            _ if selected
                && matches!(
                    role,
                    Role::TextInput | Role::MultilineTextInput | Role::PasswordInput
                ) =>
            {
                self.frame.borrow().controls.reveal(None)
            }
            _ => None,
        };
        let frame = self.frame.clone();
        let active = self.active.clone();
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                // Keyboard navigation works even without a UI Automation client.
                if let Some(scroll) = reveal && scope == frame.borrow().scope {
                    controls::reveal(&scroll, b, w);
                }
                if !active.load(Ordering::Acquire) {
                    return;
                }
                let mut f = frame.borrow_mut();
                if scope != f.scope || b.size.width <= px(0.) || b.size.height <= px(0.) {
                    return;
                }
                let mut hash = DefaultHasher::new();
                (scope, role, &label, format!("{command:?}")).hash(&mut hash);
                // Header and footer may both offer the same close action.
                // Every rendered control needs its own hit target and bounds.
                let mut id = NodeId(hash.finish().max(1));
                while f.commands.contains_key(&id) {
                    1u8.hash(&mut hash);
                    id = NodeId(hash.finish().max(1));
                }
                let mut node = Node::new(role);
                // UIA derives a static text node's Name from its value.
                // For all interactive controls only publish the public name,
                // never the contents of a password or edit field.
                if role == Role::Label {
                    node.set_value(label);
                } else {
                    node.set_label(label);
                }
                if let Some(Detail::ListCursor(_, Some(info))) = &detail {
                    info.apply(&mut node);
                }
                if let Some(Detail::Tree(tree)) = &detail {
                    tree.apply(&mut node);
                }
                if let Some(Detail::Progress(percent)) = &detail {
                    node.set_min_numeric_value(0.);
                    node.set_max_numeric_value(100.);
                    node.set_numeric_value(f64::from((*percent).min(100)));
                }
                if command.is_some() || matches!(&detail, Some(Detail::Edit(_))) {
                    node.add_action(accesskit::Action::Click);
                    if matches!(&detail, Some(Detail::ListCursor(_, _))) {
                        node.add_action(accesskit::Action::Focus);
                    }
                } else if matches!(role, Role::Button | Role::ListBoxOption | Role::MenuItem) {
                    node.set_disabled();
                }
                if role == Role::Alert {
                    node.set_live(accesskit::Live::Assertive);
                } else if role == Role::Status {
                    node.set_live(accesskit::Live::Polite);
                }
                if matches!(role, Role::ListBoxOption | Role::Tab | Role::TreeItem) {
                    node.set_selected(selected);
                }
                if matches!(
                    role,
                    Role::TextInput | Role::MultilineTextInput | Role::PasswordInput
                ) {
                    node.add_action(accesskit::Action::Focus);
                }
                if role == Role::DisclosureTriangle {
                    node.set_expanded(selected);
                }
                if role == Role::CheckBox {
                    node.set_toggled(match &detail {
                        Some(Detail::Control(_, state)) => *state,
                        _ => selected.into(),
                    });
                } else if let Some(Detail::MenuCheck(checked)) = &detail {
                    node.set_toggled((*checked).into());
                }
                let focus = if let Some(Detail::Control(handle, _)) = &detail {
                    node.add_action(accesskit::Action::Focus);
                    Some(handle.clone())
                } else {
                    None
                };
                let priority = match (role, selected) {
                    _ if focus.as_ref().is_some_and(|handle| handle.is_focused(w)) => 8,
                    (Role::TextInput | Role::MultilineTextInput | Role::PasswordInput, true) => 7,
                    (Role::MenuItem, true) => 6,
                    (Role::TreeItem, _) if matches!(&detail, Some(Detail::Tree(t)) if t.focused) => {
                        6
                    }
                    (Role::ListBoxOption, _) => list_priority(selected, detail.as_ref()),
                    (Role::Tab, true) => 3,
                    (Role::Button, true) => 2,
                    _ => 0,
                };
                if priority > f.priority {
                    f.focus = Some(id);
                    f.priority = priority;
                }
                let scale = w.scale_factor() as f64;
                let x = |v: Pixels| f32::from(v) as f64 * scale;
                node.set_bounds(Rect {
                    x0: x(b.left()),
                    y0: x(b.top()),
                    x1: x(b.right()),
                    y1: x(b.bottom()),
                });
                f.entries.push((id, node));
                let target = match &detail {
                    Some(Detail::Edit(item)) => Target::Edit(*item),
                    _ => Target::Control { command, focus },
                };
                f.commands.insert(id, target);
            },
        )
        .absolute()
        .inset_0()
    }
    pub(super) fn edit_item(
        &self,
        label: &str,
        item: Option<text_menu::Item>,
        selected: bool,
    ) -> impl IntoElement + use<T> {
        self.node(
            self.current_scope(),
            label.into(),
            None,
            selected,
            Role::MenuItem,
            item.map(Detail::Edit),
        )
    }

    pub fn finish(&self, w: &Window, cx: &mut App) -> AnyElement {
        let Some(overlay) = text_menu::overlay(self, w, cx) else {
            return self.publish().into_any_element();
        };
        div()
            .absolute()
            .inset_0()
            .child(overlay)
            .child(self.publish())
            .into_any_element()
    }

    fn publish(&self) -> impl IntoElement + use<T> {
        let frame = self.frame.clone();
        let adapter = self.adapter.clone();
        canvas(
            |_, _, _| (),
            move |_, _, _, _| {
                frame.borrow_mut().controls.finish();
                let events = adapter.borrow_mut().update_if_active(|| {
                    let mut f = frame.borrow_mut();
                    let mut root = Node::new(Role::Window);
                    root.set_label("qing-zip");
                    root.set_children(f.entries.iter().map(|e| e.0).collect::<Vec<_>>());
                    let mut nodes = std::mem::take(&mut f.entries);
                    nodes.push((ROOT, root));
                    TreeUpdate {
                        nodes,
                        tree: Some(Tree::new(ROOT)),
                        focus: f.focus.unwrap_or(ROOT),
                    }
                });
                if let Some(events) = events {
                    events.raise();
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::{Detail, list_priority};

    #[test]
    fn stream_focus_uses_the_cursor_even_when_other_rows_are_selected() {
        for selected in [false, true] {
            assert_eq!(
                list_priority(selected, Some(&Detail::ListCursor(true, None))),
                5
            );
            assert_eq!(
                list_priority(selected, Some(&Detail::ListCursor(false, None))),
                0
            );
        }
        assert_eq!(list_priority(false, None), 0);
        assert_eq!(list_priority(true, None), 5);
    }
}
