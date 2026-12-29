//! 24-bit 68000 bus. All word-addressed storage holds host-endian u16 values.
//! Both byte lanes share the same decoding, including write-only ports.

use crate::audio::Audio;
use crate::eeprom::Eeprom;
use crate::{Board, medal::Medal, panels::Panels};
use rmame_core::{ArcadeInput, CoreError, LoadedRomSet, PlayerInput};
use rmame_m68k::Bus68k;

pub(crate) struct VideoRam {
    pub layers: [Vec<u16>; 3],
    pub ctrl: [[u16; 3]; 3],
    pub sprites: Vec<u16>,
    pub palette: Vec<u16>,
    pub regs: [u16; 0x40],
}

impl Default for VideoRam {
    fn default() -> Self {
        Self {
            layers: std::array::from_fn(|_| vec![0; 0x4000]),
            ctrl: [[0; 3]; 3],
            sprites: vec![0; 0x8000],
            palette: vec![0; 0x8000],
            regs: [0; 0x40],
        }
    }
}

#[derive(Default)]
pub(super) struct Inputs {
    pub held: [bool; 2],
    pub pulses: [u8; 2],
    ports: [u16; 2],
    dips: u16,
}

impl Inputs {
    fn player(p: PlayerInput) -> u8 {
        (p.up as u8)
            | (p.down as u8) << 1
            | (p.left as u8) << 2
            | (p.right as u8) << 3
            | (p.buttons[0] as u8) << 4
            | (p.buttons[1] as u8) << 5
            | (p.buttons[2] as u8) << 6
            | (p.start as u8) << 7
    }

    pub fn update(&mut self, board: Board, input: &ArcadeInput) {
        for (i, down) in [input.p1.coin, input.p2.coin].into_iter().enumerate() {
            self.pulses[i] = if down && !self.held[i] {
                if board.medal() { 10 } else { 6 }
            } else {
                self.pulses[i].saturating_sub(1)
            };
            self.held[i] = down;
        }
        let c1 = u16::from(self.pulses[0] != 0);
        let c2 = u16::from(self.pulses[1] != 0);
        let p1 = Self::player(input.p1);
        let p2 = Self::player(input.p2);
        self.dips = 0xfffb ^ u16::from_le_bytes([input.dip_switches[0], input.dip_switches[1]]);
        self.ports = if board.medal() {
            Medal::ports(board, input, c1, c2)
        } else if board == Board::Gaia {
            let player = |v: u8, p: PlayerInput| (v & 0x7f) | ((p.buttons[3] as u8) << 7);
            [
                !u16::from_le_bytes([player(p1, input.p1), player(p2, input.p2)]),
                !(c1 | c2 << 1
                    | (input.test as u16) << 2
                    | (input.service as u16) << 3
                    | (input.p1.start as u16) << 4
                    | (input.p2.start as u16) << 5),
            ]
        } else if board == Board::Guwange {
            [
                !u16::from_le_bytes([p1.rotate_left(1), p2.rotate_left(1)]),
                !(c1 | (c2 << 1) | (input.test as u16) << 2 | (input.service as u16) << 3),
            ]
        } else {
            let fourth = |p: PlayerInput| ((board == Board::Metmqstr && p.buttons[3]) as u16) << 10;
            [
                !(p1 as u16 | c1 << 8 | (input.test as u16) << 9 | fourth(input.p1)),
                !(p2 as u16 | c2 << 8 | (input.service as u16) << 9 | fourth(input.p2)),
            ]
        };
    }
}

// Disconnected chip select. The 68000 address bus is only 24 bits wide.
const NONE: u32 = u32::MAX;

struct Map {
    layers: [u32; 3],
    control: [u32; 3],
    work: u32,
    sprite: u32,
    video: u32,
    palette: u32,
    palette_size: u32,
    input: u32,
    eeprom: u32,
    sound: u32,
}

