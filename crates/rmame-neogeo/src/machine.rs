mod chip;
mod controls;
use chip::{Chip, Wrote};
use controls::Panel;
mod rtc;
mod sealed;
mod state;
use crate::cartridge::text_banks;
use crate::video::{
    NEOGEO_HEIGHT, NEOGEO_WIDTH, TextBanks, neogeo_color_to_rgba_shadow, render_neogeo_scanline,
};
use rmame_core::{
    AUDIO_SAMPLE_RATE, ArcadeInput, ClockDivider, CoreError, Machine, MachineMetadata,
};
use rmame_m68k::{Bus68k, M68k};
use rmame_sound::Ym2610;
use rmame_z80::{BusZ80, Z80};
use rtc::Upd4990aRtc;
use sealed::Sealed;
use std::sync::Arc;

// MVS retriggerable watchdog. The board counts 3,244,030 master clocks.
const WATCHDOG_CLOCKS: u32 = 3_244_030 / 2;
// A bound for planning ahead. The slowest one takes under 200 clocks.
const LONGEST_INSTRUCTION: u32 = 256;
const M68K_HZ: u64 = 12_000_000;
const Z80_HZ: u64 = 4_000_000;
const SCANLINES_PER_FRAME: usize = 264;
const VBLANK_SCANLINE: usize = 240;
const CYCLES_PER_LINE: u32 = 384 * 2;
// Offsets from the start of VBSTART, in 12 MHz clocks (master / 2).
const VBLANK_IRQ_CLOCK: u32 = 29;
const VBLANK_RELOAD_CLOCK: u32 = 573;

#[derive(Clone)]
struct NeoGeoBus {
    panel: Panel,
    ctrl_select: u8,
    counters: [u8; 2],
    bios_rom: Arc<[u8]>,
    /// The fixed program at address zero, up to where a chip takes part in it.
    p_rom: Arc<[u8]>,
    /// The whole cartridge program: the fixed MiB, then the banks.
    bank_rom: Arc<[u8]>,
    p2_bank_offset: usize,
    sealed: Option<Sealed>,
    chip: Option<Chip>,
    /// Reads from here to $2fffff go to `chip` first.
    chip_from: usize,
    watchdog: u32,
    prefetch_addr: u32,
    use_bios_vectors: bool,
    use_bios_sfix: bool,
    sram_locked: bool,
    pal_bank: usize,
    shadow: bool,

    work_ram: Vec<u8>,
    backup_sram: Vec<u8>,
    // Independent battery-backed storage fitted on the V-Liner cartridge.
    cart_ram: Vec<u8>,
    palette_raw: Box<[[u16; 4096]; 2]>,
    palette_rgba: Box<[[[u8; 4]; 4096]; 2]>,

    // LSPC2-A2 Video & Raster Timer
    vram: Box<[u16; 0x10000]>,
    vram_addr: u16,
    vram_mod: u16,
    auto_anim_speed: u8,
    auto_anim_frame_accum: u8,
    auto_anim_counter: u8,
    auto_anim_disabled: bool,
    current_scanline: u16,
    timer_reload: u32,
    timer_counter: u64,
    timer_control: u8,
    /// Bitmask of pending M68k interrupts: bit 0 = IPL1 (VBlank), bit 1 = IPL2 (Timer), bit 2 = IPL3 (Reset)
    irq_pending_mask: u8,

    // GFX ROMs
    sfix_rom: Arc<[u8]>,
    cart_s_rom: Arc<[u8]>,
    text_banks: TextBanks,
    lo_rom: Arc<[u8]>,
    c_rom: Arc<[u8]>,

    // Inputs & NEC uPD4990A RTC
    input: ArcadeInput,
    rtc: Upd4990aRtc,

    // Z80 Sound Subsystem
    sm1_rom: Arc<[u8]>,
    cart_m_rom: Arc<[u8]>,
    z80_ram: [u8; 2048],
    z80_banks: [usize; 4], // [win0@8000(16K), win1@C000(8K), win2@E000(4K), win3@F000(2K)]
    sound_cmd_latch: u8,
    sound_pending: bool,
    sound_reply_latch: u8,
    z80_nmi_enabled: bool,
    z80_nmi_trigger: bool,
    ym2610: Ym2610,
}

impl NeoGeoBus {
    #[cold]
    fn beyond_program(&mut self, addr: usize) -> u8 {
        if let Some(chip) = &self.chip {
            return chip.low(addr, &self.bank_rom);
        }
        self.sealed.as_mut().map_or(0xff, |chip| chip.read(addr))
    }

    /// The vectors and the cartridge header.
    fn read_header(&self, a: usize) -> u8 {
        if a < 0x80 && self.use_bios_vectors && a < self.bios_rom.len() {
            return self.bios_rom[a];
        }
        if let (0x100..=0x103, Some(chip)) = (a, &self.chip)
            && let Some(words) = chip.cover()
        {
            return words[a - 0x100];
        }
        self.p_rom.get(a).copied().unwrap_or(0xff)
    }

    fn read_bank(&self, a: usize) -> u8 {
        let at = self.p2_bank_offset + (a & 0xfffff);
        match (self.bank_rom.get(at), self.bank_rom.len()) {
            (Some(&byte), _) => byte,
            (_, 0) => 0xff,
            (_, len) => self.bank_rom[at % len],
        }
    }

    #[cold]
    fn read_chip(&mut self, a: usize) -> u16 {
        let chip = self.chip.as_mut();
        chip.and_then(|c| c.read(a & 0xffffe, &self.bank_rom, &self.work_ram))
            .unwrap_or_else(|| u16::from_be_bytes([a & !1, a | 1].map(|a| self.read_bank(a))))
    }

