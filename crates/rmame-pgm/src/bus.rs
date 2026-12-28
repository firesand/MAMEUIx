//! 24-bit 68000 bus. PGM's shared sound RAM is byte-addressed from
//! both CPUs, while the video chips take word data and byte enables.
use crate::{
    protection::{Asic, Board},
    rtc::Rtc,
    sound::Sound,
    video::Video,
};
use rmame_core::{ArcadeInput, LoadedRomSet, PlayerInput};
use rmame_m68k::Bus68k;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Bus {
    code: Arc<[u8]>,
    pub asic: Option<(&'static Board, Asic)>,
    pub work: Vec<u16>,
    pub video: Video,
    pub sound: Sound,
    pub rtc: Rtc,
    pub irq: u8,
    pub line: u16,
    pub ports: [u16; 4],
    pub coin_lines: u8,
    pub meters: [u32; 4],
    /// 68000 clocks into the current slice at the next bus access.
    pub cycle: u32,
    /// Pixel clocks the sound side has already run past the slice start.
    pub ahead: u32,
}

fn player(p: &PlayerInput) -> u8 {
    let bits = [
        p.start,
        p.up,
        p.down,
        p.left,
        p.right,
        p.buttons[0],
        p.buttons[1],
        p.buttons[2],
    ];
    !bits
        .into_iter()
        .rev()
        .fold(0, |word, bit| word << 1 | u8::from(bit))
}

/// Fire buttons per joystick on CAVE's two-player boards, as assigned to each
/// set in MAME 0.289. Other sets use the four-player motherboard connectors.
fn cave_buttons(name: &str) -> Option<usize> {
    match name {
        "espgal" | "ketikd" | "ketarr" | "ketarr10" | "ketarr15" | "ketarr151" => Some(4),
        _ if name == "ddpdojp" || Board::for_set(name).is_some() => Some(3),
        _ => None,
    }
}

/// Active-low PGM connectors in P1P2, P3P4, Service and DSW order.
/// CAVE's own boards have only two joysticks and two coin lines.
pub(crate) fn switch_ports(input: &ArcadeInput, name: &str) -> [u16; 4] {
    let cave = cave_buttons(name);
    let player_count = if cave.is_some() { 2 } else { 4 };
    let pair = |a: &PlayerInput, b: &PlayerInput| u16::from_le_bytes([player(a), player(b)]);
    let mut switches = (input.test as u16) << 4 | (input.service as u16) << 5;
    let players = [&input.p1, &input.p2, &input.p3, &input.p4];
    for (i, p) in players.iter().take(player_count).enumerate() {
        switches |= (p.coin as u16) << i;
        if cave != Some(3) {
            switches |= (p.buttons[3] as u16) << (8 + i);
        }
    }
    [
        pair(&input.p1, &input.p2),
        if player_count == 2 {
            0xffff
        } else {
            pair(&input.p3, &input.p4)
        },
        !switches,
        // Keep the BIOS F2 + Reset shortcut. On the CAVE panels the Test
        // pushbutton and SW1:1 operate independently.
        u16::from(!(input.dip_switches[0] | u8::from(cave.is_none() && input.test))),
    ]
}

impl Bus {
    pub fn new(name: &str, mut roms: LoadedRomSet) -> Self {
        let mut work = vec![0; 65536];
        // MAME's factory battery file stores the 16-bit SRAM in little endian.
        if let Some(seed) = roms.region("sram") {
            for (dst, word) in work.iter_mut().zip(seed.as_chunks::<2>().0) {
                *dst = u16::from_le_bytes(*word);
            }
        }
        let mut take = |region| roms.take_region(region).unwrap_or_default();
        let mut tiles = take("igs023");
        tiles.resize(tiles.len().max(0x280000).next_multiple_of(0x80000), 0);
        let video = Video::new(tiles, take("igs023:sprcol"), take("igs023:sprmask"));
        let board = Board::for_set(name);
        let mut code = take("maincpu");
        if let Some(board) = board {
            board.decrypt(&mut code);
        }
        Self {
            code: code.into(),
            asic: board.map(|board| (board, Asic::default())),
            work,
            video,
            sound: Sound::new(take("ics")),
            rtc: Rtc::now(),
            irq: 0,
            line: 0,
            ports: [0xffff, 0xffff, 0xffff, 0xff],
            coin_lines: 0,
            meters: [0; 4],
            cycle: 0,
            ahead: 0,
        }
    }

    pub fn input(&mut self, input: &ArcadeInput, name: &str) {
        self.ports = switch_ports(input, name);
    }

    /// Companion chip and word offset, when the address falls in its window.
    fn latch(&mut self, addr: usize) -> Option<(&mut Asic, usize)> {
        let (board, asic) = self.asic.as_mut()?;
        let offset = addr.checked_sub(board.latch)?;
        (offset < 6).then_some((asic, offset >> 1))
    }

    /// Run the Z80 and ICS2115 up to this 68000 bus access. A sound command
    /// that arrives early can land on the wrong side of a driver tick, which
    /// moves the music by a whole tick while the picture stays the same.
    fn sync_sound(&mut self) {
        // The processor fetches one word ahead, so the first fetch counted here
        // is really the last of the instruction and this access is earlier.
        let now = self.cycle.saturating_sub(4) / 2;
        if now > self.ahead {
            self.sound.advance(now - self.ahead);
            self.ahead = now;
        }
    }

    pub fn end_slice(&mut self, pixels: u32) {
        if self.ahead < pixels {
            self.sound.advance(pixels - self.ahead);
        }
        self.ahead = self.ahead.saturating_sub(pixels);
    }

    /// Every bus cycle takes four clocks. The sound window needs both sides
    /// of the board at the same point in time.
    fn access(&mut self, addr: usize) {
        if matches!(addr, 0xc00000..=0xc0000f | 0xc10000..=0xc1ffff) {
            self.sync_sound();
        }
        self.cycle += 4;
    }

    fn write(&mut self, addr: usize, data: u16, mask: u16) {
        self.access(addr);
        if let Some((asic, word)) = self.latch(addr) {
            return asic.write(word, data);
        }
        let merge = |word: &mut u16| *word = (*word & !mask) | (data & mask);
        let low = mask & 255 != 0;
        match addr {
            0x800000..=0x8fffff => merge(&mut self.work[(addr >> 1) & 65535]),
            0x900000..=0x9fffff => merge(self.video.ram(addr)),
            0xa00000..=0xa013ff => merge(&mut self.video.palette[(addr - 0xa00000) >> 1]),
            0xb00000..=0xb0ffff => {
                if let Some(word) = self.video.register(addr) {
                    merge(word);
                }
            }
            0xc00002 if low => {
                self.sound.bus.latches[0] = data as u8;
                if self.sound.running {
                    self.sound.cpu.trigger_nmi();
                }
            }
            0xc00004 if low => self.sound.bus.latches[1] = data as u8,
            0xc00006 if low => self.rtc.write(data as u8),
            0xc00008 => self.sound.control(data),
            0xc0000c if low => self.sound.bus.latches[2] = data as u8,
            0xc08006 if low => {
                let rising = (data as u8) & !self.coin_lines;
                self.coin_lines = data as u8 & 15;
                for (n, value) in self.meters.iter_mut().enumerate() {
                    *value = value.wrapping_add(((rising >> n) & 1) as u32);
                }
            }
            0xc10000..=0xc1ffff => {
                let n = addr & 65535;
                if mask & 0xff00 != 0 {
                    self.sound.bus.ram[n] = (data >> 8) as u8;
                }
                if low {
                    self.sound.bus.ram[n + 1] = data as u8;
                }
            }
            _ => {}
        }
    }
}

impl Bus68k for Bus {
    const AUTOVECTORS_WAIT_FOR_E: bool = true;

    fn steady(&self, addr: u32) -> bool {
        matches!(addr & 0xff_ffff, 0..=0x3f_ffff | 0x80_0000..=0x8f_ffff)
    }

    #[inline]
    fn instruction_at(&mut self, clock: u32) {
        self.cycle = clock;
    }

    fn read_u8(&mut self, addr: u32) -> u8 {
        // The RTC is strobed only on the low lane.
        if addr & 0xffffff == 0xc00006 {
            self.access(0xc00006);
            return 0;
        }
        let value = self.read_u16(addr & 0xfffffe);
        if addr & 1 == 0 {
            (value >> 8) as u8
        } else {
            value as u8
        }
    }

    fn read_u16(&mut self, addr: u32) -> u16 {
        let a = (addr & 0xfffffe) as usize;
        self.access(a);
        match a {
            0x400000..=0x5fffff if let Some((asic, word)) = self.latch(a) => asic.read(word),
            0x000000..=0x5fffff => {
                if a + 1 < self.code.len() {
                    u16::from_be_bytes([self.code[a], self.code[a + 1]])
                } else {
                    0
                }
            }
            0x800000..=0x8fffff => self.work[(a >> 1) & 65535],
            0x900000..=0x9fffff => *self.video.ram(a),
            0xa00000..=0xa013ff => self.video.palette[(a - 0xa00000) >> 1],
            0xb07000 => self.line,
            0xb00000..=0xb0ffff => self.video.register(a).copied().unwrap_or(0),
            0xc00002 => self.sound.bus.latches[0] as u16,
            0xc00004 => self.sound.bus.latches[1] as u16,
            0xc00006 => self.rtc.read() as u16,
            0xc0000c => self.sound.bus.latches[2] as u16,
            0xc08000..=0xc08007 => self.ports[(a - 0xc08000) >> 1],
            0xc10000..=0xc1ffff => {
                let n = a & 65535;
                u16::from_be_bytes([self.sound.bus.ram[n], self.sound.bus.ram[n + 1]])
            }
            _ => 0,
        }
    }

    fn write_u8(&mut self, addr: u32, data: u8) {
        let a = (addr & 0xfffffe) as usize;
        if addr & 1 == 0 {
            self.write(a, (data as u16) << 8, 0xff00);
        } else {
            self.write(a, data as u16, 255);
        }
    }
    fn write_u16(&mut self, addr: u32, data: u16) {
        self.write((addr & 0xfffffe) as usize, data, 0xffff);
    }

    fn current_ipl(&self) -> Option<u8> {
        Some(if self.irq & 0x40 != 0 {
            6
        } else if self.irq & 0x10 != 0 {
            4
        } else {
            0
        })
    }
    fn acknowledge_interrupt(&mut self, level: u8) {
        self.irq &= !(1 << level);
    }
    fn reset_peripherals(&mut self) {
        self.irq = 0;
        if let Some((_, asic)) = &mut self.asic {
            *asic = Asic::default();
        }
        self.sound.control(0);
        self.rtc.reset_serial();
    }
}

#[cfg(test)]
mod switch_tests {
    use super::*;

    #[test]
    fn shooter_controls_match_native_p1p2_and_service_ports() {
        const IDLE: [u16; 4] = [0xffff, 0xffff, 0xffff, 0x00ff];
        for (name, buttons) in [
            ("ket", 3),
            ("ketarrs151", 3),
            ("ketarrf", 3),
            ("ddp3", 3),
            ("ddpdojblk", 3),
            ("ddpdojp", 3),
            ("espgal", 4),
            ("ketikd", 4),
            ("ketarr", 4),
        ] {
            for player in 0..2 {
                // MAME 0.289 P1P2: Start, Up, Down, Left, Right, A, B, C.
                for line in 0..10 {
                    let mut pad = ArcadeInput::default();
                    let p = if player == 0 {
                        &mut pad.p1
                    } else {
                        &mut pad.p2
                    };
                    match line {
                        0 => p.start = true,
                        1 => p.up = true,
                        2 => p.down = true,
                        3 => p.left = true,
                        4 => p.right = true,
                        5..=8 => p.buttons[line - 5] = true,
                        _ => p.coin = true,
                    }
                    let mut expected = IDLE;
                    match line {
                        0..=7 => expected[0] &= !(1 << (8 * player + line)),
                        8 if buttons == 4 => expected[2] &= !(0x100 << player),
                        9 => expected[2] &= !(1 << player),
                        _ => {}
                    }
                    assert_eq!(switch_ports(&pad, name), expected);
                }
            }
        }
    }

    #[test]
    fn test_service_and_sw1_are_independent() {
        let mut pad = ArcadeInput {
            test: true,
            ..Default::default()
        };
        assert_eq!(switch_ports(&pad, "espgal"), [0xffff, 0xffff, 0xffef, 0xff]);
        assert_eq!(switch_ports(&pad, "ket"), [0xffff, 0xffff, 0xffef, 0xff]);
        assert_eq!(switch_ports(&pad, "pgm"), [0xffff, 0xffff, 0xffef, 0xfe]);
        pad.test = false;
        pad.service = true;
        assert_eq!(switch_ports(&pad, "espgal"), [0xffff, 0xffff, 0xffdf, 0xff]);
        pad.service = false;
        pad.dip_switches[0] = 1;
        assert_eq!(switch_ports(&pad, "espgal"), [0xffff, 0xffff, 0xffff, 0xfe]);
    }

    #[test]
    fn two_player_cabinets_isolate_unused_lines_during_simultaneous_input() {
        let mut pad = ArcadeInput::default();
        pad.p1.up = true;
        pad.p1.right = true;
        pad.p1.buttons[0] = true;
        pad.p2.down = true;
        pad.p2.left = true;
        pad.p2.buttons[3] = true;
        pad.p3.start = true;
        pad.p4.coin = true;
        pad.p4.buttons[3] = true;
        assert_eq!(switch_ports(&pad, "ket"), [0xf3cd, 0xffff, 0xffff, 0xff]);
        assert_eq!(switch_ports(&pad, "espgal"), [0xf3cd, 0xffff, 0xfdff, 0xff]);
        for name in ["pgm", "ketbl", "espgalbl", "ddpdojblkbl", "ddp2"] {
            assert_eq!(switch_ports(&pad, name), [0xf3cd, 0xfffe, 0xf5f7, 0xff]);
        }
    }
}
