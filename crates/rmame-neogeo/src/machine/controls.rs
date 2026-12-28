//! MVS controller ports and the select latch at $380001.
//! The special panels are wired on the cabinet side of the cartridge.
use super::NeoGeoBus;
use rmame_core::{ArcadeInput, PlayerInput};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Stick,
    Mahjong,
    Splitter,
    Dial,
    Trackball,
    Vliner,
    /// Without start buttons. The game stops while one is held.
    Jockey,
}

impl Panel {
    pub(super) fn for_game(name: &str) -> Self {
        match name {
            "bakatono" | "minasan" | "janshin" => Self::Mahjong,
            "kizuna4p" => Self::Splitter,
            "popbounc" => Self::Dial,
            "irrmaze" => Self::Trackball,
            "vliner" | "vliner53" | "vliner54" | "vliner6e" | "vliner7e" => Self::Vliner,
            "jockeygp" | "jockeygpa" => Self::Jockey,
            _ => Self::Stick,
        }
    }

    pub(super) fn switches(self) -> u8 {
        match self {
            Self::Mahjong => 4,
            Self::Splitter => 2,
            _ => 0,
        }
    }
}

impl NeoGeoBus {
    pub(super) fn sample_controls(&mut self, input: &ArcadeInput) {
        self.input = *input;
        let horizontal = |p: &PlayerInput| i16::from(p.right) - i16::from(p.left);
        let [dx, dy] = input.motion;
        let delta = match self.panel {
            Panel::Dial => [
                dx.saturating_add(5 * horizontal(&input.p1)),
                dy.saturating_add(5 * horizontal(&input.p2)),
            ],
            Panel::Trackball => {
                let vertical = i16::from(input.p1.down) - i16::from(input.p1.up);
                [
                    dx.saturating_add(2 * horizontal(&input.p1)),
                    dy.saturating_add(2 * vertical),
                ]
                .map(i16::wrapping_neg)
            }
            _ => return,
        };
        for (counter, step) in self.counters.iter_mut().zip(delta) {
            *counter = counter.wrapping_add(step as u8);
        }
    }

    fn port_pair(&self) -> [&PlayerInput; 2] {
        let i = &self.input;
        if self.panel == Panel::Splitter && self.ctrl_select & 1 != 0 {
            [&i.p3, &i.p4]
        } else {
            [&i.p1, &i.p2]
        }
    }

    pub(super) fn port(&self, idx: usize) -> u8 {
        let p = self.port_pair()[idx];
        let select = self.ctrl_select;
        match self.panel {
            Panel::Mahjong if idx == 0 => {
                let mut value = 0xff;
                for (index, keys) in self.input.mahjong.iter().enumerate() {
                    if select & (1 << index) != 0 {
                        value &= !(keys & [0x7f, 0x7f, 0x1f][index]);
                    }
                }
                value
            }
            Panel::Splitter => {
                // The FTC1B identifies each bank on button A or B when strobed.
                let detect = if select & 4 != 0 {
                    0x10 << (select & 1)
                } else {
                    0
                };
                Self::encode_player_cnt(p) & !detect
            }
            Panel::Dial if select & 1 == 0 => self.counters[idx],
            Panel::Dial => {
                (Self::encode_player_cnt(p) & 0x7f) | if p.buttons[0] { 0 } else { 0x80 }
            }
            Panel::Trackball if idx == 0 => self.counters[usize::from(select & 1)],
            Panel::Trackball => {
                let a = Self::encode_player_cnt(&self.input.p1);
                let b = Self::encode_player_cnt(&self.input.p2);
                0x0f | (a & 0x30) | ((b & 0x30) << 2)
            }
            Panel::Vliner => {
                if idx == 0 {
                    Self::encode_player_cnt(p) & if p.start { 0x7f } else { 0xff }
                } else {
                    0xff
                }
            }
            _ => Self::encode_player_cnt(p),
        }
    }

    pub(super) fn vliner_inputs(&self) -> u8 {
        let i = &self.input;
        !(u8::from(i.p1.coin)
            | (u8::from(i.p2.coin) << 1)
            | (u8::from(i.service) << 4)
            | (u8::from(i.p1.buttons[4]) << 5)
            | (u8::from(i.p1.buttons[5]) << 7))
    }