    /// The bank latch most cartridges have.
    fn write_bank(&mut self, bank: usize) {
        if self.bank_rom.len() > 0x100000 {
            let next = (1 + bank) * 0x100000;
            self.p2_bank_offset = if next < self.bank_rom.len() {
                next
            } else {
                0x100000
            };
        }
    }

    /// False if the write is not for the chip.
    fn write_chip(&mut self, a: usize, word: u16, mask: u16) -> bool {
        let chip = self.chip.as_mut();
        match chip.map_or(Wrote::Nothing, |c| c.write(a & 0xffffe, word, mask)) {
            Wrote::Nothing => return false,
            Wrote::Taken => {}
            Wrote::Bank(at) => self.p2_bank_offset = at % self.bank_rom.len(),
        }
        true
    }

    #[inline]
    fn highest_pending_ipl(&self) -> u8 {
        if (self.irq_pending_mask & 0x04) != 0 {
            3
        } else if (self.irq_pending_mask & 0x02) != 0 {
            2
        } else if (self.irq_pending_mask & 0x01) != 0 {
            1
        } else {
            0
        }
    }

    fn encode_player_cnt(p: &rmame_core::PlayerInput) -> u8 {
        let mut b = 0xFFu8;
        if p.up {
            b &= !(1 << 0);
        }
        if p.down {
            b &= !(1 << 1);
        }
        if p.left {
            b &= !(1 << 2);
        }
        if p.right {
            b &= !(1 << 3);
        }
        if p.buttons[0] {
            b &= !(1 << 4); // A
        }
        if p.buttons[1] {
            b &= !(1 << 5); // B
        }
        if p.buttons[2] {
            b &= !(1 << 6); // C
        }
        if p.buttons[3] {
            b &= !(1 << 7); // D
        }
        b
    }

    fn encode_status_a(&self) -> u8 {
        if self.panel == Panel::Vliner {
            return 0x3f | self.rtc.status_bits();
        }
        let mut b = 0x1Fu8;
        if self.input.p1.coin {
            b &= !(1 << 0);
        }
        if self.input.p2.coin {
            b &= !(1 << 1);
        }
        if self.input.service {
            b &= !(1 << 2);
        }
        b |= self.rtc.status_bits();
        b
    }

    fn refresh_palette(&mut self) {
        for bank in 0..2 {
            for (out, &raw) in self.palette_rgba[bank]
                .iter_mut()
                .zip(&self.palette_raw[bank])
            {
                *out = neogeo_color_to_rgba_shadow(raw, self.shadow);
            }
        }
    }

    fn write_system_latch(&mut self, addr: usize) {
        match addr & 0x1f {
            0x01 | 0x11 => {
                let shadow = addr & 0x10 != 0;
                if shadow != self.shadow {
                    self.shadow = shadow;
                    self.refresh_palette();
                }
            }
            0x03 => self.use_bios_vectors = true,
            0x13 => self.use_bios_vectors = false,
            0x0B => self.use_bios_sfix = true,
            0x1B => self.use_bios_sfix = false,
            0x0D => self.sram_locked = true,
            0x1D => self.sram_locked = false,
            0x0F => self.pal_bank = 0,
            0x1F => self.pal_bank = 1,
            _ => {}
        }
    }

    fn lspc_mode_read(&self) -> u16 {
        let mut vpos = self.current_scanline + 0x100;
        if vpos >= 0x200 {
            vpos -= SCANLINES_PER_FRAME as u16;
        }
        (vpos << 7) | u16::from(self.auto_anim_counter & 7)
    }

    fn reload_timer(&mut self) {
        self.timer_counter = (u64::from(self.timer_reload) + 1) * 2;
    }

    fn tick_timer(&mut self, clocks: u64) {
        if self.timer_counter == 0 {
            return;
        }
        if self.timer_counter > clocks {
            self.timer_counter -= clocks;
            return;
        }
        if self.timer_control & 0x10 != 0 {
            self.irq_pending_mask |= 2;
        }
        let late = clocks - self.timer_counter;
        self.timer_counter = 0;
        if self.timer_control & 0x80 != 0 {
            self.reload_timer();
            self.timer_counter -= late % self.timer_counter;
        }
    }

    fn read_lspc(&self, addr: usize) -> u16 {
        match addr & 6 {
            4 => self.vram_mod,
            6 => self.lspc_mode_read(),
            _ => self.vram[self.vram_addr as usize],
        }
    }

    fn set_vram_addr(&mut self, addr: u16) {
        self.vram_addr = if addr < 0x8000 { addr } else { addr & 0x87ff };
    }

    fn write_lspc(&mut self, offset: usize, val: u16) {
        match offset & 0x0E {
            0x00 => {
                self.set_vram_addr(val);
            }
            0x02 => {
                self.vram[self.vram_addr as usize] = val;
                let next = self.vram_addr.wrapping_add(self.vram_mod);
                self.set_vram_addr((self.vram_addr & 0x8000) | (next & 0x7fff));
            }
            0x04 => {
                self.vram_mod = val;
            }
            0x06 => {
                self.auto_anim_speed = (val >> 8) as u8;
                self.auto_anim_disabled = (val & 0x08) != 0;
                self.timer_control = val as u8 & 0xf0;
            }
            0x08 => {
                self.timer_reload = (self.timer_reload & 0x0000_FFFF) | ((val as u32) << 16);
            }
            0x0A => {
                self.timer_reload = (self.timer_reload & 0xFFFF_0000) | (val as u32);
                if self.timer_control & 0x20 != 0 {
                    self.reload_timer();
                }
            }
            0x0C => {
                // IRQ Acknowledge: bit 0 = IPL3, bit 1 = IPL2 (Timer), bit 2 = IPL1 (VBlank)
                if (val & 0x01) != 0 {
                    self.irq_pending_mask &= !0x04;
                }
                if (val & 0x02) != 0 {
                    self.irq_pending_mask &= !0x02;
                }
                if (val & 0x04) != 0 {
                    self.irq_pending_mask &= !0x01;
                }
            }
            _ => {}
        }
    }
}

