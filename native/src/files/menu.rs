use super::*;
use transfer::conflict_label;

#[derive(Debug, Clone, Copy)]
pub(super) enum Menu {
    Pane(usize),
    Row(usize, usize),
    History(usize),
    Create(usize),
    Conflict,
}

struct Entry {
    action: Action,
    name: String,
    icon: &'static str,
    key: &'static str,
    checked: bool,
}

pub(super) struct Popup {
    entries: Vec<Entry>,
    cursor: usize,
    anchor: Point<Pixels>,
    scroll: ScrollHandle,
}

impl Files {
    fn menu_entries(&self, menu: Menu) -> Vec<Entry> {
        let mut result = vec![];
        let mut push = |action, name: &str, icon, key, checked| {
            result.push(Entry {
                action,
                name: name.to_owned(),
                icon,
                key,
                checked,
            })
        };
        let i = match menu {
            Menu::Conflict => {
                for policy in ["error", "skip", "rename", "overwrite"] {
                    push(
                        Action::Conflict(policy),
                        conflict_label(policy),
                        "",
                        "",
                        self.overwrite == policy,
                    );
                }
                return result;
            }
            Menu::Pane(i) | Menu::Row(i, _) | Menu::Create(i) | Menu::History(i) => i,
        };
        let pane = &self.panes[i];
        let place = pane.location.as_ref();
        let mut item = |cmd, name: &str, symbol, key, checked| {
            push(Action::Pane(i, cmd), name, symbol, key, checked)
        };
        match menu {
            Menu::History(_) => {
                if let Some(place) = place {
                    let current = both!(place,b=>b.history_index());
                    both!(place,b=>for (n,path) in b.history().enumerate() {
                        let path=if path.is_empty(){if place.local().is_some(){"此电脑"}else{"压缩包根目录"}}else{path};
                        item(PaneCmd::History(n),&caption(path),"folder","",n==current);
                    });
                }
            }
            Menu::Row(_, n) => {
                let Some(row) = place.and_then(|p| p.item(n)) else {
                    return vec![];
                };
                let local = place.and_then(Place::local).is_some();
                if row.linked {
                    item(PaneCmd::Inspect(n), "查看或编辑链接", "edit", "", false);
                    return result;
                }
                if row.directory {
                    item(PaneCmd::Activate(n), "打开文件夹", "folder", "Enter", false);
                } else if local {
                    item(
                        PaneCmd::OpenArchive(n),
                        "作为压缩包打开",
                        "archive",
                        "",
                        false,
                    );
                }
                if !local && place.is_some_and(|p| !p.query().is_empty()) {
                    item(PaneCmd::Locate(n), "定位到所在文件夹", "search", "", false);
                }
                if place.and_then(Place::single_local).is_some() {
                    item(PaneCmd::CreateLink, "创建链接…", "plus", "", false);
                    item(PaneCmd::Streams, "附加数据流…", "list", "", false);
                }
                push(Action::Transfer(false), "复制到另一侧", "copy", "F5", false);
                if local {
                    push(
                        Action::Transfer(true),
                        "移动到另一侧",
                        "forward",
                        "F6",
                        false,
                    );
                }
            }
            Menu::Create(_) => {
                item(PaneCmd::New(true), "新建文件夹", "folder", "F7", false);
                item(PaneCmd::New(false), "新建文件", "file", "", false);
            }
            Menu::Pane(_) => {
                item(PaneCmd::ChooseFolder, "选择文件夹…", "open", "", false);
                item(
                    PaneCmd::ChooseArchive,
                    "打开压缩包…",
                    "archive",
                    "Ctrl+O",
                    false,
                );
                if self.initial.is_some() {
                    item(PaneCmd::Initial, "工作台的压缩包", "create", "", false);
                }
                if place.and_then(Place::archive).is_some() {
                    item(PaneCmd::Credentials, "密码与文件名编码…", "key", "", false);
                    item(PaneCmd::Local, "回到本地文件夹", "back", "", false);
                }
                item(PaneCmd::Root, "此电脑", "display", "", false);
                if let Some(place) = place {
                    if place.local().is_some() {
                        if let Some(page) = pane.focused_more() {
                            let label = if matches!(page, PaneCmd::TreeMore(_, _)) {
                                "继续加载子目录"
                            } else {
                                "继续加载"
                            };
                            item(page, label, "down", "Ctrl+PageDown", false);
                        }
                        item(
                            PaneCmd::AutoRefresh,
                            "自动刷新",
                            "refresh",
                            "",
                            pane.auto_refresh,
                        );
                        if !place.path().is_empty() {
                            item(PaneCmd::New(true), "新建文件夹", "folder", "F7", false);
                            item(PaneCmd::New(false), "新建文件", "file", "", false);
                        }
                    }
                    if place.single_local().is_some() {
                        item(PaneCmd::CreateLink, "创建链接…", "plus", "", false);
                        item(PaneCmd::Streams, "附加数据流…", "list", "", false);
                    }
                    item(PaneCmd::Tree, "目录树", "side", "", pane.tree_visible);
                    item(PaneCmd::Invert, "反选", "check", "Ctrl+I", false);
                    push(
                        Action::Menu(Menu::History(i)),
                        "历史位置",
                        "history",
                        "›",
                        false,
                    );
                }
                // Tab switches panes. Offer the receipt actions in the keyboard
                // menu as well, without moving focus when a transfer completes.
                if self.notice.is_some() {
                    push(Action::Details, "操作详情", "info", "", false);
                    if let Some((id, _)) = self.output_here() {
                        push(Action::LocateOutput(id), "定位结果", "search", "", false);
                    }
                }
            }
            Menu::Conflict => unreachable!(),
        }
        result
    }

