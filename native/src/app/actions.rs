use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum DigestPick {
    Expand,
    Common,
    All,
    Clear,
    OnlySha256,
    One(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quick {
    Smart,
    Direct,
    Deep,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    Page(Page),
    Open,
    SmartOpen,
    OpenPath,
    Create,
    OpenRecent(pages::RecentTarget),
    ForgetRecent(pages::RecentTarget),
    ClearRecent,
    Exit,
    Menu(Menu),
    Hide,
    Tab(u64),
    CloseTab(u64),
    CloseCurrent,
    CloseAll,
    CloseOthers,
    Navigate(Nav),
    Visit(navigation::LocationTarget, Nav),
    SortHeader(directory::SortHeader),
    Find,
    Scope,
    Clear,
    SelectAll,
    ClearSelection,
    Invert,
    Mask(bool),
    SelectType(bool),
    List(bool),
    ZoomIcons(i16),
    Tree,
    Status,
    Toolbar(String),
    Columns,
    Refresh,
    Theme(Scheme),
    Pref(&'static str),
    Set(&'static str, String),
    Extract,
    Standard,
    Deep,
    Quick(Quick),
    ExtractRecycle,
    Test,
    Add,
    Delete,
    Rename,
    Preview,
    Enter,
    CopyPath,
    CopyMemberPath,
    CopyArchivePath,
    CopyFiles,
    Reveal,
    SaveAs,
    Properties,
    SelectedInfo,
    Codepage,
    Comment,
    Recycle,
    Nested,
    SaveNested,
    EditExternal,
    Sessions,
    Copies,
    Tool(&'static str),
    CheckUpdate,
    About,
    Help,
    TaskPanel,
    Task(u64),
    Shell(shell_queue::Command),
    NextCompression(u64),
    CompressionReceipts,
    Cancel(u64),
    ShowOutput(u64),
    ClearJobs,
    Submit,
    Pick(forms::Picker),
    Toggle(&'static str),
    Choose(&'static str),
    Choice(&'static str, String),
    Dialog(&'static str),
    Alias(usize),
    SelectSource(u64, usize),
    ToggleSource(u64, usize),
    Inspect(usize),
    MarkRecovery(u64, usize),
    Algorithm(DigestPick),
    Remove(usize),
    Focus(&'static str),
    Select(navigation::Target, usize),
    ToggleSelection(navigation::Target, usize),
    TreeRow(navigation::TreeTarget),
    TreeToggle(navigation::TreeTarget),
    MenuItem(u64, usize),
    MenuBack(u64),
    InView(navigation::Target, Box<Action>),
    Dismiss,
}

impl Work {
    // A tab group only orders controls. Detach covered tab stops and
    // tooltip builders so neither leaks out of the visible modal scope.
    pub(super) fn scope_active(&self, scope: u64) -> bool {
        self.popup.is_none()
            && match &self.form {
                Some(f) => !f.writing && f.id == scope,
                None => self.panel_return.is_some() == (scope != 0),
            }
    }

    pub(super) fn button(
        &self,
        cx: &mut Context<Self>,
        action: Action,
        symbol: &'static str,
        text: impl Into<SharedString>,
        kind: Kind,
    ) -> Stateful<Div> {
        self.named_button(cx, action, symbol, text, kind, None)
    }

    pub(super) fn button_keys(
        &self,
        button: Stateful<Div>,
        command: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let scope = self.ax.current_scope();
        button.on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                w.prevent_default();
                if !e.is_held && !e.keystroke.modifiers.modified() && scope == v.ax.current_scope()
                {
                    v.act(command.clone(), w, cx);
                }
            }
        }))
    }

    pub(super) fn named_button(
        &self,
        cx: &mut Context<Self>,
        action: Action,
        symbol: &'static str,
        text: impl Into<SharedString>,
        kind: Kind,
        name: Option<SharedString>,
    ) -> Stateful<Div> {
        // A sheet may have been opened before publication reached recycling.
        // Recheck at render time for its shortcuts as well as live job rows.
        if let Action::Cancel(id) = &action
            && let Some(job) = self.job(*id)
            && let Some(wait) = job.cancel_wait()
        {
            let scope = self.ax.current_scope();
            return row()
                .id(SharedString::from(format!("job-wait-{scope}-{id}")))
                .relative()
                .flex_none()
                .h(px(30.))
                .child(sub(wait, self.t))
                .when(self.scope_active(scope), |line| {
                    line.child(
                        self.ax
                            .text(format!("{wait}  ·  {}", job.label), accesskit::Role::Label),
                    )
                });
        }
        let text = text.into();
        let accessible = name.unwrap_or_else(|| {
            if text.is_empty() {
                action.name().into()
            } else {
                text.clone()
            }
        });
        // Visible verbs stay short. On a task list, name the corresponding
        // operation so keyboard and accessibility users can cancel the right one.
        let accessible = match &action {
            Action::Remove(i) | Action::Alias(i) => {
                match self.form.as_ref().and_then(|f| f.sources.get(*i)) {
                    Some(path) => {
                        SharedString::from(format!("{accessible}  ·  {}", caption(leaf(path))))
                    }
                    None => accessible,
                }
            }
            Action::Cancel(id) | Action::Task(id) | Action::ShowOutput(id)
                if self.form.is_none()
                    && self.jobs.len() > 1
                    && (self.page == Page::Jobs || self.panel_return.is_some()) =>
            {
                match self.job(*id) {
                    Some(j) => SharedString::from(format!("{accessible}  ·  {}", j.label)),
                    None => accessible,
                }
            }
            _ => accessible,
        };
        let scope = self.ax.current_scope();
        // State changes must not replace the focused control. A new label
        // or check mark is presentation, not a new item in the tab order.
        let id = SharedString::from(match &action {
            Action::Dialog("hash-filter") | Action::Algorithm(_) => {
                format!("button-{scope}-{action:?}")
            }
            _ => format!("button-{scope}-{action:?}-{symbol}-{text}"),
        });
        if !self.scope_active(scope) {
            return control(self.t, id, symbol, text, kind);
        }
        let unavailable = matches!(&action, Action::Navigate(nav)
            if self.tab().is_none_or(|tab| !nav.available(tab.browser())));
        if unavailable || self.form.as_ref().is_some_and(|f| f.vault_blocks(&action)) {
            // No tab stop, click listener, keyboard handler or accessible command.
            return control_enabled(self.t, id, symbol, text, kind, false)
                .child(self.ax.disabled_button(accessible.to_string()));
        }
        let anchor = match &action {
            Action::Menu(kind) => Some(kind.clone()),
            _ => None,
        };
        let action = if self.browsing() && self.form.is_none() {
            let tab = self.tab().unwrap();
            match action {
                Action::Navigate(nav @ (Nav::Folder(_) | Nav::Back | Nav::Forward | Nav::Up)) => {
                    Action::Visit(tab.location_target(), nav)
                }
                Action::Extract
                | Action::Quick(_)
                | Action::Enter
                | Action::Preview
                | Action::Rename
                | Action::Delete
                | Action::CopyFiles
                | Action::Add
                | Action::ClearSelection
                | Action::Navigate(_)
                | Action::Menu(
                    Menu::Selection | Menu::Extract | Menu::Archive | Menu::Ancestors { .. },
                ) => Action::InView(tab.target(), Box::new(action)),
                _ => action,
            }
        } else {
            action
        };
        let button = control(self.t, id, symbol, text.clone(), kind)
            .when_some(anchor, |control, kind| {
                control.child(self.menu_anchors.track(kind))
            });
        let mut button = self.button_keys(button, action.clone(), cx);
        // The open-archive rail renders its own two-line label and attaches
        // the full path as a tooltip. GPUI permits one tooltip per element.
        if text.is_empty() && !accessible.is_empty() && !matches!(action, Action::Tab(_)) {
            let hint = accessible.clone();
            let t = self.t;
            button = button.tooltip(move |_, cx| cx.new(|_| Hint(hint.clone(), t)).into());
        }
        let (role, state) = match &action {
            Action::Algorithm(DigestPick::One(_)) => {
                (accesskit::Role::CheckBox, kind == Kind::Active)
            }
            Action::Algorithm(DigestPick::Expand) => {
                (accesskit::Role::DisclosureTriangle, symbol == "down")
            }
            _ => (accesskit::Role::Button, false),
        };
        self.ax
            .control(
                button,
                accessible.to_string(),
                action.clone(),
                state,
                role,
                cx,
            )
            .on_click(pointer_click(cx, move |v, _, w, cx| {
                cx.stop_propagation();
                if scope == v.ax.current_scope() {
                    // A checkbox and the selection menu can be pressed before
                    // the next paint. Rebuild just this menu from the live
                    // selection. Never retarget a command inside the menu,
                    // a keyboard/UIA action or a mutating toolbar button.
                    if let Action::InView(owner, command) = &action
                        && matches!(command.as_ref(), Action::Menu(Menu::Selection))
                    {
                        if v.browsing()
                            && v.scope_active(0)
                            && let Some(tab) = v.tab()
                            && owner.same_ready_projection(tab.target())
                            && tab.browser().selection_len() > 0
                        {
                            // This pointer shortcut belongs to the checked rows.
                            // Preserve their live cursor when Escape dismisses
                            // it. A keyboard or UIA activation instead returns
                            // to the button that was already focused.
                            v.focus_list(w, cx);
                            v.act(Action::Menu(Menu::Selection), w, cx);
                        }
                        return;
                    }
                    v.act(action.clone(), w, cx)
                }
            }))
    }
    pub(super) fn plain(
        &self,
        cx: &mut Context<Self>,
        action: Action,
        symbol: &'static str,
        label: impl Into<SharedString>,
    ) -> Stateful<Div> {
        self.button(cx, action, symbol, label, Kind::Plain)
    }
}

pub(super) use qing_zip::ui::Hint;

impl Action {
    fn name(&self) -> &'static str {
        match self {
            Self::Open => "打开压缩包  Ctrl+O",
            Self::Add => "添加或更新  Ins",
            Self::Test => "检查完整性  Ctrl+T",
            Self::Create => "新建压缩包  Ctrl+N",
            Self::Exit => "关闭窗口",
            Self::CloseTab(_) => "关闭标签",
            Self::Menu(Menu::Main) => "主菜单",
            Self::Menu(Menu::Extract) => "解压方式",
            Self::Menu(Menu::View) => "列表和视图设置",
            Self::Menu(Menu::Ancestors { .. }) => "显示省略的上级目录",
            Self::Menu(Menu::Selection) => "选中项的更多操作",
            Self::Menu(Menu::Archive) => "压缩包更多操作",
            Self::Menu(_) => "更多操作",
            Self::Navigate(Nav::Up) => "上级目录",
            Self::Navigate(Nav::Folder(path)) if path.is_empty() => "压缩包根目录",
            Self::Navigate(Nav::Back) => "后退",
            Self::Navigate(Nav::Forward) => "前进",
            Self::Theme(Scheme::System) => "跟随系统",
            Self::Theme(Scheme::Dark) => "深色模式",
            Self::Theme(Scheme::Light) => "浅色模式",
            Self::Alias(_) => "编辑包内名称",
            Self::Dialog("paste") => "粘贴文件",
            Self::Pick(picker) => picker.label(),
            Self::ShowOutput(_) => "打开输出位置",
            Self::Dismiss => "关闭对话框",
            Self::Hide => "关闭",
            Self::Remove(_) | Self::ForgetRecent(_) => "移除",
            Self::ZoomIcons(delta) => {
                if *delta > 0 {
                    "放大图标"
                } else {
                    "缩小图标"
                }
            }
            Self::List(true) => "大图标",
            Self::List(false) => "详细信息",
            Self::Refresh => "刷新  Ctrl+R",
            Self::Clear => "清除搜索",
            Self::Find => "搜索  Ctrl+F",
            Self::Tree => "切换侧栏",
            Self::SelectAll => "全选",
            Self::ClearSelection => "取消选择",
            Self::TaskPanel => "任务进度",
            Self::Help => "使用说明",
            Self::Preview => "预览",
            Self::Reveal => "打开所在文件夹",
            Self::Scope => "切换搜索范围",
            Self::Page(Page::Home) => "主页",
            Self::Page(Page::Settings) => "设置",
            _ => "操作",
        }
    }
}