impl Board {
    fn map(self) -> Map {
        let base = Map {
            layers: [0x500000, 0x600000, 0x700000],
            control: [0x900000, 0xa00000, 0xb00000],
            work: 0x100000,
            sprite: 0x400000,
            video: 0x800000,
            palette: 0xc00000,
            palette_size: 0x10000,
            input: 0xd00000,
            eeprom: 0xe00000,
            sound: 0x300000,
        };
        match self {
            Self::Donpachi => Map {
                layers: [0x300000, 0x200000, 0x400000],
                control: [0x700000, 0x600000, 0x800000],
                sprite: 0x500000,
                video: 0x900000,
                palette: 0xa08000,
                palette_size: 0x1000,
                sound: 0xb00000,
                input: 0xc00000,
                eeprom: 0xd00000,
                ..base
            },
            Self::Guwange => Map {
                work: 0x200000,
                video: 0x300000,
                input: 0xd00010,
                eeprom: 0xd00011,
                sound: 0x800000,
                ..base
            },
            Self::Agallet => Map {
                layers: [0x800000, 0x880000, 0x900000],
                control: [0xa00000, 0xa80000, 0xb00000],
                work: 0x100000,
                sprite: 0x500000,
                video: 0xb80000,
                palette: 0x408000,
                palette_size: 0x4000,
                input: 0x600000,
                eeprom: 0x700000,
                sound: NONE,
            },
            Self::Hotdogst | Self::Metmqstr => {
                let mut layers = [0x880000, 0x900000, 0x980000];
                let mut control = [0xb00000, 0xb80000, 0xc00000];
                if self == Self::Metmqstr {
                    layers.reverse();
                    control.reverse();
                }
                Map {
                    layers,
                    control,
                    // Metamoqester keeps work RAM in the top half of the sprite RAM.
                    work: if self == Self::Hotdogst {
                        0x300000
                    } else {
                        NONE
                    },
                    sprite: 0xf00000,
                    video: 0xa80000,
                    palette: 0x408000,
                    palette_size: 0x1000,
                    input: 0xc80000,
                    eeprom: 0xd00000,
                    sound: NONE,
                }
            }
            b if b.takumi() => Map {
                layers: [0x100000, NONE, NONE],
                control: [0x140000, NONE, NONE],
                sprite: 0x180000,
                palette: 0x200000,
                palette_size: 0x8000,
                sound: 0x240000,
                input: 0x280000,
                eeprom: 0x28000a,
                video: if b == Self::Crusherm {
                    0x300000
                } else {
                    0x1c0000
                },
                work: if b == Self::Crusherm {
                    0x340000
                } else {
                    0x300000
                },
            },
            b if b.namco() => {
                // Four chip-select pages differ between Namco revisions.
                let [input, control, palette, video] = match b {
                    Self::Tekkencw => [4, 5, 6, 7],
                    Self::Tekkenbs => [6, 5, 4, 7],
                    Self::Tjumpman => [6, 4, 5, 7],
                    Self::Pacslot | Self::Jumbogod => [7, 5, 6, 4],
                    Self::Paceight => [5, 6, 4, 7],
                    Self::Paccarn => [4, 6, 5, 7],
                    Self::Cellage => [4, 5, 7, 6],
                    _ => unreachable!(),
                };
                Map {
                    layers: [0x300000, NONE, NONE],
                    control: [control << 20, NONE, NONE],
                    input: input << 20,
                    video: video << 20,
                    palette: palette << 20,
                    sprite: 0x200000,
                    sound: 0x800000,
                    ..base
                }
            }
            Self::Ppsatan => Map {
                work: 0x040000,
                video: 0x2c0000,
                input: 0x200000,
                eeprom: 0x200002,
                sound: 0x300000,
                ..base
            },
            Self::Gaia => Map {
                input: 0xd00010,
                eeprom: NONE,
                ..base
            },
            Self::Uopoko => Map {
                layers: [0x500000, NONE, NONE],
                control: [0x700000, NONE, NONE],
                video: 0x600000,
                palette: 0x800000,
                input: 0x900000,
                eeprom: 0xa00000,
                ..base
            },
            Self::Feveron => Map {
                layers: [0x500000, 0x600000, NONE],
                control: [0x900000, 0xa00000, NONE],
                palette: 0x708000,
                palette_size: 0x1000,
                input: 0xb00000,
                eeprom: 0xc00000,
                ..base
            },
            _ => base,
        }
    }

    pub fn sprite013(self) -> bool {
        matches!(self, Self::Esprade | Self::Guwange)
    }
}