    pub(super) fn popup(
        &mut self,
        menu: Menu,
        point: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() || self.form.is_some() {
            return;
        }
        if let Menu::Pane(i) | Menu::Row(i, _) | Menu::History(i) | Menu::Create(i) = menu {
            if self.panes[i].pending {
                return;
            }
            // Preserve a keyboard user's tree cursor while opening the pane
            // menu, including the continuation for that exact tree node.
            if !matches!(menu, Menu::Pane(_)) || i != self.active {
                self.focus_pane(i, w, cx);
            }
            if let Menu::Row(_, n) = menu
                && let Some(place) = &mut self.panes[i].location
            {
                both!(place,b=>b.context_select(n));
            }
        }
        let entries = self.menu_entries(menu);
        if entries.is_empty() {
            return;
        }
        w.focus(&self.focus);
        let cursor = entries.iter().position(|e| e.checked).unwrap_or(usize::MAX);
        let scroll = ScrollHandle::new();
        if cursor != usize::MAX {
            scroll.scroll_to_item(cursor);
        }
        self.menu = Some(Popup {
            entries,
            cursor,
            anchor: point,
            scroll,
        });
        cx.notify();
    }

    pub(super) fn menu_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.menu else {
            return;
        };
        let n = p.entries.len();
        let at = p.cursor;
        p.cursor = match key {
            "down" | "tab" => at.wrapping_add(1) % n,
            "up" => {
                if at == 0 || at >= n {
                    n - 1
                } else {
                    at - 1
                }
            }
            "home" => 0,
            "end" => n - 1,
            "enter" | "space" | "right" => {
                if let Some(entry) = p.entries.get(at) {
                    let action = entry.action;
                    if key != "right" || matches!(action, Action::Menu(_)) {
                        self.act(action, w, cx);
                    }
                }
                return;
            }
            "escape" | "left" => {
                self.menu = None;
                cx.notify();
                return;
            }
            _ => return,
        };
        p.scroll.scroll_to_item(p.cursor);
        cx.notify();
    }

    pub(super) fn draw_menu(&self, p: &Popup, cx: &mut Context<Self>) -> Stateful<Div> {
        self.ax.scope(1);
        let t = self.t;
        let width = 282.;
        let height = (14. + p.entries.len() as f32 * 32.).min(self.height - 16.);
        let left = f32::from(p.anchor.x).clamp(8., (self.width - width - 8.).max(8.));
        let top = f32::from(p.anchor.y).clamp(8., (self.height - height - 8.).max(8.));
        let mut list = col()
            .id("menu-content")
            .track_scroll(&p.scroll)
            .overflow_y_scroll()
            .size_full();
        for (n, entry) in p.entries.iter().enumerate() {
            let sym = if entry.checked { "check" } else { entry.icon };
            let action = entry.action;
            list = list.child(
                row()
                    .id(("command", n))
                    .relative()
                    .flex_none()
                    .h(px(32.))
                    .w_full()
                    .rounded(px(5.))
                    .px(px(9.))
                    .gap(px(9.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.hover))
                    .when(p.cursor == n, |e| e.bg(t.tint))
                    .child(row().w(px(16.)).flex_none().when(!sym.is_empty(), |e| {
                        e.child(icon(
                            sym,
                            16.,
                            if entry.checked { t.accent } else { t.secondary },
                        ))
                    }))
                    .child(label(entry.name.clone(), t.ink).flex_1())
                    .child(sub(entry.key, t).flex_none())
                    .child(self.ax.target_as(
                        entry.name.clone(),
                        action,
                        n == p.cursor,
                        accesskit::Role::MenuItem,
                    ))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        v.act(action, w, cx);
                    })),
            );
        }
        div()
            .id("menu-layer")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    cx.stop_propagation();
                    v.menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, _, cx| {
                    cx.stop_propagation();
                    v.menu = None;
                    cx.notify();
                }),
            )
            .child(
                col()
                    .id("menu")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .p(px(6.))
                    .rounded(px(10.))
                    .shadow_lg()
                    .bg(t.bg)
                    .border_1()
                    .border_color(t.line)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(list),
            )
    }
}
