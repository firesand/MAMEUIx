//! Four cabinet ports. A connected pad keeps its player number until unplugged.

use gilrs::{Axis, Button, EventType, Gilrs, GilrsBuilder};
use rmame_core::{ArcadeInput, PlayerInput};
use std::collections::HashSet;

pub(crate) struct Gamepads {
    backend: Option<Gilrs>,
    ports: Ports,
}

impl Gamepads {
    pub(crate) fn new() -> Self {
        let mut ports = Ports::default();
        let backend = match GilrsBuilder::new().with_force_feedback(false).build() {
            Ok(pads) => {
                for (id, _) in pads.gamepads() {
                    ports.assign(id.into());
                }
                Some(pads)
            }
            Err(error) => {
                log::warn!("Gamepads unavailable, continuing with keyboard input ({error})");
                None
            }
        };
        Self { backend, ports }
    }

    /// Merge into the keyboard snapshot for this frame.
    pub(crate) fn sample(&mut self, input: &mut ArcadeInput) {
        let Some(pads) = &mut self.backend else {
            return;
        };
        // next_event also updates gilrs' held-button and axis state.
        while let Some(event) = pads.next_event() {
            let id = event.id.into();
            match event.event {
                EventType::Connected => {
                    self.ports.assign(id);
                }
                EventType::Disconnected => self.ports.disconnect(id),
                EventType::ButtonPressed(button, _) => self.ports.press(id, button),
                _ => {}
            }
        }
        // A pad waiting behind four occupied ports can claim a vacancy.
        for (id, pad) in pads.gamepads() {
            let Some(port) = self.ports.assign(id.into()) else {
                continue;
            };
            let player = match port {
                0 => &mut input.p1,
                1 => &mut input.p2,
                2 => &mut input.p3,
                _ => &mut input.p4,
            };
            self.ports.merge(
                port,
                player,
                |button| pad.is_pressed(button),
                pad.value(Axis::LeftStickX),
                pad.value(Axis::LeftStickY),
            );
        }
        pads.inc();
    }
}

#[derive(Default)]
struct Ports {
    ids: [Option<usize>; 4],
    // Preserve a press/release pair that arrived between frames.
    taps: [HashSet<Button>; 4],
}

impl Ports {
    fn assign(&mut self, id: usize) -> Option<usize> {
        let port = self
            .ids
            .iter()
            .position(|&old| old == Some(id))
            .or_else(|| self.ids.iter().position(Option::is_none))?;
        self.ids[port] = Some(id);
        Some(port)
    }

    fn disconnect(&mut self, id: usize) {
        if let Some(port) = self.ids.iter().position(|&old| old == Some(id)) {
            self.ids[port] = None;
            self.taps[port].clear();
        }
    }

    fn press(&mut self, id: usize, button: Button) {
        if let Some(port) = self.assign(id) {
            self.taps[port].insert(button);
        }
    }

    fn merge(
        &mut self,
        port: usize,
        player: &mut PlayerInput,
        held: impl Fn(Button) -> bool,
        x: f32,
        y: f32,
    ) {
        use Button::*;
        const DEAD_ZONE: f32 = 0.45;
        let active = |button| held(button) || self.taps[port].contains(&button);
        // gilrs normalizes +Y to up and converts hat events to D-pad buttons.
        player.up |= active(DPadUp) || y > DEAD_ZONE;
        player.down |= active(DPadDown) || y < -DEAD_ZONE;
        player.left |= active(DPadLeft) || x < -DEAD_ZONE;
        player.right |= active(DPadRight) || x > DEAD_ZONE;
        player.coin |= active(Select);
        player.start |= active(Start);
        let actions = [South, East, West, North, LeftTrigger, RightTrigger];
        for (dst, button) in player.buttons.iter_mut().zip(actions) {
            *dst |= active(button);
        }
        self.taps[port].clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Button::*;

    #[test]
    fn unavailable_backend_preserves_keyboard_and_cabinet() {
        let mut pads = Gamepads {
            backend: None,
            ports: Ports::default(),
        };
        let mut input = ArcadeInput::default();
        input.p1.start = true;
        input.p2.left = true;
        input.dip_switches[2] = 0xa5;
        let before = input;
        pads.sample(&mut input);
        assert_eq!(input, before);
    }

    #[test]
    fn unplug_keeps_other_player_and_clears_taps_before_reuse() {
        let mut ports = Ports::default();
        assert_eq!(ports.assign(7), Some(0));
        assert_eq!(ports.assign(3), Some(1));
        ports.press(7, Select);
        ports.press(3, Start);
        assert_eq!(ports.assign(11), Some(2));
        assert_eq!(ports.assign(17), Some(3));
        assert_eq!(ports.assign(5), None);
        ports.disconnect(7);
        assert_eq!(ports.assign(3), Some(1));
        assert_eq!(ports.assign(5), Some(0));
        let mut input = ArcadeInput::default();
        ports.merge(0, &mut input.p1, |_| false, 0.0, 0.0);
        ports.merge(1, &mut input.p2, |_| false, 0.0, 0.0);
        assert_eq!(input.p1, PlayerInput::default());
        assert!(input.p2.start);
    }

    #[test]
    fn quick_taps_last_one_frame_and_held_buttons_merge_with_keys() {
        let mut ports = Ports::default();
        ports.press(8, Select);
        ports.press(8, Start);
        ports.press(8, North);
        let mut player = PlayerInput {
            left: true,
            select: true,
            ..Default::default()
        };
        player.buttons[2] = true;
        let held = |button| matches!(button, DPadUp | South | RightTrigger);
        ports.merge(0, &mut player, held, 0.2, -0.2);
        assert!(player.coin && player.start && player.select);
        assert!(player.left && player.up && !player.right && !player.down);
        assert_eq!(player.buttons, [true, false, true, true, false, true]);
        let mut next = PlayerInput::default();
        ports.merge(0, &mut next, held, 0.0, 0.0);
        assert!(!next.coin && !next.start && next.up);
        assert_eq!(next.buttons, [true, false, false, false, false, true]);
    }

    #[test]
    fn analog_diagonals_and_six_button_order() {
        let mut ports = Ports::default();
        let mut player = PlayerInput::default();
        ports.merge(0, &mut player, |_| false, -0.4, 0.4);
        assert_eq!(player, PlayerInput::default());
        ports.merge(0, &mut player, |_| false, -0.6, 0.6);
        assert!(player.left && player.up && !player.right && !player.down);
        for (i, button) in [South, East, West, North, LeftTrigger, RightTrigger]
            .into_iter()
            .enumerate()
        {
            let mut player = PlayerInput::default();
            ports.merge(0, &mut player, |b| b == button, 0.8, -0.6);
            assert!(player.right && player.down && !player.left && !player.up);
            assert_eq!(player.buttons, std::array::from_fn(|j| j == i));
        }
    }
}
