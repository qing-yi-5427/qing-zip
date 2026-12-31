//! The same review copy drives the visual confirmation and UI Automation.
//! The only controls exposed over the decision are cancel and confirm.
use super::*;
use accesskit::Role;

impl Integration {
    fn review_detail(&self, label: &str, value: String) -> Div {
        let t = self.t;
        col()
            .flex_none()
            .gap(px(5.))
            .relative()
            .child(
                div()
                    .line_height(px(18.))
                    .text_size(px(12.))
                    .text_color(t.secondary)
                    .font_weight(FontWeight::MEDIUM)
                    .child(label.to_owned()),
            )
            .child(div().line_height(px(22.)).child(value.clone()))
            .child(self.ax.text(format!("{label}，{value}"), Role::Label))
    }

    /// The approval footer stays in place while the review can be read with
    /// the keyboard, even when the focused control is in that footer.
    pub(super) fn scroll_review(&self, key: &str) -> bool {
        let scroll = &self.review_scroll.handle;
        let old = scroll.offset();
        let page = (scroll.bounds().size.height - px(24.)).max(px(24.));
        let bottom = -scroll.max_offset().height;
        let y = match key {
            "up" => old.y + px(24.),
            "down" => old.y - px(24.),
            "pageup" => old.y + page,
            "pagedown" => old.y - page,
            "home" => px(0.),
            "end" => bottom,
            _ => return false,
        };
        scroll.set_offset(point(old.x, y.clamp(bottom.min(px(0.)), px(0.))));
        true
    }

    pub(super) fn review(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let (heading, action, description, danger) = match review {
            Review::Close => (
                "放弃未保存的更改".to_owned(),
                "放弃并关闭",
                "文件关联和编辑器的待保存更改将被丢弃。已应用的右键设置会保留。".to_owned(),
                true,
            ),
            Review::Menu(menu, value) => {
                let action = if value.enabled { "关闭" } else { "启用" };
                let recycle = (*menu == Menu::KeepInitial && value.enabled)
                    || (*menu == Menu::Quick && !value.enabled && value.paired == Some(false));
                let detail = if recycle {
                    "一键解压全部成功后会将原包移入回收站，不再询问。取消、跳过或无法确认时保留原包。"
                } else if *menu == Menu::KeepInitial {
                    "此后使用一键解压时将保留初始压缩包。已完整展开的中间压缩包不出现在结果中。"
                } else {
                    "只更新当前用户的资源管理器菜单。Windows 默认应用保持不变。"
                };
                (
                    format!("{action}“{}”", menu_title(*menu)),
                    if recycle {
                        "允许成功后回收"
                    } else {
                        "确认更改"
                    },
                    detail.to_owned(),
                    recycle,
                )
            }
            Review::Associations(changes) => {
                let summary = if changes.repair {
                    format!("重新注册已选择的 {} 种格式。", changes.next.len())
                } else {
                    format!(
                        "新增 {} 种格式，移除 {} 种格式。",
                        changes.additions.len(),
                        changes.removals.len()
                    )
                };
                (
                    if changes.repair {
                        "修复打开方式"
                    } else {
                        "保存打开方式"
                    }
                    .to_owned(),
                    if changes.repair {
                        "确认修复"
                    } else {
                        "确认保存"
                    },
                    if changes.repair || !changes.additions.is_empty() {
                        format!(
                            "{summary}更新“打开方式”候选项和可用的格式图标。默认应用仍由 Windows 管理，资源管理器中的文件图标可能保持原样。"
                        )
                    } else {
                        format!("{summary}仅移除“打开方式”候选项，保留 Windows 默认应用。")
                    },
                    !changes.removals.is_empty(),
                )
            }
        };
        let heading = title(heading.clone(), t)
            .flex_none()
            .px(px(30.))
            .pt(px(25.))
            .pb(px(17.))
            .relative()
            .child(self.ax.text(heading, Role::Heading));
        let mut body = col().w_full().gap(px(17.)).px(px(30.)).pb(px(25.)).child(
            div()
                .line_height(px(22.))
                .text_color(t.secondary)
                .relative()
                .child(description.clone())
                .child(
                    self.ax
                        .text(description, if danger { Role::Alert } else { Role::Label }),
                ),
        );
        if let Review::Menu(menu, state) = review
            && let Some(previous) = state.previous_copy.as_deref()
        {
            let operation = match menu {
                Menu::KeepInitial => "此偏好由多个副本共用。以下程序的菜单命令保持不变",
                _ if state.enabled => "将关闭以下程序的右键入口",
                _ => "以下程序的右键入口将迁移至当前程序",
            };
            body = body.child(self.review_detail(operation, caption(previous)));
        }
        if let Review::Associations(change) = review {
            if let Some(previous) = change.previous_copy.as_deref() {
                body = body.child(
                    self.review_detail("以下程序的打开方式将迁移至当前程序", caption(previous)),
                );
            }
            let groups = if change.repair {
                vec![("重新注册", &change.next)]
            } else {
                vec![("新增", &change.additions), ("移除", &change.removals)]
            };
            for (name, codes) in groups {
                if !codes.is_empty() {
                    body = body.child(self.review_detail(name, codes.join("   ")));
                }
            }
        }
        if !matches!(review, Review::Close)
            && let Some(path) = self.executable.as_deref()
        {
            body = body.child(self.review_detail("当前程序", caption(path)));
        }
        // The approval button has a distinct position from the originating
        // switch and save button, avoiding accidental double-click consent.
        col()
            .size_full()
            .child(heading)
            .child(
                self.review_scroll
                    .wrap(
                        "review-viewport",
                        div().id("review-body").flex_1().min_h_0().child(body),
                        t,
                        cx,
                    )
                    .flex_1(),
            )
            .child(divider(t))
            .child(
                row()
                    .h(px(62.))
                    .px(px(22.))
                    .bg(t.surface)
                    .child(self.button(
                        cx,
                        Action::Apply,
                        "",
                        action,
                        if danger {
                            Kind::ConfirmDelete
                        } else {
                            Kind::Primary
                        },
                    ))
                    .child(space())
                    .child(self.button(cx, Action::Back, "", "取消", Kind::Subtle)),
            )
    }
}