pub(super) struct Bus {
    pub board: Board,
    map: Map,
    program: Vec<u8>,
    pub work: Vec<u16>,
    pub extra: Vec<u16>,
    pub ram: VideoRam,
    pub eeprom: Eeprom,
    pub audio: Audio,
    pub input: Inputs,
    pub medal: Medal,
    pub panels: Option<Box<Panels>>,
    pub vblank_pending: bool,
    pub startup_pending: bool,
    pub blanking: bool,
    pub toggle: bool,
    pub watchdog: u32,
}

impl Bus {
    pub fn new(board: Board, roms: &mut LoadedRomSet) -> Result<Self, CoreError> {
        let mut bus = Self {
            board,
            map: board.map(),
            program: roms.take_region("maincpu").unwrap_or_default(),
            work: vec![0; 0x8000],
            extra: vec![
                0;
                match board {
                    Board::Agallet => 0x6004,
                    Board::Gaia | Board::Metmqstr => 0xc000,
                    _ => 0x200,
                }
            ],
            ram: VideoRam::default(),
            eeprom: match roms.region("eeprom") {
                None if board.medal()
                    || matches!(board, Board::Gaia | Board::Metmqstr | Board::Ppsatan) =>
                {
                    Eeprom::default()
                }
                image => Eeprom::new(image.unwrap_or_default())?,
            }
            .timed(if board.namco() { board.main_hz() } else { 0 }),
            audio: Audio::new(board, roms),
            input: Inputs::default(),
            medal: Medal::default(),
            panels: (board == Board::Ppsatan).then(Box::default),
            vblank_pending: false,
            startup_pending: board == Board::Esprade,
            blanking: false,
            toggle: false,
            watchdog: 0,
        };
        bus.input.update(board, &ArcadeInput::default());
        Ok(bus)
    }

    pub fn reset(&mut self) {
        // Namco uses battery-backed work RAM.
        if !self.board.namco() {
            self.work.fill(0);
        }
        self.extra.fill(0);
        self.ram = VideoRam::default();
        if self.panels.is_some() {
            self.panels = Some(Box::default());
        }
        self.reset_devices();
    }

    /// The watchdog pulses the RESET line. RAM chips remain powered, including
    /// the shared sprite/work RAM used by Metamoqester during its startup test.
    pub fn reset_devices(&mut self) {
        self.eeprom.reset();
        self.audio.reset();
        self.input = Inputs::default();
        self.medal = Medal::default();
        self.input.update(self.board, &ArcadeInput::default());
        self.vblank_pending = false;
        self.startup_pending = self.board == Board::Esprade;
        self.blanking = false;
        self.toggle = false;
        self.watchdog = 0;
    }

    pub fn ipl(&self) -> u8 {
        if self.panels.as_ref().is_some_and(|panels| panels.irq) {
            return 2;
        }
        let level = if self.board.takumi() { 2 } else { 1 };
        level * u8::from(self.vblank_pending || self.startup_pending || self.audio.irq())
    }

    // Only the cause register returns meaningful data on the 013 boards.
    // Reading +4 or +6 acknowledges the individual latch on every board.
    fn cause(&mut self, offset: u32) -> u16 {
        let advanced = self.board.sprite013();
        let mut value = if advanced { 0xffff } else { 3 };
        if !advanced || offset == 0 {
            if self.vblank_pending {
                value &= !1;
            }
            if self.startup_pending {
                value &= !2;
            }
            if offset == 0 {
                value = (value & !4) | (u16::from(!self.blanking) << 2);
                if !self.toggle {
                    value &= !8;
                }
            }
        }
        match offset {
            4 => self.vblank_pending = false,
            6 => self.startup_pending = false,
            _ => {}
        }
        value
    }

