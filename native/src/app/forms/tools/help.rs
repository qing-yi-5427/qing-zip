use super::*;
use desktop::updates::{self, CheckError, State, UpdateInfo};

mod notes;
#[cfg(test)]
mod tests;

const PRIVACY: &str = "仅在手动检查时连接 GitHub，不会自动下载或安装。";
const WEBSITE: (Action, Key, Key) = (Action::Dialog("homepage"), "项目主页", "pop");
const RELEASES: (Action, Key, Key) = (Action::Dialog("releases"), "查看发布页", "pop");

impl Work {
    pub(super) fn information(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        if key == "updates" {
            self.check_updates(w, cx);
            return;
        }
        let title = if key == "help" {
            "使用说明"
        } else {
            "关于 qing-zip"
        };
        let mut f = self.form(FormType::Message, title, "");
        if key == "help" {
            f.width = 625.;
            f.section("打开与创建");
            f.text("把文件或文件夹拖入主页。压缩包可以直接浏览，其他文件可一起压缩。拖入已打开的标签可选择添加到当前包。");
            f.text("解压前可切换选中项、当前目录或整包。智能模式会保留与包名相同的单个外层目录。替换已有文件需要核对清单。");
            f.section("键盘操作");
            for (keys, text) in [
                ("Ctrl + O", "打开压缩包"),
                ("Ctrl + N", "新建压缩包"),
                ("Ctrl + L", "按完整路径打开"),
                ("Ctrl + F", "搜索文件名或查找工具"),
                ("Ctrl + E", "选择解压方式"),
                ("Ctrl + T", "检查完整性"),
                ("Ctrl + R", "刷新压缩包"),
                ("Ctrl + Shift + S", "另存压缩包"),
                ("Ctrl + Shift + C", "复制选中项路径，未选中时复制压缩包路径"),
                ("Ctrl + B", "平铺目录"),
                ("Ctrl + Tab", "切换压缩包"),
                ("Ctrl + W", "关闭标签"),
                ("Alt + ↑", "返回上级目录"),
                ("空格", "预览光标所在项"),
                ("Ctrl + 空格", "切换光标所在项的选中状态"),
                ("Ctrl + Enter", "定位到文件所在目录"),
                ("Alt + 加 / 减", "选择或取消选择同类型项目"),
                ("Shift + 方向键", "连续选择，配合 Ctrl 可追加选区"),
                ("Shift + F10", "打开当前项的快捷菜单，也可按菜单键"),
                ("F1", "关于 qing-zip"),
                ("F2 / F4", "重命名或关闭标签"),
                ("F5 / F7", "设置或切换侧栏"),
                ("F6", "打开双栏文件管理"),
                ("Esc", "返回或取消选择"),
            ] {
                f.pair(keys, text);
            }
            f.section("保存和恢复");
            f.text("在任务列表里查看结果。深度解压暂停后，可以重试出错节点或结束会话。工具箱可以找回工作副本和恢复目录。");
            f.shortcuts([
                (Action::About, "关于与许可", "info"),
                (Action::CheckUpdate, "检查更新", "refresh"),
                WEBSITE,
            ]);
        } else {
            f.pair("版本", format!("{}    Windows x64", qing_zip::VERSION));
            f.text("qing-zip 是一款本地归档管理器，使用 Rust 和 GPUI 构建。");
            f.pair("项目代码", "MIT License");
            f.text("第三方引擎与依赖分别适用随软件提供的许可。可在程序目录中的 licenses 下查看来源、许可原文及说明。");
            f.note(PRIVACY);
            f.shortcuts([
                (Action::CheckUpdate, "检查更新", "refresh"),
                WEBSITE,
                (Action::Dialog("release-history"), "版本记录", "history"),
            ]);
        }
        self.show(f, w, cx);
    }

    fn check_updates(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.form.as_ref().is_some_and(update_sheet) {
            let f = self.form(FormType::Tool("updates"), "检查更新", "");
            self.show(f, w, cx);
        }
        let Some(form) = self.form.as_mut().filter(|f| update_sheet(f)) else {
            return;
        };
        if begin_check(form, &mut self.pending_update_form, isolated()) {
            self.background(
                w,
                cx,
                || Ok(updates::check_for_version(qing_zip::VERSION)),
                |v, result, _, _| {
                    finish_check(v.form.as_mut(), &mut v.pending_update_form, result);
                },
            );
        }
    }
}

fn update_sheet(form: &Form) -> bool {
    matches!(form.kind, FormType::Tool("updates"))
}

// Retry in place. Reopening after dismissal moves the pending delivery to
// the new sheet without starting another WinHTTP request or blocking a worker.
fn begin_check(form: &mut Form, pending: &mut Option<u64>, isolated: bool) -> bool {
    if *pending == Some(form.id) {
        return false;
    }
    form.lines.clear();
    form.error.clear();
    form.scroll = Default::default();
    form.pair("当前版本", qing_zip::VERSION);
    form.busy = !isolated;
    if isolated {
        form.note("隔离模式不连接网络检查更新，也不会打开系统浏览器。");
        return false;
    }
    form.add(Part::Outcome("运行中", "正在查询最新正式版…".into()));
    form.note(PRIVACY);
    form.shortcuts([WEBSITE]);
    pending.replace(form.id).is_none()
}

fn finish_check(
    root: Option<&mut Form>,
    pending: &mut Option<u64>,
    result: Result<UpdateInfo, CheckError>,
) {
    let Some(owner) = pending.take() else { return };
    let Some(form) = root
        .and_then(|f| f.find_mut(owner))
        .filter(|f| update_sheet(f))
    else {
        return;
    };
    form.busy = false;
    form.lines.clear();
    form.pair("当前版本", qing_zip::VERSION);
    let info = match result {
        Ok(info) => info,
        Err(error) => {
            form.warn(match error {
                CheckError::Busy => "已有检查正在进行，请稍后重试。",
                CheckError::Network => "无法连接 GitHub，请检查网络或前往项目主页查看。",
                CheckError::Timeout => "连接 GitHub 超时，请稍后重试。",
                CheckError::RateLimit => "GitHub 暂时限制了访问，请稍后重试或前往项目主页查看。",
                CheckError::InvalidResponse => "未能确认最新正式版，请稍后重试。",
                CheckError::Unavailable => "GitHub 暂时无法提供正式版信息，请稍后重试。",
            });
            form.note(PRIVACY);
            form.shortcuts([(Action::CheckUpdate, "重试", "refresh"), WEBSITE, RELEASES]);
            return;
        }
    };
    form.pair("最新正式版", info.latest);
    let again = (Action::CheckUpdate, "重新检查", "refresh");
    match info.state {
        State::Update => {
            form.add(Part::Outcome("更新", "有新的正式版本可用".into()));
            let notes = notes::plain(&info.notes);
            form.note(if notes.is_empty() {
                "请在发布页查看更新说明，选择安装版或便携版。"
            } else {
                "可在发布页选择安装版或便携版。"
            });
            form.add(Part::Button(
                Action::Dialog("releases"),
                "查看新版与下载选项".into(),
                "pop",
                Kind::Primary,
            ));
            form.shortcuts([again, WEBSITE]);
            form.note(PRIVACY);
            if !notes.is_empty() {
                form.section("更新说明");
                form.text(notes);
            }
        }
        State::Current | State::Ahead => {
            let message = if info.state == State::Current {
                "已是最新正式版。"
            } else {
                "当前版本较新，无需降级。"
            };
            form.add(Part::Outcome("已完成", message.into()));
            form.shortcuts([again, WEBSITE, RELEASES]);
            form.note(PRIVACY);
        }
    }
}
