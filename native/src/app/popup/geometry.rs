use super::*;
use std::{cell::RefCell, rc::Rc};

type MenuAnchor = (Menu, Bounds<Pixels>);

/// Collected at paint time for the current window only. Activation can also
/// arrive from the keyboard or UI Automation with the pointer elsewhere.
#[derive(Default)]
pub(in crate::app) struct Anchors(Rc<RefCell<Vec<MenuAnchor>>>);

impl Anchors {
    pub(in crate::app) fn begin(&self) {
        self.0.borrow_mut().clear();
    }

    pub(in crate::app) fn track(&self, menu: Menu) -> impl IntoElement + use<> {
        let targets = self.0.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, _, _| {
                targets.borrow_mut().push((menu, bounds));
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn target(&self, menu: &Menu) -> Option<Bounds<Pixels>> {
        self.0
            .borrow()
            .iter()
            .rev()
            .find_map(|(key, bounds)| (key == menu).then_some(*bounds))
    }
}

const EDGE: f32 = 9.;
const GAP: f32 = 5.;

#[derive(Debug)]
pub(super) struct Layout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub overflow: bool,
}

pub(super) fn place(
    window: (f32, f32),
    at: Point<Pixels>,
    trigger: Option<Bounds<Pixels>>,
    right: bool,
    natural: f32,
) -> Layout {
    let width = 260_f32.min((window.0 - EDGE * 2.).max(1.));
    let mut height = natural.min((window.1 - EDGE * 2.).max(1.));
    let (x, y) = if let Some(b) = trigger {
        let x = if right {
            f32::from(b.right()) - width
        } else {
            f32::from(b.left())
        };
        let below = f32::from(b.bottom()) + GAP;
        let above = f32::from(b.top()) - GAP;
        let room_below = window.1 - EDGE - below;
        let room_above = above - EDGE;
        // If neither side can show every option, scroll on the larger
        // side. Keep the field and its current value in sight.
        let open_down = height <= room_below || room_below >= room_above;
        let room = if open_down { room_below } else { room_above };
        height = height.min(room.max(1.));
        let y = if open_down { below } else { above - height };
        (x, y)
    } else {
        (f32::from(at.x), f32::from(at.y))
    };
    Layout {
        left: x.clamp(EDGE, (window.0 - width - EDGE).max(EDGE)),
        top: y.clamp(EDGE, (window.1 - height - EDGE).max(EDGE)),
        width,
        height,
        overflow: height < natural,
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Point, place, point, px, size};
    #[test]
    fn button_alignment_is_independent_of_pointer() {
        let b = Bounds::new(point(px(860.), px(60.)), size(px(30.), px(32.)));
        let pos = place((905., 700.), Point::default(), Some(b), true, 222.);
        assert_eq!(
            (pos.left, pos.top, pos.width, pos.height),
            (630., 97., 260., 222.)
        );
        assert!(!pos.overflow);
    }
    #[test]
    fn prefer_above_a_low_field_and_keep_long_menus_reachable() {
        let b = Bounds::new(point(px(70.), px(425.)), size(px(170.), px(33.)));
        let pos = place((640., 500.), Point::default(), Some(b), false, 200.);
        assert_eq!((pos.left, pos.top), (70., 220.));
        let tall = place((640., 500.), Point::default(), Some(b), false, 740.);
        assert!(tall.overflow);
        assert_eq!((tall.top, tall.height), (9., 411.));
    }
}