    /// Resolve only regular read/write RAM here. A sub-word write must never
    /// implicitly acknowledge a peripheral by reading its register first.
    fn ram_word(&mut self, a: u32, write: bool) -> Option<&mut u16> {
        let page = a & 0xff0000;
        let index = ((a & 0xffff) >> 1) as usize;
        if page == self.map.work {
            return Some(&mut self.work[index]);
        }
        if let Some(panels) = &mut self.panels {
            return panels.ram_word(&mut self.ram, a, write);
        }
        if page == self.map.sprite && (!self.board.takumi() || index < 0x4000) {
            return Some(&mut self.ram.sprites[index]);
        }
        let pal = a.wrapping_sub(self.map.palette);
        if pal < self.map.palette_size {
            return Some(&mut self.ram.palette[(pal >> 1) as usize]);
        }

        if self.board == Board::Feveron && (0x710c00..=0x710fff).contains(&a) {
            return Some(&mut self.extra[index - 0x600]);
        }
        if self.board == Board::Agallet {
            // Discrete scratch memories at the edges of tested RAM ranges.
            let word = match a {
                0x400000..=0x407ffe => Some(index),
                0x40c000..=0x40fffe => Some(index - 0x2000),
                0x110000 => Some(0x6000),
                0x410000 => Some(0x6001),
                0x510000 => Some(0x6002),
                0x908000 => Some(0x6003),
                _ => None,
            };
            if let Some(offset) = word {
                return Some(&mut self.extra[offset]);
            }
        }
        if let Some(layer) = self.map.control.iter().position(|&base| base == page) {
            return self.ram.ctrl[layer].get_mut(index);
        }
        let layer = self.map.layers.iter().position(|&base| base == page)?;
        let index = if self.board == Board::Tjumpman && (0x2000..0x4000).contains(&index) {
            // 16x16 tile and line RAM are writable through either window.
            index - 0x2000
        } else if layer == 2 && matches!(self.board, Board::Donpachi | Board::Ddonpach) {
            if self.board == Board::Donpachi && index >= 0x4000 {
                return None;
            }
            0x2000 | (index & 0x1fff)
        } else if index >= 0x4000 && matches!(self.board, Board::Gaia | Board::Metmqstr) {
            return Some(&mut self.extra[layer * 0x4000 + index - 0x4000]);
        } else {
            index
        };
        self.ram.layers[layer].get_mut(index)
    }

    fn sound_address(&self, a: u32) -> bool {
        if self.map.sound == NONE {
            return false;
        }
        if self.board.namco() {
            return a == 0x800000
                || (a == 0x900000 && matches!(self.board, Board::Jumbogod | Board::Cellage));
        }
        if self.board == Board::Ppsatan {
            return a == self.map.sound;
        }
        let relative = a.wrapping_sub(self.map.sound);
        relative < 4
            || (self.board == Board::Donpachi && matches!(relative, 0x10..=0x13 | 0x20..=0x2f))
    }

    fn read_word(&mut self, a: u32, low_lane: bool) -> u16 {
        if (a as usize) < self.program.len() {
            return self
                .program
                .get(a as usize..a as usize + 2)
                .map_or(0xffff, |b| u16::from_be_bytes([b[0], b[1]]));
        }
        if self.board.takumi()
            && (0x100000..=0x240003).contains(&a)
            && a.wrapping_sub(self.map.video) >= 8
        {
            return 0xffff;
        }
        if self.board.namco()
            && ((a & 0xff0000) == self.map.control[0]
                || (self.board == Board::Tjumpman && (0x304000..=0x307fff).contains(&a)))
        {
            return 0xffff;
        }
        if let Some(word) = self.ram_word(a, false) {
            return *word;
        }
        let offset = a.wrapping_sub(self.map.video);
        if offset < 8 {
            return self.cause(offset);
        }
        if offset < 0x80 && self.board == Board::Donpachi {
            return 0;
        }
        if matches!(self.board, Board::Agallet | Board::Metmqstr) {
            match offset {
                0x6c => return self.audio.flags(),
                0x6e => return self.audio.response(),
                _ => {}
            }
        }
        if self.board == Board::Metmqstr && a == 0x600000 {
            self.watchdog = 0;
            return 0;
        }
        if self.board == Board::Gaia && a == 0xd00014 {
            return self.input.dips;
        }
        if let Some(panels) = &self.panels {
            match a {
                0x200000 => return (panels.system & !0x80) | (self.eeprom.output() as u16) << 7,
                0x200002 => return panels.scan(1),
                0x200004 => return panels.scan(0),
                _ => {}
            }
        }
        if self.board.medal() && a.wrapping_sub(self.map.input) < 4 {
            return self.medal.read(
                self.board,
                self.input.ports,
                self.eeprom.output(),
                ((a - self.map.input) >> 1) as usize,
            );
        }
        if a == self.map.input {
            return self.input.ports[0];
        }
        if a == self.map.input + 2 {
            let pin = if self.board == Board::Guwange {
                0x80
            } else {
                0x800
            };
            return if self.eeprom.output() {
                self.input.ports[1]
            } else {
                self.input.ports[1] & !pin
            };
        }
        if low_lane && self.sound_address(a) {
            return 0xff00 | self.audio.read(a | 1) as u16;
        }
        0xffff
    }