impl Bus68k for NeoGeoBus {
    #[inline]
    fn current_ipl(&self) -> Option<u8> {
        Some(self.highest_pending_ipl())
    }

    fn steady(&self, addr: u32) -> bool {
        matches!(addr & 0xff_ffff, 0..=0x1f_ffff | 0xc0_0000..=0xdf_ffff)
    }

    fn may_wait(&self, clocks: u32) -> bool {
        self.timer_counter == 0 || self.timer_counter > u64::from(clocks + LONGEST_INSTRUCTION)
    }

    #[inline]
    fn instruction_done(&mut self, clocks: u32) -> u32 {
        self.tick_timer(u64::from(clocks));
        if !self.bios_rom.is_empty() {
            self.watchdog += clocks;
        }
        0
    }

    fn fetch_u16(&mut self, addr: u32) -> u16 {
        let word = self.read_u16(addr);
        self.prefetch_addr = addr.wrapping_add(2) & 0x00ff_fffe;
        word
    }

    fn read_u8(&mut self, addr: u32) -> u8 {
        let a = (addr & 0x00FF_FFFF) as usize;
        match a {
            0x000000..=0x0001FF => self.read_header(a),
            0x000200..=0x0FFFFF => match self.p_rom.get(a) {
                Some(&byte) => byte,
                None => self.beyond_program(a),
            },
            0x100000..=0x1FFFFF => self.work_ram[a & 0xFFFF],
            0x200000..=0x201fff if !self.cart_ram.is_empty() => self.cart_ram[a - 0x200000],
            0x280000..=0x280001 if self.panel == Panel::Vliner => {
                if a & 1 == 0 {
                    0xff
                } else {
                    self.vliner_inputs()
                }
            }
            0x2c0000..=0x2c0001 if self.panel == Panel::Vliner => {
                if a & 1 == 0 {
                    0
                } else {
                    3
                }
            }
            0x200000..=0x2FFFFF if a >= self.chip_from => self.read_chip(a).to_be_bytes()[a & 1],
            0x200000..=0x2FFFFF => self.read_bank(a),
            0x300000..=0x31ffff => match a & 0x81 {
                0 => self.port(0),
                1 => !(self.input.dip_switches[0] | self.panel.switches()),
                0x81 => {
                    if self.input.test {
                        0
                    } else {
                        0x80
                    }
                }
                _ => 0xff,
            },
            0x320000..=0x33ffff => {
                if a & 1 == 0 {
                    self.sound_reply_latch
                } else {
                    self.encode_status_a()
                }
            }
            0x340000..=0x35ffff if a & 1 == 0 => self.port(1),
            0x380000..=0x39ffff if a & 1 == 0 => self.encode_status_b(),
            0x3c0000..=0x3dffff if a & 1 == 0 => (self.read_lspc(a) >> 8) as u8,
            // With no device driving the bus, the next instruction word
            // remains visible. Peek only in program/RAM, never reenter I/O.
            0x360000..=0x37ffff | 0x3a0000..=0x3fffff | 0xe00000..=0xffffff => {
                match self.prefetch_addr {
                    p if (self.chip_from..0x300000).contains(&(p as usize)) => {
                        self.read_bank(p as usize | a & 1)
                    }
                    0..=0x2ffffe | 0xc00000..=0xdffffe => {
                        self.read_u8(self.prefetch_addr | (addr & 1))
                    }
                    _ => 0xff,
                }
            }
            0x400000..=0x7FFFFF => {
                let idx = (a & 0x1FFE) >> 1;
                let w = self.palette_raw[self.pal_bank][idx];
                if (a & 1) == 0 {
                    (w >> 8) as u8
                } else {
                    w as u8
                }
            }
            0x800000..=0xBFFFFF => 0xFF, // Memory card slot
            0xC00000..=0xCFFFFF => {
                if !self.bios_rom.is_empty() {
                    self.bios_rom[(a - 0xC00000) % self.bios_rom.len()]
                } else {
                    0xFF
                }
            }
            0xD00000..=0xDFFFFF => self.backup_sram[a & 0xFFFF],
            _ => 0xFF,
        }
    }

    fn read_u16(&mut self, addr: u32) -> u16 {
        let a = (addr & 0x00FF_FFFE) as usize;
        // Most reads are instructions, constants and work RAM.
        let word = match a {
            0x200..=0xffffe => self.p_rom.get(a..a + 2),
            0x100000..=0x1ffffe => self.work_ram.get(a & 0xfffe..(a & 0xfffe) + 2),
            0x200000..=0x2ffffe if a < self.chip_from && self.cart_ram.is_empty() => {
                let at = self.p2_bank_offset + (a & 0xffffe);
                self.bank_rom.get(at..at + 2)
            }
            0xc00000..=0xcffffe => self.bios_rom.get(a & 0xffffe..(a & 0xffffe) + 2),
            _ => None,
        };
        if let Some(&[high, low]) = word {
            return u16::from_be_bytes([high, low]);
        }
        match a {
            0x3c0000..=0x3dfffe => self.read_lspc(a),
            0x400000..=0x7FFFFE => self.palette_raw[self.pal_bank][(a & 0x1FFE) >> 1],
            0x200000..=0x2ffffe if a >= self.chip_from => self.read_chip(a),
            _ => {
                let hi = self.read_u8(a as u32) as u16;
                let lo = self.read_u8((a + 1) as u32) as u16;
                (hi << 8) | lo
            }
        }
    }

