use super::*;
mod ancestors;
mod geometry;
mod levels;
mod render;
pub(super) use geometry::Anchors;
use levels::Levels;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Menu {
    Main,
    Extract,
    Archive,
    Ancestors { visible: usize, offset: usize },
    Selection,
    Tab,
    View,
    Sort,
    Recent(pages::RecentTarget),
    Choice(&'static str),
    Select,
    Toolbar,
    Waiting(u64),
}

pub(super) struct Popup {
    pub(super) from_tabs: bool,
    levels: Levels,
    owner: Option<navigation::Target>,
    form_id: Option<u64>,
    saved: Box<qing_zip::ui::accessibility::SavedFocus>,
    anchor: Point<Pixels>,
    trigger: Option<Bounds<Pixels>>,
    align_right: bool,
}

impl Popup {
    fn current(&self, work: &Work) -> bool {
        self.form_id == work.form.as_ref().map(|f| f.id)
            && self.owner.is_none_or(|target| target.current(work))
    }

    pub(super) fn restore_focus(&self, work: &Work, w: &mut Window) {
        if self.current(work) {
            work.ax
                .restore_focus(self.form_id.unwrap_or(0), &self.saved, w);
        } else {
            w.focus(&work.root);
        }
    }
}

#[derive(Clone)]
struct WaitingSource {
    path: String,
    folder: String,
}

// Compute labels once per menu. Preserve launch order and the original
// action indices even when adjacent folders or archive names coincide.
fn waiting_sources<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<WaitingSource> {
    let mut groups = std::collections::HashMap::<String, Vec<usize>>::new();
    let mut sources = Vec::new();
    for path in paths {
        let path = caption(path);
        groups
            .entry(leaf(&path).to_lowercase())
            .or_default()
            .push(sources.len());
        sources.push(WaitingSource {
            path,
            folder: String::new(),
        });
    }
    for indices in groups.values() {
        let labels = navigation::distinguishing_parents(
            indices
                .iter()
                .map(|&i| (i as u64 + 1, sources[i].path.as_str())),
        );
        for (&index, folder) in indices.iter().zip(labels) {
            sources[index].folder = folder;
        }
    }
    sources
}

struct Item {
    symbol: &'static str,
    name: String,
    hint: &'static str,
    source: Option<WaitingSource>,
    action: Action,
    check: Option<bool>,
    divider: bool,
}
fn item(action: Action, symbol: &'static str, name: impl Into<String>, hint: &'static str) -> Item {
    Item {
        symbol,
        name: name.into(),
        hint,
        source: None,
        action,
        check: None,
        divider: false,
    }
}
impl Item {
    fn checked(mut self, yes: bool) -> Self {
        self.check = Some(yes);
        self
    }
    fn group(mut self) -> Self {
        self.divider = true;
        self
    }
}

impl Work {
    fn items(&self, menu: Menu) -> Vec<Item> {
        use Action as A;
        let mut items = vec![];
        let tab = self.tab().filter(|_| self.browsing());
        match menu {
            Menu::Main => {
                items.extend([
                    item(A::Open, "open", "打开压缩包", "Ctrl+O"),
                    item(A::OpenPath, "", "从路径打开", "Ctrl+L"),
                    item(A::Create, "create", "新建压缩包", "Ctrl+N"),
                    item(A::SmartOpen, "", "智能选择", ""),
                    item(A::Tool("batch"), "tasks", "批量处理", "").group(),
                    item(A::Tool("files"), "dual", "双栏文件管理", "F6"),
                    item(A::Page(Page::Tools), "tools", "工具箱", ""),
                    item(A::Sessions, "edit", "编辑中的文件", ""),
                    item(A::Page(Page::Settings), "settings", "设置", "F5").group(),
                    item(A::Help, "doc", "使用说明", ""),
                    item(A::CheckUpdate, "refresh", "检查更新", ""),
                    item(A::About, "info", "关于 qing-zip", "F1"),
                    item(A::Exit, "close", "退出", "Alt+F4").group(),
                ]);
            }
            Menu::Tab => {
                if let Some(tab) = tab {
                    items.push(item(A::CloseTab(tab.id), "close", "关闭标签", "Ctrl+W"));
                    if self.tabs.len() > 1 {
                        items.push(item(A::CloseOthers, "", "关闭其他标签", ""));
                        items.push(item(A::CloseAll, "", "关闭全部标签", "Ctrl+Shift+W"));
                    }
                    if tab.nested.is_none() {
                        items.push(item(A::Reveal, "folder", "所在位置", "").group());
                    } else {
                        items.push(item(A::SaveNested, "save", "保存到外层", "Ctrl+S").group());
                        items.push(item(A::Reveal, "folder", "打开外层压缩包所在位置", ""));
                    }
                    items.push(item(A::CopyArchivePath, "copy", "复制压缩包路径", ""));
                    items.push(item(A::Properties, "info", "压缩包属性", ""));
                }
            }
            Menu::Recent(target) => {
                if target.path(self).is_some() {
                    items.extend([
                        item(A::OpenRecent(target), "open", "打开", ""),
                        item(A::ForgetRecent(target), "close", "从记录中移除", ""),
                    ]);
                }
            }
            Menu::Extract => {
                let Some(tab) = tab else { return items };
                items.push(item(A::Extract, "extract", "解压到…", "Ctrl+E"));
                items.push(item(A::Standard, "", "普通解压…", ""));
                use actions::Quick;
                let immediate = tab.can_quick_extract();
                if tab.nested.is_none() {
                    let verb = if immediate {
                        "智能解压到当前文件夹"
                    } else {
                        "智能解压到当前文件夹…"
                    };
                    items.push(item(A::Quick(Quick::Smart), "instant", verb, ""));
                    let preferred = Quick::preferred(&self.prefs);
                    if immediate && preferred != Quick::Smart {
                        items.push(item(
                            A::Quick(preferred),
                            if preferred == Quick::Deep {
                                "layers"
                            } else {
                                "extract"
                            },
                            if preferred == Quick::Deep {
                                "立即深度解压"
                            } else {
                                "直接解压到当前文件夹"
                            },
                            "",
                        ));
                    }
                }
                if !tab.numbered() {
                    let scope = if tab.browser().selection_len() > 0 {
                        "深度解压选中项…"
                    } else if !tab.browser().folder().is_empty() {
                        "深度解压当前目录…"
                    } else {
                        "整包深度解压…"
                    };
                    items.push(item(A::Deep, "layers", scope, "").group());
                    if !tab.data.listing.multi_volume && tab.nested.is_none() {
                        items.push(item(A::ExtractRecycle, "trash", "解压整包后回收原包…", ""));
                    }
                }
                items.push(item(A::Tool("batch"), "tasks", "批量处理…", "").group());
            }
            Menu::Archive => {
                let Some(tab) = tab else { return items };
                items.push(item(A::Test, "shield", "检查完整性", "Ctrl+T"));
                items.push(item(A::Properties, "info", "压缩包属性", ""));
                items.push(item(A::Codepage, "doc", "文件名编码…", ""));
                if !tab.numbered() {
                    items.push(item(A::Comment, "edit", "压缩包注释…", "Ctrl+Shift+M"));
                }
                items.push(item(A::Tool("files"), "dual", "在双栏中打开", "F6").group());
                items.push(item(A::Tool("hash"), "hash", "文件校验值", ""));
                items.push(item(A::Tool("archive-preview"), "eye", "图片预览…", ""));
                if tab.editable() {
                    items.push(item(A::Add, "plus", "添加或更新…", "Ins"));
                } else if tab.can_repack() {
                    items.push(item(A::Tool("repack"), "create", "解压后重新打包…", ""));
                }
                if let Some((tool, label)) = tab.recovery_tool() {
                    items.push(item(A::Tool(tool), "repair", label, ""));
                }
                items.push(item(A::SaveAs, "save", "另存为…", "Ctrl+Shift+S").group());
                items.push(item(
                    A::CopyArchivePath,
                    "copy",
                    "复制压缩包路径",
                    if tab.browser().selection_len() == 0 {
                        "Ctrl+Shift+C"
                    } else {
                        ""
                    },
                ));
                if tab.nested.is_none() {
                    items.push(item(A::Reveal, "folder", "打开所在位置", ""));
                    if tab.check_manual_recycle().is_ok() {
                        items.push(item(A::Recycle, "trash", "回收原包…", "Ctrl+Del"));
                    }
                } else {
                    items.push(item(A::SaveNested, "save", "保存到外层", "Ctrl+S"));
                    items.push(item(A::Reveal, "folder", "打开外层压缩包所在位置", ""));
                }
                items.push(item(A::Refresh, "refresh", "刷新", "Ctrl+R").group());
            }
            Menu::Selection => {
                let Some(tab) = tab else { return items };
                let single = tab.one().ok();
                if let Some(r) = single {
                    if r.is_dir {
                        items.push(item(A::Enter, "folder", "打开", "Enter"));
                    } else {
                        items.push(item(A::Preview, "eye", "预览", "空格"));
                        items.push(item(A::Nested, "archive", "作为压缩包打开", ""));
                        if tab.editable() {
                            items.push(item(A::EditExternal, "edit", "外部编辑…", ""));
                        }
                    }
                    if (tab.browser().flat() || !tab.browser().query().is_empty())
                        && let Some(i) = tab.browser().selected_indices().next()
                    {
                        items.push(item(
                            A::Navigate(Nav::Locate(i)),
                            "open",
                            "定位到所在目录",
                            "",
                        ));
                    }
                }
                items.push(item(A::Extract, "extract", "解压选中项…", "Ctrl+E"));
                items.push(item(A::CopyFiles, "copy", "复制文件", "Ctrl+C").group());
                items.push(item(A::CopyPath, "", "复制完整路径", "Ctrl+Shift+C"));
                items.push(item(A::CopyMemberPath, "", "复制路径", "仅包内"));
                items.push(item(A::SelectedInfo, "info", "属性", "Alt+Enter"));
                if tab.editable() {
                    if single.is_some() {
                        items.push(item(A::Rename, "edit", "重命名…", "F2").group());
                    }
                    items.push(item(A::Delete, "trash", "删除…", "Del"));
                }
                items.push(item(A::Menu(Menu::Select), "list", "更多选择", "›").group());
            }
            Menu::Select => {
                items.extend([
                    item(A::SelectAll, "check", "全选", "Ctrl+A"),
                    item(A::ClearSelection, "", "取消选择", "Esc"),
                    item(A::Invert, "", "反选", "Ctrl+I"),
                    item(A::Mask(true), "", "按名称选择…", "＋").group(),
                    item(A::Mask(false), "", "按名称取消选择…", "－"),
                    item(A::SelectType(true), "", "选择同类型", "Alt+＋"),
                    item(A::SelectType(false), "", "取消选择同类型", "Alt+－"),
                ]);
            }
            Menu::Ancestors { visible, offset } => {
                let Some(tab) = tab else { return items };
                return ancestors::page(tab.browser().folder(), visible, offset);
            }
            Menu::View => {
                let Some(tab) = tab else { return items };
                let b = tab.browser();
                items.extend([
                    item(A::List(false), "list", "详细信息", "").checked(!tab.icons),
                    item(A::List(true), "tools", "大图标", "").checked(tab.icons),
                ]);
                items.push(item(A::Menu(Menu::Sort), "", "排序方式", "›"));
                if tab.icons {
                    items.push(item(A::ZoomIcons(16), "plus", "放大图标", "Ctrl++"));
                    items.push(item(A::ZoomIcons(-16), "min", "缩小图标", "Ctrl+-"));
                } else {
                    items.push(item(A::Columns, "", "选择列与宽度…", ""));
                    items.push(
                        item(A::Pref("fit"), "", "适应窗口宽度", "")
                            .checked(self.prefs.fit_columns),
                    );
                }
                items.extend([
                    item(A::Navigate(Nav::Flat), "", "平铺子目录", "Ctrl+B")
                        .checked(tab.viewport.request.flat(b))
                        .group(),
                    item(A::Scope, "", "在全包中搜索", "").checked(tab.scope() == Scope::Archive),
                    item(A::Menu(Menu::Select), "list", "选择文件", "›"),
                    item(A::Tree, "side", "显示侧栏", "")
                        .checked(self.prefs.tree)
                        .group(),
                    item(A::Status, "", "显示状态栏", "").checked(self.prefs.status),
                    item(A::Menu(Menu::Toolbar), "", "工具栏", "›"),
                    item(A::Refresh, "refresh", "刷新", "Ctrl+R").group(),
                ]);
            }
            Menu::Sort => {
                let Some(tab) = tab else { return items };
                let b = tab.browser();
                let (key, descending) = tab.viewport.request.order(b);
                for spec in qing_model::columns(&self.prefs.columns)
                    .into_iter()
                    .filter(|c| c.visible)
                {
                    items.push(
                        item(
                            A::Navigate(Nav::Sort(spec.id)),
                            "",
                            spec.id.label(),
                            if spec.id != key {
                                ""
                            } else if descending {
                                "降序 ↓"
                            } else {
                                "升序 ↑"
                            },
                        )
                        .checked(spec.id == key),
                    );
                }
                items.push(
                    item(
                        A::Navigate(Nav::Sort(key)),
                        if descending { "up" } else { "down" },
                        if descending {
                            "改为升序"
                        } else {
                            "改为降序"
                        },
                        "",
                    )
                    .group(),
                );
            }
            Menu::Waiting(id) => {
                let mut removals = Vec::new();
                let waiting = self.shell_queue.waiting_actions(id).collect::<Vec<_>>();
                let sources = waiting_sources(waiting.iter().map(|v| v.0));
                for (index, ((_, action, keep), source)) in
                    waiting.into_iter().zip(sources).enumerate()
                {
                    let name = leaf(&source.path);
                    let mut entry =
                        item(action, "close", format!("移出 {} · {name}", index + 1), "");
                    if let Some(keep) = keep {
                        let title = format!("保留原包 {} · {name}", index + 1);
                        let mut option = item(keep, "archive", title, "");
                        option.source = Some(source.clone());
                        items.push(option);
                    }
                    entry.source = Some(source);
                    removals.push(entry);
                }
                // Keep per-file choices separate from removing requests. For
                // one eligible item, the named choice is enough.
                if items.len() > 1
                    && let Some(action) = self.shell_queue.preserve_action(id)
                {
                    items.insert(0, item(action, "archive", "等待项全部保留原包", ""));
                }
                if let Some(first) = removals.first_mut() {
                    first.divider = !items.is_empty();
                }
                items.extend(removals);
                if self.shell_queue.len() > 1 {
                    items.push(
                        item(self.shell_queue.clear_action(id), "", "清空等待项", "").group(),
                    );
                }
            }
            Menu::Toolbar => {
                for (mode, name) in [
                    ("standard", "标准"),
                    ("small", "小图标"),
                    ("large", "宽松"),
                    ("hidden", "隐藏"),
                ] {
                    items.push(
                        item(A::Toolbar(mode.into()), "", name, "")
                            .checked(mode == self.prefs.toolbar),
                    );
                }
            }
            Menu::Choice(key) => {
                if let Some(f) = &self.form {
                    for (value, label) in f.options(key) {
                        let selected = f.get(key) == value;
                        items.push(item(A::Choice(key, value), "", label, "").checked(selected));
                    }
                }
            }
        }
        items
    }

    /// Row, tree and title context menus belong to the invocation point.
    pub(super) fn menu(
        &mut self,
        kind: Menu,
        anchor: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(kind, anchor, None, w, cx);
    }

    /// The same view and selection menus can be opened by toolbar buttons
    /// with Enter or through UI Automation, anywhere relative to the pointer.
    pub(super) fn button_menu(&mut self, kind: Menu, w: &mut Window, cx: &mut Context<Self>) {
        let trigger = self.menu_anchors.target(&kind);
        self.open_menu(kind, w.mouse_position(), trigger, w, cx);
    }

    fn open_menu(
        &mut self,
        kind: Menu,
        anchor: Point<Pixels>,
        trigger: Option<Bounds<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = match &kind {
            Menu::Main | Menu::Recent(_) | Menu::Choice(_) | Menu::Waiting(_) => None,
            _ => self.tab().map(Tab::target),
        };
        let align_right = matches!(
            kind,
            Menu::Extract | Menu::Archive | Menu::Selection | Menu::View
        );
        let from_tabs = kind == Menu::Tab;
        let entries = self.items(kind);
        if entries.is_empty() {
            return;
        }
        if self.form.is_none() {
            self.pending.chosen();
        }
        let saved = self.ax.save_focus_or(w, cx, &self.root);
        w.focus(&self.root);
        self.panel_return = None;
        self.popup = Some(Popup {
            from_tabs,
            levels: Levels::new(self.id(), entries),
            owner,
            form_id: self.form.as_ref().map(|f| f.id),
            saved,
            anchor,
            trigger,
            align_right,
        });
        cx.notify();
    }

    pub(super) fn menu_command(
        &mut self,
        id: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<Action> {
        let p = self.popup.as_ref().filter(|p| p.levels.id == id)?;
        if !p.current(self) {
            return Some(Action::Hide);
        }
        let action = p.levels.current.entries.get(index)?.action.clone();
        let Action::Menu(next) = action else {
            return Some(action);
        };
        let entries = self.items(next.clone());
        if !entries.is_empty() {
            let fresh = self.id();
            self.popup
                .as_mut()?
                .levels
                .enter(fresh, index, &next, entries);
            cx.notify();
        }
        None
    }

    pub(super) fn menu_back(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.popup.as_ref().filter(|p| p.levels.id == id) else {
            return;
        };
        if !p.current(self) {
            self.act(Action::Hide, w, cx);
        } else if p.levels.nested() {
            let fresh = self.id();
            if let Some(p) = &mut self.popup {
                p.levels.back(fresh);
            }
            cx.notify();
        }
    }

    pub(super) fn menu_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = self.popup.as_mut().and_then(|p| p.levels.key(key)) {
            self.act(command, w, cx);
        } else if matches!(key, "up" | "down" | "home" | "end") {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::waiting_sources;
    #[test]
    fn waiting_sources_keep_order_and_identify_matching_inboxes() {
        let sources = waiting_sources(
            [
                r"D:\上海\收件箱\B.zip",
                r"D:\上海\收件箱\C.zip",
                r"D:\北京\收件箱\b.ZIP",
                r"E:\D.zip",
            ]
            .into_iter(),
        );
        assert_eq!(
            sources
                .iter()
                .map(|s| s.folder.as_str())
                .collect::<Vec<_>>(),
            [r"上海\收件箱", "收件箱", r"北京\收件箱", "E:"]
        );
        assert_eq!(sources[2].path, r"D:\北京\收件箱\b.ZIP");
    }
}