    fn write_word(&mut self, a: u32, value: u16, mask: u16) {
        if let Some(panels) = &mut self.panels {
            match a {
                0x200000 => {
                    if mask & 0xff00 != 0 {
                        self.audio.write(a, (value >> 8) as u8);
                    }
                    return;
                }
                0x200002 => {
                    if mask & 0xff != 0 {
                        self.eeprom.set_pins(((value >> 8) as u8) ^ 1);
                    }
                    return;
                }
                0x200004 => {
                    panels.mux = (panels.mux & !mask) | (value & mask);
                    return;
                }
                0x2c0068 => {
                    self.watchdog = 0;
                    return;
                }
                _ => {}
            }
        }
        if let Some(word) = self.ram_word(a, true) {
            *word = (*word & !mask) | (value & mask);
            return;
        }
        let offset = a.wrapping_sub(self.map.video);
        if offset < 0x80 {
            if offset == 0x68 && (self.board.sprite013() || self.board.delayed_sprites()) {
                self.watchdog = 0;
            } else if offset == 0x6e && self.board.z80() {
                self.audio.command(value);
            } else {
                let reg = &mut self.ram.regs[(offset >> 1) as usize];
                *reg = (*reg & !mask) | (value & mask);
            }
        } else if self.board == Board::Gaia && a == 0xd00014 {
            self.watchdog = 0;
        } else if (self.board.takumi() && a == 0x280008)
            || (self.board.namco() && a == 0xc00000 && mask & 0xff != 0)
        {
            self.medal.output(self.board, value, mask);
        } else if a == self.map.eeprom & !1 {
            if self.board.takumi() && mask & 0xff00 != 0 {
                self.medal.motor(value & 0x100 != 0);
                self.eeprom.set_pins((value >> 12) as u8);
            } else if self.board.namco() {
                if mask & 0xff != 0 {
                    self.eeprom.set_pins((value >> 3) as u8);
                }
            } else if self.board == Board::Guwange {
                if mask & 0xff != 0 {
                    self.eeprom.set_pins((value >> 5) as u8);
                }
            } else if mask & 0xff00 != 0 && (self.board != Board::Metmqstr || value & 0x0100 == 0) {
                self.eeprom.set_pins((value >> 9) as u8);
            }
        } else if mask & 0xff != 0 && self.sound_address(a) {
            self.audio.write(a | 1, value as u8);
        }
    }
}

impl Bus68k for Bus {
    fn acknowledge_interrupt(&mut self, level: u8) {
        if level == 2
            && let Some(panels) = &mut self.panels
        {
            panels.irq = false;
        }
    }

    fn current_ipl(&self) -> Option<u8> {
        Some(self.ipl())
    }

    fn steady(&self, addr: u32) -> bool {
        let a = addr & 0xff_ffff;
        (a as usize) < self.program.len() || a & 0xff_0000 == self.map.work
    }

    /// The command latch suspends the main CPU while the Z80 accepts the
    /// word. Sound clocks continue to run.
    #[inline]
    fn instruction_done(&mut self, _clocks: u32) -> u32 {
        if self.board.z80() {
            self.audio.take_wait_cycles()
        } else {
            0
        }
    }
    #[inline]
    fn read_u8(&mut self, addr: u32) -> u8 {
        let low = addr & 1 != 0;
        let word = self.read_word(addr & 0xfffffe, low);
        if low { word as u8 } else { (word >> 8) as u8 }
    }

    #[inline]
    fn read_u16(&mut self, addr: u32) -> u16 {
        self.read_word(addr & 0xfffffe, true)
    }