// These synthetic decisions are reachable only in an isolated Debug
// process. change() independently rejects writes for isolated windows.
#[cfg(debug_assertions)]
pub(super) fn fixture() -> Option<Review> {
    if std::env::var("QING_ZIP_ISOLATED").as_deref() != Ok("1") {
        return None;
    }
    let mode = std::env::var("QING_ZIP_TEST_REVIEW").ok()?;
    // Choose a long but ordinary previous location for the scroll case.
    let folders = if mode == "repair" {
        "历史版本与归档\\".repeat(24)
    } else {
        String::new()
    };
    let previous_copy = Some(format!(r"C:\示例路径\{folders}其他便携副本\qing-zip.exe"));
    let review = match mode.as_str() {
        "recycle" | "keep" | "enable" | "migrate" => {
            let (menu, enabled, paired) = match mode.as_str() {
                "recycle" => (Menu::KeepInitial, true, Some(true)),
                "keep" => (Menu::KeepInitial, false, Some(true)),
                "enable" => (Menu::Quick, false, Some(false)),
                _ => (Menu::Folder, false, None),
            };
            Review::Menu(
                menu,
                MenuState {
                    previous_copy,
                    enabled,
                    paired,
                },
            )
        }
        "repair" | "swap" | "remove" => {
            let (previous, next): (Vec<String>, Vec<String>) = match mode.as_str() {
                "repair" => {
                    let formats: Vec<_> = qing_desktop::associations::settings::formats()
                        .map(|(ext, _)| ext.to_owned())
                        .collect();
                    (formats.clone(), formats)
                }
                "swap" => (vec![".zip".into()], vec![".7z".into(), ".rar".into()]),
                _ => (vec![".tar".into()], vec![]),
            };
            Review::Associations(Selection {
                revision: None,
                previous_copy: if next.is_empty() { None } else { previous_copy },
                additions: next
                    .iter()
                    .filter(|x| !previous.contains(x))
                    .cloned()
                    .collect(),
                removals: previous
                    .iter()
                    .filter(|x| !next.contains(x))
                    .cloned()
                    .collect(),
                previous,
                next,
                repair: mode == "repair",
            })
        }
        "close" => Review::Close,
        _ => return None,
    };
    Some(review)
}
