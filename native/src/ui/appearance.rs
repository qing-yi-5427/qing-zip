//! Tool windows share the workbench's presentation preferences. Each HWND
//! still resolves its own Windows appearance, including contrast overrides.
use super::{Palette, Scheme, observe_system};
use crate::preferences::Preferences;
use gpui::{App, Context, Global, Subscription, Window};
use qing_desktop::appearance::set_appearance;

struct WorkspaceTheme {
    scheme: Scheme,
    material: String,
}

impl Global for WorkspaceTheme {}

/// Only appearance values travel across windows. Never replace another
/// view's live Preferences, which may hold unrelated, unsaved edits.
pub fn publish_appearance(prefs: &Preferences, cx: &mut App) {
    if !cx
        .try_global::<WorkspaceTheme>()
        .is_some_and(|last| last.scheme == prefs.theme && last.material == prefs.material)
    {
        cx.set_global(WorkspaceTheme {
            scheme: prefs.theme,
            material: prefs.material.clone(),
        });
    }
}

pub(crate) struct ToolTheme {
    material: String,
    _changes: Subscription,
}

impl ToolTheme {
    pub fn attach<T: 'static>(
        hwnd: isize,
        t: Palette,
        fallback: &str,
        cx: &mut Context<T>,
    ) -> Self {
        observe_system(hwnd, cx);
        let material = cx
            .try_global::<WorkspaceTheme>()
            .map_or(fallback, |p| p.material.as_str());
        let _ = set_appearance(hwnd, t.dark, t.material(material));
        Self {
            material: material.to_owned(),
            // Dropping the tool releases its observer immediately.
            _changes: cx.observe_global::<WorkspaceTheme>(|_, cx| cx.notify()),
        }
    }

    /// Repaint inputs only when their palette changed. A material-only
    /// change still needs to reach DWM, without resetting the active field.
    pub fn refresh(&mut self, hwnd: isize, current: Palette, w: &Window, cx: &App) -> Palette {
        let prefs = cx.try_global::<WorkspaceTheme>();
        let scheme = prefs.map_or(current.scheme, |p| p.scheme);
        let t = Palette::resolve(scheme, w.appearance());
        let material_changed = if let Some(p) = prefs
            && p.material != self.material
        {
            self.material.clone_from(&p.material);
            true
        } else {
            false
        };
        if t != current || material_changed {
            let _ = set_appearance(hwnd, t.dark, t.material(&self.material));
        }
        t
    }
}