    fn write_u8(&mut self, addr: u32, val: u8) {
        let a = (addr & 0x00FF_FFFF) as usize;
        match a {
            0x100000..=0x1FFFFF => {
                self.work_ram[a & 0xFFFF] = val;
            }
            0x200000..=0x201fff if !self.cart_ram.is_empty() => self.cart_ram[a - 0x200000] = val,
            0x200000..=0x2fffff
                if self.chip.is_some()
                    && self.write_chip(
                        a,
                        u16::from_be_bytes([val; 2]),
                        0xff00 >> (8 * (a & 1)),
                    ) => {}
            0x2FFFF0..=0x2FFFFF => self.write_bank((val & 7).into()),
            0x300000..=0x31ffff if a & 1 != 0 => self.watchdog = 0,
            0x320000..=0x33ffff if a & 1 == 0 => {
                self.sound_cmd_latch = val;
                if self.z80_nmi_enabled && !self.sound_pending {
                    self.z80_nmi_trigger = true;
                }
                self.sound_pending = true;
            }
            0x380000..=0x39ffff if a & 0x71 == 1 => self.ctrl_select = val & 0x3f,
            0x380000..=0x39ffff if a & 0x71 == 0x51 => self.rtc.write_ctrl(val),
            0x3a0000..=0x3bffff if a & 1 != 0 => self.write_system_latch(a),
            0x3c0000..=0x3dffff if a & 1 == 0 => {
                let w = ((val as u16) << 8) | (val as u16);
                self.write_lspc(a & 0x0E, w);
            }
            0x400000..=0x7FFFFF => {
                let idx = (a & 0x1FFE) >> 1;
                let cur = self.palette_raw[self.pal_bank][idx];
                let next = if (a & 1) == 0 {
                    (cur & 0x00FF) | ((val as u16) << 8)
                } else {
                    (cur & 0xFF00) | (val as u16)
                };
                self.palette_raw[self.pal_bank][idx] = next;
                self.palette_rgba[self.pal_bank][idx] =
                    neogeo_color_to_rgba_shadow(next, self.shadow);
            }
            0xD00000..=0xDFFFFF if !self.sram_locked => self.backup_sram[a & 0xFFFF] = val,
            sealed::PORT => {
                if let Some(chip) = &mut self.sealed {
                    chip.command();
                }
            }
            _ => {}
        }
    }

    fn write_u16(&mut self, addr: u32, val: u16) {
        let a = (addr & 0x00FF_FFFE) as usize;
        match a {
            0x100000..=0x1FFFFE => {
                let off = a & 0xFFFE;
                let [hi, lo] = val.to_be_bytes();
                self.work_ram[off] = hi;
                self.work_ram[off + 1] = lo;
            }
            0x200000..=0x2ffffe if self.chip.is_some() && self.write_chip(a, val, 0xffff) => {}
            0x2FFFF0..=0x2FFFFE => {
                self.write_bank((val & 7).into());
            }
            0x320000 => {
                // High byte at 0x320000 is sound command
                self.write_u8(0x320000, (val >> 8) as u8);
            }
            0x3A0000..=0x3A001E => {
                self.write_system_latch(a + 1);
            }
            0x3c0000..=0x3dfffe => {
                self.write_lspc(a & 0x0E, val);
            }
            0x400000..=0x7FFFFE => {
                let idx = (a & 0x1FFE) >> 1;
                self.palette_raw[self.pal_bank][idx] = val;
                self.palette_rgba[self.pal_bank][idx] =
                    neogeo_color_to_rgba_shadow(val, self.shadow);
            }
            0xD00000..=0xDFFFFE => {
                if !self.sram_locked {
                    let off = a & 0xFFFE;
                    let [hi, lo] = val.to_be_bytes();
                    self.backup_sram[off] = hi;
                    self.backup_sram[off + 1] = lo;
                }
            }
            _ => {
                self.write_u8(a as u32, (val >> 8) as u8);
                self.write_u8((a + 1) as u32, val as u8);
            }
        }
    }
}

impl BusZ80 for NeoGeoBus {
    fn read_mem(&mut self, addr: u16) -> u8 {
        let rom = if addr < 0x8000 && self.use_bios_sfix && !self.sm1_rom.is_empty() {
            &self.sm1_rom
        } else if !self.cart_m_rom.is_empty() {
            &self.cart_m_rom
        } else {
            &self.sm1_rom
        };
        let rlen = rom.len();
        match addr {
            0x0000..=0x7FFF => {
                if rlen == 0 {
                    0xFF
                } else {
                    rom[(addr as usize) % rlen]
                }
            }
            0x8000..=0xBFFF => {
                if rlen == 0 {
                    0xFF
                } else {
                    let off = self.z80_banks[0] * 0x4000 + ((addr as usize) - 0x8000);
                    rom[off % rlen]
                }
            }
            0xC000..=0xDFFF => {
                if rlen == 0 {
                    0xFF
                } else {
                    let off = self.z80_banks[1] * 0x2000 + ((addr as usize) - 0xC000);
                    rom[off % rlen]
                }
            }
            0xE000..=0xEFFF => {
                if rlen == 0 {
                    0xFF
                } else {
                    let off = self.z80_banks[2] * 0x1000 + ((addr as usize) - 0xE000);
                    rom[off % rlen]
                }
            }
            0xF000..=0xF7FF => {
                if rlen == 0 {
                    0xFF
                } else {
                    let off = self.z80_banks[3] * 0x0800 + ((addr as usize) - 0xF000);
                    rom[off % rlen]
                }
            }
            0xF800..=0xFFFF => self.z80_ram[(addr as usize) - 0xF800],
        }
    }