    pub(super) fn encode_status_b(&self) -> u8 {
        if self.panel == Panel::Vliner {
            return 0xff;
        }
        let [a, b] = self.port_pair();
        let mut status = 0xff;
        if self.panel != Panel::Jockey && a.start {
            status &= !1;
        }
        if matches!(self.panel, Panel::Stick | Panel::Jockey) && a.select {
            status &= !2;
        }
        if !matches!(self.panel, Panel::Trackball | Panel::Jockey) && b.start {
            status &= !4;
        }
        if matches!(self.panel, Panel::Stick | Panel::Mahjong | Panel::Jockey) && b.select {
            status &= !8;
        }
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmame_core::Machine;
    use rmame_m68k::Bus68k;

    #[test]
    fn vliner_has_distinct_cartridge_memory_and_coin_ports() {
        let mut m = super::super::tests::demo();
        let b = &mut m.bus;
        b.panel = Panel::Vliner;
        b.cart_ram = vec![0; 0x2000];
        b.write_u16(0x201ffe, 0xcafe);
        b.input.p1.coin = true;
        b.input.p1.start = true;
        assert_eq!(b.read_u16(0x280000), 0xfffe);
        assert_eq!(b.read_u16(0x2c0000), 3);
        assert_eq!(b.read_u8(0x300000), 0x7f);
        assert_eq!(b.read_u8(0x320001) & 0x3f, 0x3f);
        let state = m.save_state().unwrap();
        m.bus.write_u16(0x201ffe, 0);
        m.load_state(&state).unwrap();
        assert_eq!(m.bus.read_u16(0x201ffe), 0xcafe);
    }

    #[test]
    fn jockey_has_memory_and_no_start_buttons() {
        let mut m = super::super::tests::demo();
        let b = &mut m.bus;
        b.panel = Panel::Jockey;
        b.input.p1.start = true;
        b.input.p2.start = true;
        assert_eq!(b.read_u8(0x380000) & 15, 15);
        b.input.p1.select = true;
        b.input.p2.select = true;
        assert_eq!(b.read_u8(0x380000) & 15, 5);
        b.panel = Panel::Stick;
        assert_eq!(b.read_u8(0x380000) & 15, 0);
    }

    #[test]
    fn selected_mahjong_rows_share_active_low_bus() {
        let mut m = super::super::tests::demo();
        let b = &mut m.bus;
        b.panel = Panel::Mahjong;
        b.input.mahjong = [0x42, 4, 0xf0];
        assert_eq!(b.read_u8(0x300001), 0xfb);
        assert_eq!(b.read_u8(0x300000), 0xff);
        b.write_u8(0x380001, 5);
        assert_eq!(b.read_u8(0x300000), 0xad);
        b.write_u8(0x380001, 7);
        assert_eq!(b.read_u8(0x300000), 0xa9);
    }

    #[test]
    fn splitter_switches_both_starts_and_player_ports() {
        let mut m = super::super::tests::demo();
        let b = &mut m.bus;
        b.panel = Panel::Splitter;
        b.input.p3.start = true;
        b.input.p4.left = true;
        assert_eq!(b.read_u8(0x300001), 0xfd);
        assert_eq!(b.read_u8(0x380000), 0xff);
        b.write_u8(0x380001, 4);
        assert_eq!(b.read_u8(0x340000), 0xef);
        b.write_u8(0x380001, 5);
        assert_eq!(b.read_u8(0x380000), 0xfe);
        assert_eq!(b.read_u8(0x300000), 0xdf);
        assert_eq!(b.read_u8(0x340000), 0xdb);
    }

    #[test]
    fn quadrature_inputs_wrap_and_restore_with_selector() {
        let mut m = super::super::tests::demo();
        let mut input = ArcadeInput {
            motion: [-4, 5],
            ..Default::default()
        };
        input.p1.buttons[0] = true;
        input.p2.buttons[1] = true;
        let b = &mut m.bus;
        b.panel = Panel::Dial;
        b.sample_controls(&input);
        assert_eq!(b.read_u8(0x300000), 252);
        assert_eq!(b.read_u8(0x340000), 5);
        b.write_u8(0x380001, 1);
        assert_eq!(b.read_u8(0x300000), 0x6f);
        b.panel = Panel::Trackball;
        b.counters = [0; 2];
        b.sample_controls(&input);
        assert_eq!(b.read_u8(0x300000), 251);
        assert_eq!(b.read_u8(0x340000), 0x6f);
        let state = m.save_state().unwrap();
        m.bus.write_u8(0x380001, 0);
        assert_eq!(m.bus.read_u8(0x300000), 4);
        m.bus.sample_controls(&input);
        m.load_state(&state).unwrap();
        assert_eq!(m.bus.read_u8(0x300000), 251);
    }
}