    fn write_u8(&mut self, addr: u32, value: u8) {
        let shift = if addr & 1 == 0 { 8 } else { 0 };
        self.write_word(addr & 0xfffffe, (value as u16) << shift, 0xff << shift);
    }

    fn write_u16(&mut self, addr: u32, value: u16) {
        self.write_word(addr & 0xfffffe, value, 0xffff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bus(board: Board) -> Bus {
        let mut roms = LoadedRomSet::default();
        roms.regions.insert("eeprom".into(), vec![0; 128]);
        Bus::new(board, &mut roms).unwrap()
    }

    #[test]
    fn video_ports_distinguish_acknowledgement_from_write() {
        let mut b = bus(Board::Esprade);
        b.vblank_pending = true;
        b.blanking = true;
        assert_eq!(b.current_ipl(), Some(1));
        assert_eq!(b.read_u16(0x800000), 0xfff0);
        b.write_u8(0x800005, 0x5a);
        assert_eq!(b.ram.regs[2], 0x5a);
        assert!(b.vblank_pending);
        assert_eq!(b.read_u16(0x800004), 0xffff);
        assert_eq!(b.read_u16(0x800000), 0xfff1);
        assert_eq!(b.current_ipl(), Some(1));
        b.read_u16(0x800006);
        assert_eq!(b.current_ipl(), Some(0));
        assert_eq!(b.read_u16(0x800000), 0xfff3);
    }

    #[test]
    fn word_order_and_text_mirrors_respect_physical_address_lines() {
        let mut b = bus(Board::Ddonpach);
        b.write_u8(0x700020, 0x12);
        b.write_u8(0x70c021, 0x34);
        assert_eq!(b.read_u16(0x704020), 0x1234);
        assert_eq!(b.ram.layers[2][0x2010], 0x1234);
        b.write_u16(0x708000, 0x3527);
        assert_eq!(b.read_u8(0x700001), 0x27);
        let mut dp = bus(Board::Donpachi);
        dp.write_u16(0x300000, 1);
        dp.write_u16(0x200000, 2);
        assert_eq!((dp.ram.layers[0][0], dp.ram.layers[1][0]), (1, 2));
        dp.write_u16(0x404000, 3);
        assert_eq!(dp.read_u16(0x400000), 3);
        assert_eq!(dp.read_u16(0x408000), 0xffff);
    }

    #[test]
    fn coin_contact_generates_one_six_frame_pulse_and_guwange_packs_both_players() {
        let mut b = bus(Board::Guwange);
        let mut input = ArcadeInput::default();
        input.p1.coin = true;
        input.p1.start = true;
        input.p2.right = true;
        input.p2.buttons[2] = true;
        for n in 0..10 {
            b.input.update(b.board, &input);
            assert_eq!(b.read_u16(0xd00010), !0x9001u16);
            assert_eq!(b.read_u16(0xd00012) & 1, u16::from(n >= 6));
        }
        b.input.update(b.board, &ArcadeInput::default());
        b.input.update(b.board, &input);
        assert_eq!(b.read_u16(0xd00012) & 1, 0);
        let mut std = bus(Board::Ddonpach);
        std.input.update(std.board, &input);
        assert_eq!(std.read_u16(0xd00000), !0x0180u16);
        assert_eq!(std.read_u16(0xd00002), !0x0048u16);
    }

    #[test]
    fn metamoqester_preserves_powered_sprite_ram_on_watchdog_only() {
        let mut m = bus(Board::Metmqstr);
        m.write_u16(0xf08000, 0x1234);
        m.write_u16(0x988002, 0x5678);
        m.write_u16(0x880000, 0x9abc);
        m.write_u16(0xc00000, 0xdef0);
        m.watchdog = 123;
        m.read_u16(0x600000);
        assert_eq!(m.watchdog, 0);
        m.reset_devices();
        assert_eq!(m.read_u16(0xf08000), 0x1234);
        assert_eq!(m.read_u16(0x988002), 0x5678);
        assert_eq!(m.ram.layers[2][0], 0x9abc);
        assert_eq!(m.ram.ctrl[0][0], 0xdef0);
        m.reset();
        assert_eq!(m.read_u16(0xf08000), 0);
    }

    #[test]
    fn new_arcade_board_ports_keep_the_driver_specific_fourth_button_and_start() {
        let mut pad = ArcadeInput::default();
        pad.p2.start = true;
        pad.p1.buttons[3] = true;
        pad.p2.buttons[3] = true;
        let mut g = bus(Board::Gaia);
        g.input.update(g.board, &pad);
        assert_eq!(g.read_u16(0xd00010), !0x8080);
        assert_eq!(g.read_u16(0xd00012), !0x20);
        assert_eq!(g.read_u16(0xd00014), 0xfffb);
        let mut m = bus(Board::Metmqstr);
        m.input.update(m.board, &pad);
        assert_eq!(m.read_u16(0xc80000), !0x400);
        assert_eq!(m.read_u16(0xc80002), !0x480);
    }

    #[test]
    fn takumi_uses_level_two_with_its_own_vblank_acknowledge_address() {
        for (board, base) in [(Board::Korokoro, 0x1c0000), (Board::Crusherm, 0x300000)] {
            let mut b = bus(board);
            b.vblank_pending = true;
            assert_eq!(b.ipl(), 2);
            b.read_u16(base + 4);
            assert_eq!(b.ipl(), 0);
            b.write_u16(0x100000, 0x5678);
            assert_eq!(b.ram.layers[0][0], 0x5678);
            assert_eq!(b.read_u16(0x100000), 0xffff);
            b.write_u8(0x28000a, 1);
            b.medal.clock(3_199_999, board.main_hz());
            assert_ne!(b.read_u16(0x280000) & 0x8000, 0);
            b.medal.clock(1, board.main_hz());
            assert_eq!(b.read_u16(0x280000) & 0x8000, 0);
        }
    }

    #[test]
    fn namco_battery_ram_and_ten_frame_coin_pulse_are_distinct_from_work_ram() {
        let mut b = bus(Board::Tjumpman);
        b.write_u16(0x100004, 0xf00d);
        b.write_u16(0x200004, 0xbeef);
        b.write_u16(0x304000, 0x1234);
        assert_eq!(b.read_u16(0x300000), 0x1234);
        assert_eq!(b.read_u16(0x304000), 0xffff);
        b.reset();
        assert_eq!(b.read_u16(0x100004), 0xf00d);
        assert_eq!(b.read_u16(0x200004), 0);
        let mut pad = ArcadeInput::default();
        pad.p1.coin = true;
        for frame in 0..15 {
            b.input.update(b.board, &pad);
            assert_eq!(b.read_u16(0x600002) & 64 == 0, frame < 10);
        }
        let mut cell = bus(Board::Cellage);
        for forward in [false, true] {
            pad.p1.right = forward;
            pad.p1.left = !forward;
            cell.input.update(cell.board, &pad);
            assert_eq!(cell.read_u16(0x400000) & 32 == 0, forward);
            assert_eq!(cell.read_u16(0x400002) & 32 == 0, !forward);
        }
    }

    #[test]
    fn independent_panels_and_hold_line_irq_do_not_steal_vblank() {
        let mut b = bus(Board::Ppsatan);
        for (i, base) in [0x1c0000, 0x5c0000, 0x9c0000].into_iter().enumerate() {
            b.write_u16(base + 8, i as u16 + 1);
        }
        let pad = ArcadeInput {
            touch: [Some([319, 223]), Some([0, 0])],
            ..Default::default()
        };
        let panels = b.panels.as_mut().unwrap();
        assert_eq!(panels.lower[0].sprites[4], 1);
        assert_eq!(panels.lower[1].sprites[4], 2);
        assert_eq!(b.ram.sprites[4], 3);
        panels.sample(&pad);
        panels.clock(266_667);
        b.write_u16(0x200004, 0);
        assert_eq!(b.read_u16(0x200002), 0);
        assert_eq!(b.read_u16(0x200004), 0);
        b.write_u16(0x200004, 0xffff);
        assert_eq!(b.read_u16(0x200002), 0x1040);
        assert_eq!(b.read_u16(0x200004), 0x0101);
        b.vblank_pending = true;
        assert_eq!(b.ipl(), 2);
        b.acknowledge_interrupt(2);
        assert_eq!(b.ipl(), 1);
        b.read_u16(0x2c0004);
        assert_eq!(b.ipl(), 0);
    }
}
