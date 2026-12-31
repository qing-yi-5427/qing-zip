//! Decoration only. Text, geometry, focus, action targets and accessibility
//! change on the first frame. There is no clock task and no delayed callback
//! that can put an old page back on screen.
use super::Page;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Highlight {
    Page(Page),
    Tab(u64),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Scene {
    selection: Option<Highlight>,
    dim: bool,
}
impl Scene {
    fn new(page: Page, tab: Option<u64>, rail: bool, dim: bool) -> Self {
        let selection = if page == Page::Archive {
            tab.map(Highlight::Tab)
        } else {
            rail.then_some(Highlight::Page(page))
        };
        Self { selection, dim }
    }

    fn switches(self, next: Self) -> bool {
        self.selection != next.selection
            && matches!(
                (self.selection, next.selection),
                (Some(Highlight::Tab(_)), Some(Highlight::Tab(_)))
                    | (Some(Highlight::Page(_)), Some(Highlight::Page(_)))
            )
    }
}

fn animations_allowed() -> bool {
    let mut allowed = 0i32;
    // SPI_GETCLIENTAREAANIMATION writes one Win32 BOOL and does not change
    // the user's settings. Fail closed on an unavailable desktop.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut allowed).cast()),
            Default::default(),
        )
        .is_ok()
            && allowed != 0
    }
}

const FADE: Duration = Duration::from_millis(125);
const DIM: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(super) struct Motion {
    scene: Scene,
    previous: Option<Highlight>,
    fade_start: Option<Instant>,
    dim_start: Option<Instant>,
    fade: f32,
    dim: f32,
}

impl Motion {
    pub fn update(
        &mut self,
        page: Page,
        tab: Option<u64>,
        rail: bool,
        dim: bool,
        reduce: bool,
    ) -> bool {
        let next = Scene::new(page, tab, rail, dim);
        if self.scene == next && self.fade_start.is_none() && self.dim_start.is_none() {
            return false;
        }
        let was_running = self.fade_start.is_some() || self.dim_start.is_some();
        let running = self.advance(next, Instant::now(), reduce, animations_allowed);
        if crate::launch_time::active() {
            if running && !was_running {
                crate::launch_time::mark("decoration_start");
            } else if !running && was_running {
                crate::launch_time::mark("decoration_settled");
            } else if reduce {
                crate::launch_time::mark("decoration_reduced");
            }
        }
        running
    }

    fn advance(
        &mut self,
        next: Scene,
        now: Instant,
        reduce: bool,
        allowed: impl FnOnce() -> bool,
    ) -> bool {
        let old = self.scene;
        self.scene = next;
        let entering = !old.dim && next.dim;
        let switching = old.switches(next) && !next.dim;
        let stop = reduce || ((entering || switching) && !allowed());
        if stop || next.dim || old.selection != next.selection {
            self.previous = old.selection;
            self.fade_start = (!stop && switching).then_some(now);
        }
        if stop || !next.dim || entering {
            self.dim_start = (!stop && entering).then_some(now);
        }
        self.fade = progress(&mut self.fade_start, now, FADE);
        self.dim = progress(&mut self.dim_start, now, DIM);
        self.fade_start.is_some() || self.dim_start.is_some()
    }

    // Hand off the stronger highlight immediately. At most one outgoing
    // selection survives rapid switching, even in a long strip of tabs.
    fn strength(&self, item: Highlight) -> f32 {
        if self.fade_start.is_some() {
            let tail = 0.42 * (1.0 - self.fade);
            if self.previous == Some(item) {
                return tail;
            }
            if self.scene.selection == Some(item) {
                return 1.0 - tail;
            }
        }
        if self.scene.selection == Some(item) {
            1.0
        } else {
            0.0
        }
    }

    pub fn tab(&self, id: u64) -> f32 {
        self.strength(Highlight::Tab(id))
    }
    pub fn page(&self, page: Page) -> f32 {
        self.strength(Highlight::Page(page))
    }
    pub fn scrim(&self) -> f32 {
        if self.dim_start.is_some() {
            0.5 + self.dim * 0.5
        } else {
            1.0
        }
    }
}

fn progress(start: &mut Option<Instant>, now: Instant, duration: Duration) -> f32 {
    let Some(t) = *start else { return 1.0 };
    let elapsed = now.saturating_duration_since(t);
    if elapsed >= duration {
        *start = None;
        return 1.0;
    }
    let remaining = 1.0 - elapsed.as_secs_f32() / duration.as_secs_f32();
    1.0 - remaining * remaining
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u64) -> Scene {
        Scene::new(Page::Archive, Some(id), true, false)
    }
    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn cold_open_and_idle_do_not_probe_windows_or_schedule_frames() {
        let mut m = Motion::default();
        let now = Instant::now();
        for s in [Scene::new(Page::Home, None, true, false), tab(4), tab(4)] {
            assert!(!m.advance(s, now, false, || panic!()));
        }
        assert_eq!(m.tab(4), 1.0);
    }

    #[test]
    fn rapid_change_discards_old_targets_and_stops_after_a_stall() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.advance(tab(1), now, false, || true);
        assert!(m.advance(tab(2), now, false, || true));
        assert!(m.tab(2) > m.tab(1));
        let from = m.tab(2);
        assert!(m.advance(tab(2), now + at(7), false, || panic!()));
        assert!(m.tab(2) > from);
        assert!(m.advance(tab(3), now + at(26), false, || true));
        assert_eq!(m.tab(1), 0.0);
        assert!(!m.advance(tab(3), now + at(400), false, || panic!()));
        assert_eq!(m.tab(2), 0.0);
        assert_eq!(m.tab(3), 1.0);
    }

    #[test]
    fn duration_is_independent_of_frame_count_and_dialog_identity() {
        for interval in [4, 6, 8, 16, 33] {
            let mut m = Motion::default();
            let now = Instant::now();
            let mut s = tab(2);
            m.advance(s, now, false, || false);
            s.dim = true;
            assert!(m.advance(s, now, false, || true));
            for i in (0..50).step_by(interval) {
                assert!(m.advance(s, now + at(i), false, || panic!()));
            }
            assert!(m.advance(s, now + at(50), false, || panic!()));
            assert_eq!(m.scrim(), 0.875);
            assert!(!m.advance(s, now + DIM, false, || panic!()));
            assert_eq!(m.scrim(), 1.0);
        }
    }

    #[test]
    fn reduced_motion_stops_in_flight_and_system_choice_is_checked_on_each_start() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.advance(tab(1), now, false, || false);
        assert!(!m.advance(tab(2), now, false, || false));
        assert_eq!(m.tab(2), 1.0);
        assert!(m.advance(tab(1), now, false, || true));
        assert!(!m.advance(tab(1), now + at(5), true, || panic!()));
        assert_eq!(m.tab(1), 1.0);
        let mut s = tab(1);
        s.dim = true;
        assert!(!m.advance(s, now + at(10), true, || panic!()));
        assert_eq!(m.scrim(), 1.0);
    }
}
