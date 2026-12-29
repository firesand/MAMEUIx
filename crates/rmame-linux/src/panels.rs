//! Poka Poka Satan shares the upper display. The lower left touch screen is player two
//! and the lower right is player one. Input and drawing share one viewport.
use winit::dpi::PhysicalPosition;
use winit::event::{MouseButton, TouchPhase, WindowEvent};

type Hit = (usize, [u16; 2]);

/// The panel and place on it under a point of the window, for a picture drawn
/// to this area.
fn locate(point: PhysicalPosition<f64>, area: [f32; 4], single: bool) -> Option<Hit> {
    let [x, y, w, h] = area.map(f64::from);
    let (width, height) = if single { (320., 240.) } else { (640., 448.) };
    let x = (point.x - x) * width / w;
    let y = (point.y - y) * height / h;
    if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
        return None;
    }
    if single {
        return Some((0, [x as u16, y as u16]));
    }
    (y >= 224.).then(|| (usize::from(x < 320.), [x as u16 % 320, y as u16 - 224]))
}

#[derive(Default)]
pub(super) struct Panels {
    cursor: Option<Hit>,
    held: bool,
    contacts: [Option<(u64, [u16; 2])>; 2],
    taps: [Option<[u16; 2]>; 2],
}

impl Panels {
    /// Forget taps nobody has seen yet. A finger still down goes on counting.
    pub(super) fn settle(&mut self) {
        self.taps = Default::default();
    }

    pub(super) fn event(&mut self, event: &WindowEvent, area: [f32; 4], single: bool) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = locate(*position, area, single)
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                self.held = false;
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                self.held = state.is_pressed();
                if self.held
                    && let Some((side, p)) = self.cursor
                {
                    self.taps[side] = Some(p);
                }
            }
            WindowEvent::Touch(t) => {
                for c in &mut self.contacts {
                    if c.is_some_and(|(id, _)| id == t.id) {
                        *c = None;
                    }
                }
                if matches!(t.phase, TouchPhase::Started | TouchPhase::Moved)
                    && let Some((side, p)) = locate(t.location, area, single)
                {
                    self.contacts[side] = Some((t.id, p));
                    self.taps[side] = Some(p);
                }
            }
            WindowEvent::Resized(_) | WindowEvent::Focused(false) => *self = Self::default(),
            _ => {}
        }
    }

    pub(super) fn sample(&mut self) -> [Option<[u16; 2]>; 2] {
        let mut touches = std::mem::take(&mut self.taps);
        if self.held
            && let Some((side, p)) = self.cursor
        {
            touches[side] = Some(p);
        }
        for (dst, c) in touches.iter_mut().zip(self.contacts) {
            if let Some((_, p)) = c {
                *dst = Some(p);
            }
        }
        touches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hits_follow_screen_geometry_with_letterboxing() {
        let area = [0., 32., 1280., 960.];
        let hit = |x, y| locate(PhysicalPosition::new(x, y), area, false);
        assert_eq!(hit(640., 511.), None);
        assert_eq!(hit(639., 512.), Some((1, [319, 0])));
        assert_eq!(hit(640., 512.), Some((0, [0, 0])));
        assert_eq!(hit(1279., 991.), Some((0, [319, 223])));
        assert_eq!(hit(730., 992.), None);
    }

    #[test]
    fn medal_touch_maps_the_single_letterboxed_display() {
        let area = [160., 0., 960., 720.];
        let hit = |x, y| locate(PhysicalPosition::new(x, y), area, true);
        assert_eq!(hit(159., 200.), None);
        assert_eq!(hit(160., 0.), Some((0, [0, 0])));
        assert_eq!(hit(640., 360.), Some((0, [160, 120])));
        assert_eq!(hit(1119., 719.), Some((0, [319, 239])));
        assert_eq!(hit(1120., 719.), None);
    }

    #[test]
    fn independent_panels_keep_short_taps_for_one_frame() {
        let mut panels = Panels {
            cursor: Some((0, [20, 40])),
            held: true,
            taps: [None, Some([50, 90])],
            ..Default::default()
        };
        assert_eq!(panels.sample(), [Some([20, 40]), Some([50, 90])]);
        assert_eq!(panels.sample(), [Some([20, 40]), None]);
    }
}
