use super::super::{Action, Item, Menu, item};
use super::Levels;

fn root() -> Levels {
    Levels::new(
        10,
        vec![
            item(Action::List(false), "", "详细信息", "").checked(true),
            item(Action::Menu(Menu::Toolbar), "", "工具栏", "›"),
            item(Action::Refresh, "", "刷新", ""),
        ],
    )
}

fn toolbar() -> Vec<Item> {
    vec![
        item(Action::Toolbar("standard".into()), "", "标准", "").checked(false),
        item(Action::Toolbar("large".into()), "", "宽松", "").checked(true),
        item(Action::Toolbar("hidden".into()), "", "隐藏", "").checked(false),
    ]
}

#[test]
fn pointer_activation_remembers_the_actual_branch_and_keeps_checks_separate() {
    let mut levels = root();
    assert_eq!(levels.current.cursor, Some(0));
    levels.enter(11, 1, &Menu::Toolbar, toolbar());
    assert_eq!(levels.current.cursor, Some(1));
    assert_eq!(levels.key("home"), None);
    assert_eq!(levels.current.cursor, Some(0));
    assert_eq!(levels.current.entries[0].check, Some(false));
    assert_eq!(levels.current.entries[1].check, Some(true));
    assert_eq!(levels.key("end"), None);
    assert_eq!(levels.key("enter"), Some(Action::MenuItem(11, 2)));
    assert_eq!(levels.key("left"), Some(Action::MenuBack(11)));
    levels.back(12);
    assert!(!levels.nested());
    assert_eq!(levels.current.cursor, Some(1));
    assert_eq!(levels.current.entries[1].check, None);
    assert_eq!(levels.key("right"), Some(Action::MenuItem(12, 1)));
    assert_eq!(levels.key("left"), None);
    assert_eq!(levels.key("escape"), Some(Action::Hide));
}

#[test]
fn escape_pops_one_level_and_tab_dismisses_the_whole_chain() {
    let mut levels = root();
    assert_eq!(levels.key("right"), None);
    let branch = item(Action::Menu(Menu::Select), "", "选择文件", "›");
    levels.enter(11, 1, &Menu::Toolbar, vec![branch]);
    assert_eq!(levels.key("right"), Some(Action::MenuItem(11, 0)));
    levels.enter(
        12,
        0,
        &Menu::Select,
        vec![item(Action::SelectAll, "", "全选", "Ctrl+A")],
    );
    assert_eq!(levels.current.cursor, Some(0));
    assert_eq!(levels.key("right"), None);
    assert_eq!(levels.key("tab"), Some(Action::Hide));
    assert_eq!(levels.key("escape"), Some(Action::MenuBack(12)));
    levels.back(13);
    assert!(levels.nested());
    assert_eq!(levels.key("space"), Some(Action::MenuItem(13, 0)));
    assert_eq!(levels.key("escape"), Some(Action::MenuBack(13)));
    levels.back(14);
    assert_eq!(levels.key("escape"), Some(Action::Hide));
    assert_eq!(levels.key("enter"), Some(Action::MenuItem(14, 1)));
}

#[test]
fn breadcrumb_paging_never_accumulates_submenus_or_implies_a_selection() {
    let menu = Menu::Ancestors {
        visible: 2,
        offset: 0,
    };
    let page = || vec![item(Action::Menu(menu.clone()), "", "上一级", "")];
    let mut levels = Levels::new(1, page());
    for id in 2..50 {
        levels.enter(id, 0, &menu, page());
        assert!(!levels.nested());
        assert_eq!(levels.key("enter"), None);
        assert_eq!(levels.key("up"), None);
        assert_eq!(levels.key("enter"), Some(Action::MenuItem(id, 0)));
    }
    assert_eq!(levels.key("escape"), Some(Action::Hide));
}