    fn write_mem(&mut self, addr: u16, val: u8) {
        if addr >= 0xF800 {
            self.z80_ram[(addr as usize) - 0xF800] = val;
        }
    }

    fn read_io(&mut self, port: u16) -> u8 {
        match port as u8 {
            0 => {
                self.sound_pending = false;
                self.sound_cmd_latch
            }
            4..=7 => self.ym2610.read(port as u8 - 4),
            p if (8..=11).contains(&(p & 15)) => {
                self.z80_banks[3 - usize::from(p & 3)] = (port >> 8) as usize;
                0
            }
            _ => 0,
        }
    }

    fn write_io(&mut self, port: u16, val: u8) {
        match (port & 0xFF) as u8 {
            0x00 => {
                self.sound_cmd_latch = 0;
                self.sound_pending = false;
            }
            0x04..=0x07 => {
                self.ym2610.write(((port & 0xFF) - 4) as u8, val);
            }
            0x08 => {
                self.z80_nmi_trigger |= !self.z80_nmi_enabled && self.sound_pending;
                self.z80_nmi_enabled = true;
            }
            0x0C => {
                self.sound_reply_latch = val;
            }
            0x18 => {
                self.z80_nmi_enabled = false;
            }
            _ => {}
        }
    }
}

/// SNK Neo Geo MVS arcade machine.
#[derive(Clone)]
pub struct NeoGeoMachine {
    meta: &'static MachineMetadata,
    m68k: M68k,
    z80: Z80,
    bus: NeoGeoBus,
    z80_div: ClockDivider,
    audio_div: ClockDivider,
    framebuffer: Vec<u8>,
    audio_buf: Vec<i16>,
    frame_count: u64,
    main_debt: u32,
    audio_debt: u32,
}

impl NeoGeoMachine {
    // A watchdog pulse resets the CPUs and external latches. RAM, the RTC
    // and the running raster survive the pulse. Some cartridges deliberately
    // let the watchdog expire during their first power-on self-test.
    fn watchdog_reset(&mut self) {
        let b = &mut self.bus;
        b.watchdog = 0;
        b.use_bios_vectors = !b.bios_rom.is_empty();
        b.use_bios_sfix = !b.sfix_rom.is_empty();
        b.sram_locked = true;
        b.pal_bank = 0;
        if b.shadow {
            b.shadow = false;
            b.refresh_palette();
        }
        b.z80_nmi_enabled = false;
        b.z80_nmi_trigger = false;
        b.sound_pending = false;
        b.sound_cmd_latch = 0;
        b.sound_reply_latch = 0;
        b.ctrl_select = 0;
        if let Some(chip) = &mut b.sealed {
            chip.reset();
        }
        if let Some(chip) = &mut b.chip {
            chip.reset();
        }
        b.ym2610.reset();
        self.z80.reset();
        self.m68k.reset(b);
    }

    // Instruction boundaries rarely coincide with a scanline. Carry the
    // overrun to the next slice independently on each CPU. Audio and RTC use
    // board time, never the rounded-up instruction count.
    fn advance(&mut self, mut remaining: u32) {
        while remaining > 0 {
            // Host PCM phase must not change when the Z80 observes commands
            // from the 68000. Keep their interleave on the board clock.
            let clocks = remaining.min(192);
            remaining -= clocks;
            let soon = self.bus.watchdog + self.m68k.owed() + clocks + LONGEST_INSTRUCTION;
            if soon < WATCHDOG_CLOCKS {
                self.m68k.run(&mut self.bus, &mut self.main_debt, clocks);
            } else {
                self.m68k.settle(&mut self.bus, &mut self.main_debt);
                while self.main_debt < clocks {
                    let spent = self.m68k.step(&mut self.bus);
                    self.main_debt += spent;
                    self.bus.instruction_done(spent);
                    if self.bus.watchdog >= WATCHDOG_CLOCKS {
                        self.watchdog_reset();
                    }
                }
                self.main_debt -= clocks;
            }
            self.bus.rtc.tick(u64::from(clocks));
            self.advance_audio(clocks);
        }
    }

