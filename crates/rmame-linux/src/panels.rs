//! Poka Poka Satan shares the upper display. The lower left touch screen is player two
//! and the lower right is player one. Input and drawing share one viewport.
use winit::dpi::PhysicalPosition;
use winit::event::{MouseButton, TouchPhase, WindowEvent};

pub(super) fn viewport(w: u32, h: u32, fw: u32, fh: u32) -> [f32; 4] {
    let scale = (w as f32 / fw as f32).min(h as f32 / fh as f32);
    let width = (fw as f32 * scale).round().max(1.);
    let height = (fh as f32 * scale).round().max(1.);
    [
        ((w as f32 - width) * 0.5).floor(),
        ((h as f32 - height) * 0.5).floor(),
        width,
        height,
    ]
}

type Hit = (usize, [u16; 2]);

fn locate(point: PhysicalPosition<f64>, width: u32, height: u32, single: bool) -> Option<Hit> {
    if width == 0 || height == 0 {
        return None;
    }
    if single {
        let [x, y, w, h] = viewport(width, height, 320, 240);
        let x = (point.x - f64::from(x)) * 320. / f64::from(w);
        let y = (point.y - f64::from(y)) * 240. / f64::from(h);
        return ((0.0..320.).contains(&x) && (0.0..240.).contains(&y))
            .then_some((0, [x as u16, y as u16]));
    }
    let [x, y, w, h] = viewport(width, height, 640, 448);
    let x = (point.x - f64::from(x)) * 640. / f64::from(w);
    let y = (point.y - f64::from(y)) * 448. / f64::from(h);
    if !(0.0..640.).contains(&x) || !(224.0..448.).contains(&y) {
        return None;
    }
    Some((usize::from(x < 320.), [x as u16 % 320, y as u16 - 224]))
}

#[derive(Default)]
pub(super) struct Panels {
    cursor: Option<Hit>,
    held: bool,
    contacts: [Option<(u64, [u16; 2])>; 2],
    taps: [Option<[u16; 2]>; 2],
}

impl Panels {
    pub(super) fn event(&mut self, event: &WindowEvent, w: u32, h: u32, single: bool) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = locate(*position, w, h, single)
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
                    && let Some((side, p)) = locate(t.location, w, h, single)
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
        let hit = |x, y| locate(PhysicalPosition::new(x, y), 1280, 1024, false);
        assert_eq!(hit(640., 511.), None);
        assert_eq!(hit(639., 512.), Some((1, [319, 0])));
        assert_eq!(hit(640., 512.), Some((0, [0, 0])));
        assert_eq!(hit(1279., 959.), Some((0, [319, 223])));
        assert_eq!(hit(730., 960.), None);
        assert_eq!(
            locate(PhysicalPosition::new(10., 320.), 800, 448, false),
            None
        );
    }

    #[test]
    fn medal_touch_maps_the_single_letterboxed_display() {
        let hit = |x, y| locate(PhysicalPosition::new(x, y), 1280, 720, true);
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
