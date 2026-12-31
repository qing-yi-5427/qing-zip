//! Per-user Windows integration. Registry work and file dialogs live on
//! background threads. Only reviewed changes enter the settings service.
mod actions;
mod model;
mod render;
mod review;
mod settings;
mod views;

use crate::{
    preferences::{self, Preferences},
    ui::{accessibility::Accessibility, *},
};
use gpui::{prelude::*, *};
use model::{Catalog, Selection};
use qing_desktop::associations::settings::{Menu, MenuState};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The confirmed on-disk editor, also used by the workspace. Empty means Notepad.
pub struct EditorChanged(pub String);
impl Global for EditorChanged {}

const MENUS: [Menu; 5] = [
    Menu::Quick,
    Menu::KeepInitial,
    Menu::Folder,
    Menu::File,
    Menu::Open,
];
type MenuRows = Vec<(Menu, Result<MenuState, String>)>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Section {
    Shell,
    Associations,
    Editor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Page(Section),
    Refresh,
    Menu(Menu),
    Format(usize),
    Search,
    Clear,
    Reset,
    Common,
    Save,
    Repair,
    Revert,
    Windows,
    Pick,
    Notepad,
    SaveEditor,
    Back,
    Apply,
    Close,
}

enum Review {
    Menu(Menu, MenuState),
    Associations(Selection),
    Close,
}

struct Integration {
    t: Palette,
    theme: ToolTheme,
    hwnd: isize,
    executable: Option<String>,
    root: FocusHandle,
    ax: Accessibility<Action>,
    generation: u64,
    isolated: bool,
    section: Section,
    busy: Option<&'static str>,
    notice: String,
    problem: bool,
    review: Option<Review>,
    menus: MenuRows,
    catalog: Catalog,
    cursor: usize,
    search: Entity<Field>,
    list: UniformListScrollHandle,
    formats_scroll: ScrollArea,
    menu_scroll: ScrollArea,
    editor_scroll: ScrollArea,
    review_scroll: ScrollArea,
    settings: Option<preferences::SharedSettings>,
    editor: String,
    original_editor: String,
}

pub fn open(
    section: &str,
    t: Palette,
    prefs: &Preferences,
    settings: Option<preferences::SharedSettings>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let section = match section {
        "shell" => Section::Shell,
        "associations" => Section::Associations,
        "editor" => Section::Editor,
        _ => anyhow::bail!("未找到此 Windows 设置页面。"),
    };
    let bounds = Bounds::centered(None, size(px(754.), px(552.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(646.), px(476.))),
        titlebar: Some(TitlebarOptions {
            title: Some("系统集成 · qing-zip".into()),
            ..Default::default()
        }),
        show: false,
        focus: false,
        ..Default::default()
    };
    let material = prefs.material.clone();
    let editor = prefs.editor.clone();
    let window = cx.open_window(options, move |w, cx| {
        let hwnd = match HasWindowHandle::window_handle(w).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        let (ax, requests) = Accessibility::<Action>::new(hwnd);
        let search = Field::new(cx, "", "搜索格式", false, t);
        search.update(cx, |f, _| f.inline());
        cx.new(|cx: &mut Context<Integration>| {
            let theme = ToolTheme::attach(hwnd, t, &material, cx);
            let root = cx.focus_handle();
            w.focus(&root);
            let weak = cx.weak_entity();
            w.on_window_should_close(cx, move |_, cx| {
                weak.update(cx, |v, cx| v.can_close(cx)).unwrap_or(true)
            });
            cx.subscribe_in(&search, w, |v, _, event, w, cx| match event {
                FieldEvent::Changed => v.refilter(cx),
                FieldEvent::Escape => v.act(Action::Clear, w, cx),
                FieldEvent::Submit => w.focus(&v.root),
            })
            .detach();
            cx.spawn_in(w, async move |this, cx| {
                while let Ok(request) = requests.recv().await {
                    if this
                        .update_in(cx, |v, w, cx| {
                            let Some(event) = request else {
                                cx.notify();
                                return;
                            };
                            if let Some(action) = v.ax.command(&event, w, cx) {
                                if event.action == accesskit::Action::Focus
                                    && action != Action::Search
                                {
                                    return;
                                }
                                v.act(action, w, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            cx.observe_global_in::<EditorChanged>(w, |v, _, cx| {
                let editor = cx.global::<EditorChanged>().0.clone();
                if v.original_editor == editor {
                    return;
                }
                if v.editor == v.original_editor {
                    v.editor = editor.clone();
                } else if v.editor != editor {
                    v.notice = "另一个窗口已更新编辑器。保存前请重新核对。".into();
                    v.problem = true;
                }
                v.original_editor = editor;
                cx.notify();
            })
            .detach();
            let mut view = Integration {
                t,
                theme,
                hwnd,
                executable: std::env::current_exe()
                    .ok()
                    .and_then(|p| p.into_os_string().into_string().ok()),
                root,
                ax,
                generation: 0,
                isolated: preferences::isolated(),
                section,
                busy: None,
                notice: String::new(),
                problem: false,
                review: None,
                menus: vec![],
                catalog: Catalog::default(),
                cursor: 0,
                search,
                list: UniformListScrollHandle::new(),
                formats_scroll: Default::default(),
                menu_scroll: Default::default(),
                editor_scroll: Default::default(),
                review_scroll: Default::default(),
                settings,
                original_editor: editor.clone(),
                editor,
            };
            view.refresh(w, cx);
            #[cfg(debug_assertions)]
            if view.isolated {
                view.review = review::fixture();
            }
            view
        })
    })?;
    window.update(cx, |_, w, cx| crate::ui::present(w, bounds, cx))?;
    Ok(())
}

fn menu_title(menu: Menu) -> &'static str {
    match menu {
        Menu::Quick => "用 qing-zip 一键解压",
        Menu::KeepInitial => "保留初始压缩包",
        Menu::Folder => "压缩文件夹",
        Menu::File => "压缩文件",
        Menu::Open => "使用 qing-zip 打开",
    }
}