    fn advance_audio(&mut self, mut remaining: u32) {
        while remaining > 0 {
            // Render each sample before any later Z80 port writes.
            let until_sample =
                (M68K_HZ - self.audio_div.remainder()).div_ceil(AUDIO_SAMPLE_RATE as u64);
            let clocks = remaining.min(until_sample as u32);
            remaining -= clocks;
            let due = self.z80_div.step(u64::from(clocks)) as u32;
            if !self.bus.sm1_rom.is_empty() || !self.bus.cart_m_rom.is_empty() {
                while self.audio_debt < due {
                    if std::mem::take(&mut self.bus.z80_nmi_trigger) {
                        self.z80.trigger_nmi();
                    }
                    self.z80.set_irq_line(self.bus.ym2610.irq_active());
                    let spent = self.z80.step(&mut self.bus);
                    self.bus.ym2610.tick_timers(spent);
                    self.audio_debt += spent;
                }
                self.audio_debt -= due;
            }
            for _ in 0..self.audio_div.step(u64::from(clocks)) {
                let (left, right) = self.bus.ym2610.generate_sample();
                self.audio_buf.extend_from_slice(&[left, right]);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        meta: &'static MachineMetadata,
        bios_rom: Vec<u8>,
        mut p_rom: Vec<u8>,
        sfix_rom: Vec<u8>,
        cart_s_rom: Vec<u8>,
        lo_rom: Vec<u8>,
        c_rom: Vec<u8>,
        sm1_rom: Vec<u8>,
        cart_m_rom: Vec<u8>,
        adpcm_a_rom: Vec<u8>,
        adpcm_b_rom: Vec<u8>,
    ) -> Self {
        let chip = Chip::fit(meta.short_name, &cart_s_rom);
        let sealed = Sealed::fit(meta.short_name, &mut p_rom);
        let bank_rom: Arc<[u8]> = p_rom.into();
        let plain = chip.as_ref().map_or(0x100000, Chip::plain_program);
        let bus = NeoGeoBus {
            panel: Panel::for_game(meta.short_name),
            ctrl_select: 0,
            counters: [0; 2],
            bios_rom: bios_rom.into(),
            sealed,
            chip_from: chip
                .as_ref()
                .map_or(0x300000, |c| 0x200000 + c.reads_from()),
            chip,
            p_rom: if plain < 0x100000 {
                bank_rom[..plain].into()
            } else {
                bank_rom.clone()
            },
            bank_rom,
            p2_bank_offset: 0x100000,
            watchdog: 0,
            prefetch_addr: 0,
            use_bios_vectors: true,
            use_bios_sfix: true,
            sram_locked: false,
            pal_bank: 0,
            shadow: false,
            work_ram: vec![0; 0x10000],
            backup_sram: vec![0; 0x10000],
            cart_ram: if matches!(
                Panel::for_game(meta.short_name),
                Panel::Vliner | Panel::Jockey
            ) {
                vec![0; 0x2000]
            } else {
                Vec::new()
            },
            palette_raw: Box::new([[0; 4096]; 2]),
            palette_rgba: Box::new([[[0, 0, 0, 255]; 4096]; 2]),
            vram: Box::new([0; 0x10000]),
            vram_addr: 0,
            vram_mod: 1,
            auto_anim_speed: 7,
            auto_anim_frame_accum: 0,
            auto_anim_counter: 0,
            auto_anim_disabled: false,
            current_scanline: 0,
            timer_reload: 0,
            timer_counter: 0,
            timer_control: 0,
            irq_pending_mask: 0,
            sfix_rom: sfix_rom.into(),
            cart_s_rom: cart_s_rom.into(),
            text_banks: text_banks(meta.short_name),
            lo_rom: lo_rom.into(),
            c_rom: c_rom.into(),
            input: ArcadeInput::default(),
            rtc: Upd4990aRtc::default(),
            sm1_rom: sm1_rom.into(),
            cart_m_rom: cart_m_rom.into(),
            z80_ram: [0; 2048],
            z80_banks: [0x02, 0x06, 0x0E, 0x1E],
            sound_cmd_latch: 0,
            sound_pending: false,
            sound_reply_latch: 0,
            z80_nmi_enabled: false,
            z80_nmi_trigger: false,
            ym2610: Ym2610::new(adpcm_a_rom, adpcm_b_rom, AUDIO_SAMPLE_RATE),
        };

        let mut machine = Self {
            meta,
            m68k: M68k::new(),
            z80: Z80::new(),
            bus,
            z80_div: ClockDivider::new(M68K_HZ, Z80_HZ),
            audio_div: ClockDivider::new(M68K_HZ, AUDIO_SAMPLE_RATE as u64),
            framebuffer: vec![0; NEOGEO_WIDTH * NEOGEO_HEIGHT * 4],
            audio_buf: Vec::with_capacity(2048),
            frame_count: 0,
            main_debt: 0,
            audio_debt: 0,
        };
        machine.reset();
        machine
    }
}

impl Machine for NeoGeoMachine {
    fn metadata(&self) -> &MachineMetadata {
        self.meta
    }

    fn reset(&mut self) {
        self.bus.watchdog = 0;
        self.bus.prefetch_addr = 0;
        self.bus.use_bios_vectors = !self.bus.bios_rom.is_empty();
        self.bus.use_bios_sfix = !self.bus.sfix_rom.is_empty();
        self.bus.p2_bank_offset = if self.bus.bank_rom.len() > 0x100000 {
            0x100000
        } else {
            0
        };
        self.bus.sram_locked = true;
        self.bus.pal_bank = 0;
        self.bus.shadow = false;
        self.bus.palette_raw.fill([0; 4096]);
        self.bus.refresh_palette();
        self.bus.input = ArcadeInput::default();
        self.bus.current_scanline = 0;
        self.bus.timer_reload = 0;
        self.bus.timer_counter = 0;
        self.bus.timer_control = 0;
        self.bus.auto_anim_counter = 0;
        self.bus.auto_anim_frame_accum = 0;
        self.bus.auto_anim_speed = 0;
        self.bus.auto_anim_disabled = false;
        self.bus.sound_pending = false;
        self.main_debt = 0;
        self.audio_debt = 0;
        self.framebuffer.fill(0);
        self.audio_buf.clear();
        self.m68k.total_cycles = 0;
        self.bus.work_ram.fill(0);
        self.bus.vram.fill(0);
        self.bus.vram_addr = 0;
        self.bus.vram_mod = 1;
        self.bus.irq_pending_mask = if self.bus.use_bios_vectors { 4 } else { 0 };
        self.bus.z80_ram = [0; 2048];
        self.bus.z80_banks = [0x02, 0x06, 0x0E, 0x1E];
        self.bus.sound_cmd_latch = 0;
        self.bus.sound_reply_latch = 0;
        self.bus.z80_nmi_enabled = false;
        self.bus.z80_nmi_trigger = false;
        self.bus.ctrl_select = 0;
        self.bus.counters = [0; 2];
        if let Some(chip) = &mut self.bus.sealed {
            chip.reset();
        }
        self.bus.chip = Chip::fit(self.meta.short_name, &self.bus.cart_s_rom);
        self.bus.ym2610.reset();
        self.z80_div.reset();
        self.audio_div.reset();
        self.m68k.reset(&mut self.bus);
        self.z80 = Z80::new();
        self.frame_count = 0;
    }

    fn run_frame(&mut self, input: &ArcadeInput) {
        self.bus.sample_controls(input);
        for line in 0..SCANLINES_PER_FRAME {
            self.bus.current_scanline = line as u16;
            crate::video::prepare_neogeo_scanline(line, &mut self.bus.vram);
            if line == 256 {
                if self.bus.auto_anim_frame_accum == 0 {
                    self.bus.auto_anim_frame_accum = self.bus.auto_anim_speed;
                    self.bus.auto_anim_counter = self.bus.auto_anim_counter.wrapping_add(1);
                } else {
                    self.bus.auto_anim_frame_accum -= 1;
                }
            }
            if line == VBLANK_SCANLINE {
                self.advance(VBLANK_IRQ_CLOCK);
                self.bus.irq_pending_mask |= 1;
                self.advance(VBLANK_RELOAD_CLOCK - VBLANK_IRQ_CLOCK);
                if self.bus.timer_control & 0x40 != 0 {
                    self.m68k.settle(&mut self.bus, &mut self.main_debt);
                    self.bus.reload_timer();
                }
                self.advance(CYCLES_PER_LINE - VBLANK_RELOAD_CLOCK);
            } else {
                self.advance(CYCLES_PER_LINE);
            }

            let b = &self.bus;
            let (fixed, banks) = if b.use_bios_sfix || b.cart_s_rom.is_empty() {
                (&b.sfix_rom[..], TextBanks::One)
            } else {
                let written = b.chip.as_ref().and_then(Chip::text);
                (written.unwrap_or(&b.cart_s_rom), b.text_banks)
            };
            render_neogeo_scanline(
                line,
                &b.vram,
                &b.palette_rgba[b.pal_bank],
                &b.c_rom,
                fixed,
                banks,
                &b.lo_rom,
                b.auto_anim_counter,
                b.auto_anim_disabled,
                &mut self.framebuffer,
            );
        }
        self.m68k.settle(&mut self.bus, &mut self.main_debt);
        self.frame_count += 1;
    }

    fn framebuffer_rgba(&self) -> &[u8] {
        &self.framebuffer
    }

    fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.audio_buf);
    }

    fn save_state(&self) -> Result<Vec<u8>, CoreError> {
        Ok(self.encode())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), CoreError> {
        self.restore(data)
    }

    fn debug_summary(&self) -> String {
        let mut fix_text = String::new();
        for row in 2..30usize {
            let mut line = String::new();
            for col in 0..40usize {
                let t = (self.bus.vram[0x7000 + col * 32 + row] & 0xFF) as u8;
                if (0x21..=0x7E).contains(&t) {
                    line.push(t as char);
                } else {
                    line.push(' ');
                }
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                if !fix_text.is_empty() {
                    fix_text.push_str(" | ");
                }
                fix_text.push_str(trimmed);
            }
        }
        format!(
            "[{}] frame={} M68k(PC={:#08x} SR={:#06x} bios_vec={}) Z80(PC={:#06x}) cmd={:#04x}/rep={:#04x} text=\"{}\"",
            self.meta.short_name,
            self.frame_count,
            self.m68k.pc,
            self.m68k.sr,
            self.bus.use_bios_vectors,
            self.z80.pc,
            self.bus.sound_cmd_latch,
            self.bus.sound_reply_latch,
            fix_text
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmame_core::RomSetLoader;

    pub(super) fn demo() -> NeoGeoMachine {
        crate::instantiate_neogeo_machine("neogeo_demo", &RomSetLoader::new(vec![])).unwrap()
    }

    #[test]
    fn lspc_mirrors_do_not_recurse_or_consume_low_byte_writes() {
        let mut m = demo();
        let b = &mut m.bus;
        b.write_u16(0x3c0004, 1);
        b.write_u16(0x3dfff0, 0x87ff);
        b.write_u16(0x3dfff2, 0x89ab);
        assert_eq!(b.vram_addr, 0x8000);
        b.write_u16(0x3c0000, 0x87ff);
        assert_eq!(b.read_u16(0x3c0008), 0x89ab);
        assert_eq!(b.read_u16(0x3dfffa), 0x89ab);
        b.write_u8(0x3c0003, 0x55);
        assert_eq!(b.read_u8(0x3c000a), 0x89);
        b.write_u8(0x3c0002, 0x77);
        assert_eq!(b.vram[0x87ff], 0x7777);
        for (line, count) in [
            (0, 0x100),
            (239, 0x1ef),
            (255, 0x1ff),
            (256, 0xf8),
            (263, 0xff),
        ] {
            b.current_scanline = line;
            assert_eq!(b.read_u16(0x3c000e) >> 7, count);
        }
    }

    #[test]
    fn timer_reload_and_irq_acknowledge_are_independent_of_vblank() {
        let mut m = demo();
        let b = &mut m.bus;
        b.irq_pending_mask = 1;
        b.write_u16(0x3c0006, 0xb0);
        b.write_u16(0x3c000a, 3);
        b.tick_timer(7);
        assert_eq!(b.current_ipl(), Some(1));
        b.tick_timer(4);
        assert_eq!(b.timer_counter, 5);
        assert_eq!(b.current_ipl(), Some(2));
        b.write_u16(0x3c000c, 2);
        assert_eq!(b.current_ipl(), Some(1));
        b.write_u16(0x3c000c, 4);
        assert_eq!(b.current_ipl(), Some(0));
    }

    #[test]
    fn watchdog_strobe_and_expiry_preserve_ram() {
        let mut m = demo();
        m.bus.bios_rom = m.bus.p_rom.clone();
        m.bus.watchdog = WATCHDOG_CLOCKS - 1;
        m.bus.write_u8(0x31ffff, 0);
        assert_eq!(m.bus.watchdog, 0);
        m.bus.write_u8(0x3a001d, 0);
        m.bus.write_u16(0xd00004, 0x51c0);
        m.bus.write_u16(0x100006, 0x1337);
        m.bus.watchdog = WATCHDOG_CLOCKS - 1;
        m.advance(1);
        assert!(m.bus.use_bios_vectors);
        assert!(m.bus.sram_locked);
        assert_eq!(m.bus.watchdog, 0);
        assert_eq!(m.bus.read_u16(0xd00004), 0x51c0);
        assert_eq!(m.bus.read_u16(0x100006), 0x1337);
        assert_eq!(m.m68k.pc, 0x400);
    }

    #[test]
    fn nmi_is_delivered_when_a_pending_command_is_enabled() {
        let mut m = demo();
        let b = &mut m.bus;
        b.write_u16(0x320000, 0x4400);
        assert!(!b.z80_nmi_trigger);
        b.write_io(8, 0);
        assert!(std::mem::take(&mut b.z80_nmi_trigger));
        b.write_io(8, 0);
        assert!(!b.z80_nmi_trigger);
        assert_eq!(b.read_io(0), 0x44);
        b.write_u8(0x320000, 0x40);
        assert!(b.z80_nmi_trigger);
    }

    #[test]
    fn pcm_phase_does_not_move_a_command_between_cpu_slices() {
        let mut m = demo();
        // Delay MOVE.B #42,$320000 by 80 main clocks, then loop.
        m.m68k.pc = 0x100000;
        for i in 0..20 {
            m.bus.write_u16(0x100000 + 2 * i, 0x4e71);
        }
        for (i, word) in [0x13fc, 42, 0x0032, 0x0000, 0x60fe].into_iter().enumerate() {
            m.bus.write_u16(0x100028 + 2 * i as u32, word);
        }
        // Poll the latch once, echo it on the reply port, then halt.
        m.z80.reset();
        let rom = [0xdb, 0, 0xd3, 0x0c, 0x76];
        m.bus.sm1_rom = rom.into();
        m.bus.cart_m_rom = rom.into();
        let mut shifted = m.clone();
        shifted
            .audio_div
            .set_remainder(M68K_HZ - 60 * AUDIO_SAMPLE_RATE as u64)
            .unwrap();
        m.advance(192);
        shifted.advance(192);
        assert!(m.audio_buf.is_empty());
        assert_eq!(shifted.audio_buf.len(), 2);
        assert_eq!(m.bus.sound_cmd_latch, 42);
        assert_eq!(m.bus.sound_reply_latch, shifted.bus.sound_reply_latch);
        assert_eq!(m.bus.sound_pending, shifted.bus.sound_pending);
    }

    #[test]
    fn a_late_ym_write_does_not_change_an_earlier_sample() {
        let mut m = demo();
        m.z80.reset();
        // 22 NOPs then LD A,15 / OUT (5),A / HALT. The volume write
        // begins at T-state 95, between the first two sample boundaries.
        let mut rom = vec![0u8; 22];
        rom.extend([0x3e, 15, 0xd3, 5, 0x76]);
        m.bus.sm1_rom = rom.clone().into();
        m.bus.cart_m_rom = rom.into();
        m.bus.ym2610 = Ym2610::new(vec![], vec![], AUDIO_SAMPLE_RATE);
        m.bus.ym2610.write(0, 7);
        m.bus.ym2610.write(1, 0x3e); // Enable tone A
        m.bus.ym2610.write(0, 8);
        let mut split = m.clone();
        m.advance(500);
        split.advance(250);
        split.advance(250);
        assert_eq!(m.audio_buf, split.audio_buf);
        assert_eq!(&m.audio_buf[..2], &[0, 0]);
        assert_ne!(&m.audio_buf[2..], &[0, 0]);
    }

    #[test]
    fn clock_and_full_state_round_trip_into_fresh_machine() {
        let mut m = demo();
        for _ in 0..125 {
            m.run_frame(&ArcadeInput::default());
        }
        assert_eq!(m.m68k.total_cycles - u64::from(m.main_debt), 125 * 202752);
        assert_eq!(m.audio_buf.len(), 2 * 101376);
        assert_eq!(m.bus.read_u16(0x100000), 125);
        let saved = m.save_state().unwrap();
        let mut fresh = demo();
        fresh.load_state(&saved).unwrap();
        assert!(m.framebuffer == fresh.framebuffer && m.audio_buf == fresh.audio_buf);
        for _ in 0..3 {
            fresh.run_frame(&ArcadeInput::default());
            m.run_frame(&ArcadeInput::default());
        }
        assert!(m.save_state().unwrap() == fresh.save_state().unwrap());
        let mut broken = saved.clone();
        broken[80] ^= 0x80;
        let after = fresh.save_state().unwrap();
        for bad in [&broken[..], &saved[..100], b"RNEO0001", &[]] {
            assert!(fresh.load_state(bad).is_err());
            assert!(fresh.save_state().unwrap() == after);
        }
    }
}
