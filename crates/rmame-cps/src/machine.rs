mod state;

use crate::board::{CpsBoardConfig, GfxMapperKind};
use crate::video::{CPS_HEIGHT, CPS_WIDTH, refresh_palette, render_cps_frame};
use rmame_core::eeprom::Eeprom;
use rmame_core::{
    AUDIO_SAMPLE_RATE, ArcadeInput, ClockDivider, CoreError, Machine, MachineMetadata,
};
use rmame_m68k::{Bus68k, M68k};
use rmame_sound::{Oki6295, QSound, Ym2151};
use rmame_z80::{BusZ80, Z80};
use std::sync::Arc;

const SCANLINES_PER_FRAME: usize = 262;
const VBLANK_SCANLINE: usize = 240;
const PIXEL_HZ: u64 = 8_000_000;
const LINE_TICKS: u64 = 512;
const FRAME_TICKS: u64 = LINE_TICKS * SCANLINES_PER_FRAME as u64;
const OBJ_BYTES: usize = 0x800;
const QSOUND_IRQ_CYCLES: u32 = 32_000; // 8 MHz sound CPU at 250 Hz

/// Shared hardware bus state manipulated by both the M68000 and the Z80.
#[derive(Clone)]
struct CpsHardwareBus {
    board: CpsBoardConfig,
    /// Decrypted M68000 instruction stream ROM (used for `fetch_u16` on CPS-2; identical to `prog_rom` on CPS-1).
    opcode_rom: Arc<[u8]>,
    /// Data-space M68000 Program ROM (`0x000000..=0x3FFFFF`).
    prog_rom: Arc<[u8]>,
    /// 64-bit interleaved planar GFX ROM.
    gfx_rom: Arc<[u8]>,
    /// 192 KB CPS GFX RAM (`0x900000..=0x92FFFF`).
    gfx_ram: Vec<u8>,
    /// 64 KB M68000 System Work RAM (`0xFF0000..=0xFFFFFF`).
    work_ram: Vec<u8>,
    /// CPS-2 dedicated banked Object RAM (`2` banks × `8 KB` at `0x708000..=0x709FFF`).
    cps2_obj_ram: [Vec<u8>; 2],
    cps2_obj_bank: usize,
    cps2_output: [u16; 6],
    /// CPS-2 active displayed object bank snapshot (`8 KB`).
    cps2_displayed_obj: Vec<u8>,
    /// CPS-A-01 registers (`0x800100..=0x80013E`).
    cps_a_regs: [u16; 32],
    /// CPS-B registers at 0x800140 on CPS-1.
    cps_b_regs: [u16; 32],
    /// Hardware 16x16 multiplier inputs.
    mult_a: u16,
    mult_b: u16,
    /// Decoded 3072-entry RGBA8 palette cache (6 pages × 32 palettes × 16 pens).
    palette_raw: Box<[u16; 3072]>,
    palette_rgba: Box<[[u8; 4]; 3072]>,
    vblank_pending: bool,
    sprite_latch: [u8; OBJ_BYTES],
    /// Current frame cabinet inputs.
    input: ArcadeInput,
    /// CPS-1 M68000 -> Z80 sound command latches.
    sound_latch1: u8,
    sound_latch2: u8,
    /// Two independent 4 KiB Z80 windows. Only the first is shared with the 68000.
    qsound_shared_ram: Vec<u8>,
    /// CPS-2 board-local nonvolatile settings.
    eeprom: Eeprom,
    /// CPS-B-21 nine-bit line counters, reloaded from B registers 0x10, 0x12.
    raster_counter: [u16; 2],
    raster_pending: bool,
    // Z80 side
    z80_rom: Arc<[u8]>,
    z80_ram: [u8; 2048],
    z80_bank: usize,
    ym2151: Ym2151,
    oki6295: Oki6295,
    qsound: QSound,
}

impl CpsHardwareBus {
    fn encode_in1_p1_p2(&self) -> u16 {
        let enc_player = |p: &rmame_core::PlayerInput| -> u8 {
            let mut b = 0xFFu8;
            if p.right {
                b &= !(1 << 0);
            }
            if p.left {
                b &= !(1 << 1);
            }
            if p.down {
                b &= !(1 << 2);
            }
            if p.up {
                b &= !(1 << 3);
            }
            if p.buttons[0] {
                b &= !(1 << 4);
            }
            if p.buttons[1] {
                b &= !(1 << 5);
            }
            if p.buttons[2] {
                b &= !(1 << 6);
            }
            if self.board.is_cps2 && p.buttons[3] {
                b &= !(1 << 7);
            }
            b
        };
        let p1 = enc_player(&self.input.p1) as u16;
        let p2 = enc_player(&self.input.p2) as u16;
        (p2 << 8) | p1
    }

    fn encode_in0_system(&self) -> u8 {
        let mut b = 0xFFu8;
        if self.input.p1.coin {
            b &= !(1 << 0);
        }
        if self.input.p2.coin {
            b &= !(1 << 1);
        }
        if self.input.service {
            b &= !(1 << 2);
        }
        if self.input.p1.start {
            b &= !(1 << 4);
        }
        if self.input.p2.start {
            b &= !(1 << 5);
        }
        if self.input.test {
            b &= !(1 << 6);
        }
        b
    }

    fn write_serial_port(&mut self, upper: u8) {
        // Bits 14, 13 and 12 on the upper bus lane drive CS, CLK and DI.
        let cs = (upper >> 6) & 1;
        let clk = (upper >> 5) & 1;
        let di = (upper >> 4) & 1;
        self.eeprom.set_pins(cs | (clk << 1) | (di << 2));
    }

    fn cps2_system(&self) -> u16 {
        let i = self.input;
        let pressed = (u16::from(i.test) << 1)
            | (u16::from(i.service) << 2)
            | (u16::from(i.p1.start) << 8)
            | (u16::from(i.p2.start) << 9)
            | (u16::from(i.p1.coin) << 12)
            | (u16::from(i.p2.coin) << 13);
        (!pressed & 0xfffe) | u16::from(self.eeprom.output())
    }

    fn encode_in2_extra_kicks(&self) -> u16 {
        let mut lo = 0xFFu8;
        if self.input.p1.buttons[3] {
            lo &= !(1 << 0);
        }
        if self.input.p1.buttons[4] {
            lo &= !(1 << 1);
        }
        if self.input.p1.buttons[5] {
            lo &= !(1 << 2);
        }
        if self.input.p2.buttons[3] {
            lo &= !(1 << 4);
        }
        if self.input.p2.buttons[4] {
            lo &= !(1 << 5);
        }
        if self.input.p2.buttons[5] {
            lo &= !(1 << 6);
        }
        0xFF00 | (lo as u16)
    }

    // The front end supplies switch toggles relative to each cabinet's
    // normal settings. The lower data lane is unconnected on these inputs.
    fn dip_word(&self, bank: usize) -> u16 {
        let defaults = match self.board.mapper {
            GfxMapperKind::Dm620 => [0xff, 0xfd, 0xff],
            GfxMapperKind::S224b => [0xff, 0xf4, 0x9f],
            GfxMapperKind::Stf29 | GfxMapperKind::Yi24b => [0xff, 0xfc, 0x9f],
            _ => [0xff; 3],
        };
        u16::from_be_bytes([defaults[bank] ^ self.input.dip_switches[bank], 0xff])
    }

    fn write_cps_a(&mut self, addr: usize, val: u16) {
        let index = (addr & 0x3e) >> 1;
        self.cps_a_regs[index] = val;
        if index == 5 {
            refresh_palette(
                &self.gfx_ram,
                &self.cps_a_regs,
                self.cps_b_regs[usize::from(self.board.pal_ctrl_reg) / 2],
                &mut self.palette_raw,
                &mut self.palette_rgba,
            );
        }
    }

    fn write_cps_reg(&mut self, reg_byte_offset: u8, val: u16) {
        let off = reg_byte_offset & 0x3E;
        let idx = (off / 2) as usize;
        self.cps_b_regs[idx] = val;

        if let Some([m0, m1, _, _]) = self.board.mult_regs {
            if off == m0 {
                self.mult_a = val;
            } else if off == m1 {
                self.mult_b = val;
            }
        }
        if self.board.is_cps2 && matches!(off, 0x10 | 0x12) && val & 0x8000 != 0 {
            self.raster_counter[idx & 1] = val & 0x1ff;
        }
    }

    fn read_cps_reg(&self, reg_byte_offset: u8) -> u16 {
        let off = reg_byte_offset & 0x3E;
        if let Some((id_off, id_val)) = self.board.cpsb_id
            && off == id_off
        {
            return id_val;
        }
        if let Some([_, _, r_lo, r_hi]) = self.board.mult_regs {
            let prod = (self.mult_a as u32) * (self.mult_b as u32);
            if off == r_lo {
                return prod as u16;
            }
            if off == r_hi {
                return (prod >> 16) as u16;
            }
        }
        if self.board.is_cps2 && matches!(off, 0x10 | 0x12) {
            return self.raster_counter[usize::from(off / 2) & 1];
        }
        self.cps_b_regs[(off / 2) as usize]
    }
}

impl Bus68k for CpsHardwareBus {
    fn current_ipl(&self) -> Option<u8> {
        Some((u8::from(self.vblank_pending) << 1) | (u8::from(self.raster_pending) << 2))
    }

    fn acknowledge_interrupt(&mut self, _level: u8) {
        // Both IPL lines clear on the same interrupt-acknowledge cycle.
        self.vblank_pending = false;
        self.raster_pending = false;
    }

    #[inline]
    fn fetch_u16(&mut self, addr: u32) -> u16 {
        let a = (addr & 0x00FF_FFFE) as usize;
        if a + 1 < self.opcode_rom.len() {
            return u16::from_be_bytes([self.opcode_rom[a], self.opcode_rom[a + 1]]);
        }
        self.read_u16(addr)
    }

    fn steady(&self, addr: u32) -> bool {
        matches!(addr & 0xff_ffff, 0..=0x3f_ffff | 0xff_0000..=0xff_ffff)
    }

    fn read_u8(&mut self, addr: u32) -> u8 {
        let a = (addr & 0x00FF_FFFF) as usize;
        match a {
            0x000000..=0x3FFFFF => {
                if a < self.prog_rom.len() {
                    self.prog_rom[a]
                } else {
                    0xFF
                }
            }
            0x400000..=0x40000b if self.board.is_cps2 => {
                self.cps2_output[(a & 0xf) / 2].to_be_bytes()[a & 1]
            }
            0x618000..=0x619FFF if self.board.has_qsound => {
                // QSound shared RAM is mapped on odd bytes (or mirrored 16-bit -> 8-bit)
                let idx = ((a - 0x618000) >> 1) & 0x0FFF;
                if (a & 1) == 1 {
                    self.qsound_shared_ram[idx]
                } else {
                    0xFF
                }
            }
            0x708000..=0x70FFFF if self.board.is_cps2 => {
                let off = (a - 0x708000) & 0x1FFF;
                self.cps2_obj_ram[self.cps2_obj_bank ^ 1][off]
            }
            0x800000..=0x8001FF => {
                let w = self.read_u16((addr & !1) & 0x00FF_FFFF);
                if (a & 1) == 0 {
                    (w >> 8) as u8
                } else {
                    w as u8
                }
            }
            0x804000..=0x8041FF if self.board.is_cps2 => {
                let w = self.read_u16((addr & !1) & 0x00FF_FFFF);
                if (a & 1) == 0 {
                    (w >> 8) as u8
                } else {
                    w as u8
                }
            }
            0x900000..=0x9FFFFF => {
                let off = (a - 0x900000) % 0x30000;
                self.gfx_ram[off]
            }
            0xFF0000..=0xFFFFFF => self.work_ram[a - 0xFF0000],
            _ => 0xFF,
        }
    }

    fn read_u16(&mut self, addr: u32) -> u16 {
        let a = (addr & 0x00FF_FFFE) as usize;
        match a {
            0x000000..=0x3FFFFF => {
                if a + 1 < self.prog_rom.len() {
                    u16::from_be_bytes([self.prog_rom[a], self.prog_rom[a + 1]])
                } else {
                    0xFFFF
                }
            }
            0x400000..=0x40000a if self.board.is_cps2 => self.cps2_output[(a & 0xf) / 2],
            0x618000..=0x619FFE if self.board.has_qsound => {
                let idx = ((a - 0x618000) >> 1) & 0x0FFF;
                0xFF00 | (self.qsound_shared_ram[idx] as u16)
            }
            0x708000..=0x70FFFE if self.board.is_cps2 => {
                let off = (a - 0x708000) & 0x1FFE;
                let bank = &self.cps2_obj_ram[self.cps2_obj_bank ^ 1];
                u16::from_be_bytes([bank[off], bank[off + 1]])
            }
            0x800000..=0x800007 | 0x800010..=0x800017 => self.encode_in1_p1_p2(),
            0x800018 if !self.board.is_cps2 => u16::from_be_bytes([self.encode_in0_system(), 0xff]),
            0x80001a..=0x80001e if !self.board.is_cps2 => self.dip_word((a - 0x80001a) / 2),
            0x800100..=0x80013e => 0xffff,
            0x800018 => {
                let s = self.encode_in0_system() as u16;
                (s << 8) | s
            }
            0x80001A => {
                // DIP Switch A: active-low (0xFF = standard 1C/1C, normal difficulty)
                let d = !self.input.dip_switches[0] as u16;
                (d << 8) | d
            }
            0x80001C => {
                // DIP Switch B
                let d = !self.input.dip_switches[1] as u16;
                (d << 8) | d
            }
            0x80001E => {
                // DIP Switch C: enable Demo Sounds by default (~0x20 or 0xDF / 0xFF)
                let d = (!self.input.dip_switches[2]) as u16;
                (d << 8) | d
            }
            0x800020 | 0x800176 | 0x800178 if !self.board.is_cps2 => self.encode_in2_extra_kicks(),
            0x800140..=0x80017e => self.read_cps_reg((a & 0x3E) as u8),
            // CPS-2 I/O Ports (`0x804000..0x8041FF`)
            0x804000 if self.board.is_cps2 => self.encode_in1_p1_p2(),
            0x804010 if self.board.is_cps2 => self.encode_in2_extra_kicks(),
            0x804020 if self.board.is_cps2 => self.cps2_system(),
            0x804030 if self.board.is_cps2 => 0xe021,
            0x804140..=0x80417e if self.board.is_cps2 => self.read_cps_reg((a & 0x3e) as u8),
            0x900000..=0x9FFFFE => {
                let off = (a - 0x900000) % 0x30000;
                let off2 = (off + 1) % 0x30000;
                u16::from_be_bytes([self.gfx_ram[off], self.gfx_ram[off2]])
            }
            0xFF0000..=0xFFFFFE => {
                let off = a - 0xFF0000;
                u16::from_be_bytes([self.work_ram[off], self.work_ram[off + 1]])
            }
            _ => 0xFFFF,
        }
    }

    fn write_u8(&mut self, addr: u32, val: u8) {
        let a = (addr & 0x00FF_FFFF) as usize;
        match a {
            0x400000..=0x40000b if self.board.is_cps2 => {
                let index = (a & 0xf) / 2;
                let mut bytes = self.cps2_output[index].to_be_bytes();
                bytes[a & 1] = val;
                self.cps2_output[index] = u16::from_be_bytes(bytes);
            }
            0x618000..=0x619FFF if self.board.has_qsound => {
                let idx = ((a - 0x618000) >> 1) & 0x0FFF;
                if (a & 1) == 1 {
                    self.qsound_shared_ram[idx] = val;
                }
            }
            0x700000..=0x701fff | 0x708000..=0x70ffff if self.board.is_cps2 => {
                let bank = self.cps2_obj_bank ^ ((a >> 15) & 1);
                self.cps2_obj_ram[bank][a & 0x1fff] = val;
            }
            0x804100..=0x80417f if self.board.is_cps2 => self.write_u8(addr - 0x4000, val),
            0x800100..=0x80013f => {
                let mut data = self.cps_a_regs[(a & 0x3e) >> 1].to_be_bytes();
                data[a & 1] = val;
                self.write_cps_a(a, u16::from_be_bytes(data));
            }
            0x800180..=0x800187 => {
                self.sound_latch1 = val;
            }
            0x800188..=0x80018f if a & 1 != 0 => {
                self.sound_latch2 = val;
            }
            0x800140..=0x80017F => {
                let cur = self.cps_b_regs[(a & 0x3E) / 2];
                let next = if (a & 1) == 0 {
                    (cur & 0x00FF) | ((val as u16) << 8)
                } else {
                    (cur & 0xFF00) | (val as u16)
                };
                self.write_cps_reg((a & 0x3E) as u8, next);
            }
            0x804040 if self.board.is_cps2 => self.write_serial_port(val),
            0x8040E1 if self.board.is_cps2 => {
                self.cps2_obj_bank = (val & 1) as usize;
            }
            0x900000..=0x9FFFFF => {
                let off = (a - 0x900000) % 0x30000;
                self.gfx_ram[off] = val;
            }
            0xFF0000..=0xFFFFFF => {
                self.work_ram[a - 0xFF0000] = val;
            }
            _ => {}
        }
    }

    fn write_u16(&mut self, addr: u32, val: u16) {
        let a = (addr & 0x00FF_FFFE) as usize;
        match a {
            0x400000..=0x40000a if self.board.is_cps2 => self.cps2_output[(a & 0xf) / 2] = val,
            0x618000..=0x619FFE if self.board.has_qsound => {
                let idx = ((a - 0x618000) >> 1) & 0x0FFF;
                self.qsound_shared_ram[idx] = val as u8;
            }
            0x700000..=0x701ffe | 0x708000..=0x70fffe if self.board.is_cps2 => {
                let bank = self.cps2_obj_bank ^ ((a >> 15) & 1);
                self.cps2_obj_ram[bank][a & 0x1ffe..][..2].copy_from_slice(&val.to_be_bytes());
            }
            0x804100..=0x80417e if self.board.is_cps2 => self.write_u16(addr - 0x4000, val),
            0x800100..=0x80013e => self.write_cps_a(a, val),
            0x800140..=0x80017e => self.write_cps_reg((a & 0x3e) as u8, val),
            0x800180..=0x800186 => {
                self.sound_latch1 = (val & 0xFF) as u8;
            }
            0x800188..=0x80018e => {
                self.sound_latch2 = (val & 0xFF) as u8;
            }
            0x804040 if self.board.is_cps2 => self.write_serial_port((val >> 8) as u8),
            0x8040e0 if self.board.is_cps2 => self.cps2_obj_bank = usize::from(val & 1),
            0x900000..=0x9FFFFE => {
                let off = (a - 0x900000) % 0x30000;
                let off2 = (off + 1) % 0x30000;
                let [hi, lo] = val.to_be_bytes();
                self.gfx_ram[off] = hi;
                self.gfx_ram[off2] = lo;
            }
            0xFF0000..=0xFFFFFE => {
                let off = a - 0xFF0000;
                let [hi, lo] = val.to_be_bytes();
                self.work_ram[off] = hi;
                self.work_ram[off + 1] = lo;
            }
            _ => {}
        }
    }
}

impl BusZ80 for CpsHardwareBus {
    fn read_mem(&mut self, addr: u16) -> u8 {
        if self.board.has_qsound {
            // CPS-2 / QSound 8 MHz Z80 memory map
            match addr {
                0x0000..=0x7FFF => self.z80_rom.get(addr as usize).copied().unwrap_or(0xFF),
                0x8000..=0xBFFF => {
                    let off = 0x8000 + self.z80_bank * 0x4000 + ((addr as usize) - 0x8000);
                    if off < self.z80_rom.len() {
                        self.z80_rom[off]
                    } else {
                        self.z80_rom
                            .get(addr as usize % self.z80_rom.len().max(1))
                            .copied()
                            .unwrap_or(0xFF)
                    }
                }
                0xC000..=0xCFFF => self.qsound_shared_ram[(addr as usize) - 0xC000],
                0xd007 => self.qsound.read_status(),
                0xF000..=0xFFFF => self.qsound_shared_ram[(addr as usize) - 0xE000],
                _ => 0xFF,
            }
        } else {
            // Standard CPS-1 3.579545 MHz Z80 memory map
            match addr {
                0x0000..=0x7FFF => self.z80_rom.get(addr as usize).copied().unwrap_or(0xFF),
                0x8000..=0xBFFF => {
                    let base = 0x8000 + (self.z80_bank & 1) * 0x4000;
                    let off = base + ((addr as usize) - 0x8000);
                    self.z80_rom.get(off).copied().unwrap_or(0xFF)
                }
                0xD000..=0xD7FF => self.z80_ram[(addr as usize) - 0xD000],
                0xF001 => self.ym2151.read_status(),
                0xF002 => 0xf0 | self.oki6295.read_status(),
                0xF008 => self.sound_latch1,
                0xF00A => self.sound_latch2,
                _ => 0xFF,
            }
        }
    }

    fn write_mem(&mut self, addr: u16, val: u8) {
        if self.board.has_qsound {
            match addr {
                0xC000..=0xCFFF => {
                    self.qsound_shared_ram[(addr as usize) - 0xC000] = val;
                }
                0xD000 => self.qsound.write_data_hi(val),
                0xD001 => self.qsound.write_data_lo(val),
                0xD002 => self.qsound.write_cmd(val),
                0xD003 => {
                    self.z80_bank = (val & 0x0F) as usize;
                }
                0xF000..=0xFFFF => {
                    self.qsound_shared_ram[(addr as usize) - 0xE000] = val;
                }
                _ => {}
            }
        } else {
            match addr {
                0xD000..=0xD7FF => {
                    self.z80_ram[(addr as usize) - 0xD000] = val;
                }
                0xF000 => self.ym2151.write_addr(val),
                0xF001 => self.ym2151.write_data(val),
                0xF002 => self.oki6295.write_command(val),
                0xF004 => {
                    self.z80_bank = (val & 1) as usize;
                }
                0xF006 => {
                    self.oki6295.set_pin7((val & 1) != 0);
                }
                _ => {}
            }
        }
    }
}

/// CPU, sound and video state for a Capcom board.
#[derive(Clone)]
pub struct CpsMachine {
    meta: &'static MachineMetadata,
    m68k: M68k,
    z80: Z80,
    bus: CpsHardwareBus,
    m68k_div: ClockDivider,
    main_debt: u32,
    sound_debt: u32,
    raster: Vec<u8>,
    z80_div: ClockDivider,
    audio_div: ClockDivider,
    qsound_z80_irq_accum: u32,
    framebuffer: Vec<u8>,
    audio_buf: Vec<i16>,
    frame_count: u64,
}

impl CpsMachine {
    pub fn new(
        meta: &'static MachineMetadata,
        board: CpsBoardConfig,
        opcode_rom: Vec<u8>,
        prog_rom: Vec<u8>,
        gfx_rom: Vec<u8>,
        z80_rom: Vec<u8>,
        sound_sample_rom: Vec<u8>,
    ) -> Self {
        let z80_hz = if board.has_qsound {
            8_000_000u64
        } else {
            3_579_545u64
        };
        let ym2151 = Ym2151::new(3_579_545, AUDIO_SAMPLE_RATE);
        let oki = Oki6295::new(
            if board.has_qsound {
                Vec::new()
            } else {
                sound_sample_rom.clone()
            },
            1_000_000,
            true,
            AUDIO_SAMPLE_RATE,
        );
        let qsound = QSound::new(
            if board.has_qsound {
                sound_sample_rom
            } else {
                Vec::new()
            },
            AUDIO_SAMPLE_RATE,
        );

        let bus = CpsHardwareBus {
            board,
            opcode_rom: opcode_rom.into(),
            prog_rom: prog_rom.into(),
            gfx_rom: gfx_rom.into(),
            gfx_ram: vec![0; 0x30000],
            work_ram: vec![0; 0x10000],
            cps2_obj_ram: [vec![0; 0x2000], vec![0; 0x2000]],
            cps2_obj_bank: 0,
            cps2_output: [0; 6],
            cps2_displayed_obj: vec![0; 0x2000],
            cps_a_regs: [0; 32],
            cps_b_regs: [0; 32],
            mult_a: 0,
            mult_b: 0,
            palette_raw: Box::new([0; 3072]),
            palette_rgba: Box::new([[0, 0, 0, 255]; 3072]),
            vblank_pending: false,
            sprite_latch: [0; OBJ_BYTES],
            input: ArcadeInput::default(),
            sound_latch1: 0xFF,
            sound_latch2: 0xFF,
            qsound_shared_ram: vec![0xFF; 0x2000],
            eeprom: Eeprom::default(),
            raster_counter: [0; 2],
            raster_pending: false,
            z80_rom: z80_rom.into(),
            z80_ram: [0; 2048],
            z80_bank: 0,
            ym2151,
            oki6295: oki,
            qsound,
        };

        let mut machine = Self {
            meta,
            m68k: M68k::new(),
            z80: Z80::new(),
            m68k_div: ClockDivider::new(PIXEL_HZ, u64::from(board.m68k_hz)),
            main_debt: 0,
            sound_debt: 0,
            raster: if board.mapper == GfxMapperKind::Yi24b {
                vec![0; CPS_WIDTH * CPS_HEIGHT * 4]
            } else {
                Vec::new()
            },
            z80_div: ClockDivider::new(PIXEL_HZ, z80_hz),
            audio_div: ClockDivider::new(PIXEL_HZ, AUDIO_SAMPLE_RATE as u64),
            bus,
            qsound_z80_irq_accum: 0,
            framebuffer: vec![0; CPS_WIDTH * CPS_HEIGHT * 4],
            audio_buf: Vec::with_capacity(2048),
            frame_count: 0,
        };
        machine.reset();
        machine
    }

    // The pixel clock is independent of instruction duration. Carry excess
    // cycles across both sample and video boundaries on each CPU.
    fn advance_ticks(&mut self, mut ticks: u64) {
        while ticks != 0 {
            let to_sample =
                (PIXEL_HZ - self.audio_div.remainder()).div_ceil(u64::from(AUDIO_SAMPLE_RATE));
            let step = ticks.min(to_sample);
            let main = self.m68k_div.step(step) as u32;
            self.m68k.run(&mut self.bus, &mut self.main_debt, main);

            let sound = self.z80_div.step(step) as u32;
            if !self.bus.z80_rom.is_empty() {
                while self.sound_debt < sound {
                    if self.bus.board.has_qsound {
                        let accepted = self.z80.will_accept_irq();
                        let spent = self.z80.step(&mut self.bus);
                        self.sound_debt += spent;
                        if accepted {
                            self.z80.set_irq_line(false);
                        }
                        self.qsound_z80_irq_accum += spent;
                        if self.qsound_z80_irq_accum >= QSOUND_IRQ_CYCLES {
                            self.qsound_z80_irq_accum -= QSOUND_IRQ_CYCLES;
                            self.z80.set_irq_line(true);
                        }
                    } else {
                        self.z80.set_irq_line(self.bus.ym2151.irq_active());
                        let spent = self.z80.step(&mut self.bus);
                        self.bus.ym2151.tick_timers(spent);
                        self.sound_debt += spent;
                    }
                }
                self.sound_debt -= sound;
            }
            if self.audio_div.step(step) != 0 {
                if self.bus.board.has_qsound {
                    let (left, right) = self.bus.qsound.generate_sample();
                    self.audio_buf.extend([left, right]);
                } else {
                    let (left, right) = self.bus.ym2151.generate_sample();
                    let pcm = self.bus.oki6295.generate_sample();
                    // The YM outputs and OKI share one speaker on the CPS-1, at 0.35
                    // for each side of the YM to 0.30 for the OKI. A full OKI voice
                    // is a quarter of full scale here, so the YM is scaled to that.
                    let mono = ((i32::from(left) + i32::from(right)) * 7 / 24 + i32::from(pcm))
                        .clamp(i16::MIN as i32, i16::MAX as i32)
                        as i16;
                    self.audio_buf.extend([mono, mono]);
                }
            }
            ticks -= step;
        }
    }

    fn begin_vblank(&mut self) {
        let b = &mut self.bus;
        let target = if self.raster.is_empty() {
            &mut self.framebuffer
        } else {
            &mut self.raster
        };
        render_cps_frame(
            &b.board,
            &b.gfx_rom,
            &b.gfx_ram,
            Some(if b.board.is_cps2 {
                &b.cps2_displayed_obj
            } else {
                &b.sprite_latch[..]
            }),
            &b.cps_a_regs,
            &b.cps_b_regs,
            &b.palette_rgba,
            target,
        );
        if !self.raster.is_empty() {
            // 1941 uses the same raster as the horizontal games with a rotated monitor.
            let rows = self.raster.as_chunks::<{ CPS_WIDTH * 4 }>().0;
            for (x, line) in (0..CPS_WIDTH)
                .rev()
                .zip(self.framebuffer.as_chunks_mut::<{ CPS_HEIGHT * 4 }>().0)
            {
                for (row, dst) in rows.iter().zip(line.as_chunks_mut::<4>().0) {
                    dst.copy_from_slice(&row[x * 4..][..4]);
                }
            }
        }
        if b.board.is_cps2 {
            b.cps2_displayed_obj
                .copy_from_slice(&b.cps2_obj_ram[b.cps2_obj_bank]);
        } else {
            let base = (usize::from(b.cps_a_regs[0]) << 8) & 0x3f800;
            if let Some(objects) = b.gfx_ram.get(base..base + OBJ_BYTES) {
                b.sprite_latch.copy_from_slice(objects);
            }
        }
        b.vblank_pending = true;
    }

    fn run_cps2_scanline(&mut self, line: usize) {
        if line == VBLANK_SCANLINE {
            self.begin_vblank();
        }
        // Each raster comparator counts down from its own B-register
        // reload value. Horizontal delay is in two-pixel units.
        for (i, counter) in self.bus.raster_counter.iter_mut().enumerate() {
            *counter = if line == 0 {
                self.bus.cps_b_regs[8 + i] & 0x1ff
            } else {
                counter.wrapping_sub(1) & 0x1ff
            };
        }
        let mut remaining = LINE_TICKS;
        if self.bus.raster_counter.contains(&0) {
            let delay = u64::from(self.bus.cps_b_regs[7] & 0x1fe);
            self.advance_ticks(delay);
            remaining -= delay;
            self.bus.raster_pending = true;
        }
        self.advance_ticks(remaining);
    }
}

impl Machine for CpsMachine {
    fn metadata(&self) -> &MachineMetadata {
        self.meta
    }

    fn reset(&mut self) {
        self.bus.raster_counter = [0; 2];
        self.bus.raster_pending = false;
        self.bus.vblank_pending = false;
        self.bus.eeprom.reset();
        self.bus.cps2_obj_bank = 0;
        self.bus.cps2_output.fill(0);
        self.qsound_z80_irq_accum = 0;
        self.bus.sprite_latch.fill(0);
        self.bus.input = ArcadeInput::default();
        self.bus.gfx_ram.fill(0);
        self.bus.work_ram.fill(0);
        self.bus.cps2_obj_ram[0].fill(0);
        self.bus.cps2_obj_ram[1].fill(0);
        self.bus.cps2_displayed_obj.fill(0);
        self.bus.cps_a_regs = [0; 32];
        self.bus.cps_b_regs = [0; 32];
        if self.bus.board.is_cps2 {
            // Both comparators are initially beyond the last scanline.
            self.bus.cps_b_regs[8..10].fill(0x1ff);
        }
        self.bus.palette_raw.fill(0);
        self.bus.palette_rgba.fill([0, 0, 0, 255]);
        self.bus.mult_a = 0;
        self.bus.mult_b = 0;
        self.bus.z80_bank = 0;
        self.bus.oki6295.set_pin7(true);
        self.bus.oki6295.set_bank_base(0);
        self.bus.sound_latch1 = 0xFF;
        self.bus.sound_latch2 = 0xFF;
        self.bus.qsound_shared_ram.fill(0xFF);
        self.bus.z80_ram = [0; 2048];
        self.bus.ym2151.reset();
        self.bus.oki6295.reset();
        self.bus.qsound.reset();
        self.m68k = M68k::new();
        self.z80 = Z80::new();
        self.framebuffer.fill(0);
        self.audio_buf.clear();
        self.m68k_div.reset();
        self.main_debt = 0;
        self.sound_debt = 0;
        self.z80_div.reset();
        self.audio_div.reset();
        self.m68k.reset(&mut self.bus);
        self.z80.reset();
        self.frame_count = 0;
    }

    fn run_frame(&mut self, input: &ArcadeInput) {
        self.bus.input = *input;
        if self.bus.board.is_cps2 {
            for line in 0..SCANLINES_PER_FRAME {
                self.run_cps2_scanline(line);
            }
        } else {
            let visible_end = VBLANK_SCANLINE as u64 * LINE_TICKS;
            self.advance_ticks(visible_end);
            self.begin_vblank();
            self.advance_ticks(FRAME_TICKS - visible_end);
        }
        self.m68k.settle(&mut self.bus, &mut self.main_debt);
        self.frame_count = self.frame_count.wrapping_add(1);
    }

    fn framebuffer_rgba(&self) -> &[u8] {
        &self.framebuffer
    }

    fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.audio_buf);
    }

    fn save_state(&self) -> Result<Vec<u8>, CoreError> {
        Ok(self.snapshot())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), CoreError> {
        self.restore(data)
    }

    fn debug_summary(&self) -> String {
        format!(
            "[{}] frame={} M68k(PC={:#08x} SR={:#06x}) Z80(PC={:#06x}) latch={:#04x}",
            self.meta.short_name,
            self.frame_count,
            self.m68k.pc,
            self.m68k.sr,
            self.z80.pc,
            self.bus.sound_latch1
        )
    }
}

#[cfg(test)]
mod tests {
    mod cps2_board;
    use super::*;
    use crate::instantiate_cps_machine;
    use rmame_core::{RomSetLoader, crc32_ieee};

    fn demo() -> CpsMachine {
        instantiate_cps_machine("cps1_demo", &RomSetLoader::new(Vec::new())).unwrap()
    }

    #[test]
    fn master_clock_carries_partial_samples_and_cpu_overshoot() {
        let mut m = demo();
        for frame in 1..=125 {
            m.run_frame(&ArcadeInput::default());
            let ticks = frame * FRAME_TICKS;
            assert_eq!(
                m.m68k.total_cycles - u64::from(m.main_debt),
                ticks * 10_000_000 / PIXEL_HZ
            );
            assert_eq!(
                m.z80.total_cycles - u64::from(m.sound_debt),
                ticks * 3_579_545 / PIXEL_HZ
            );
            assert_eq!(m.audio_buf.len() as u64, 2 * (ticks * 48_000 / PIXEL_HZ));
        }
        assert_eq!(m.audio_buf.len() / 2, 100_608);
        assert!(m.audio_buf.as_chunks::<2>().0.iter().all(|p| p[0] == p[1]));
    }

    #[test]
    fn music_and_voices_reach_the_speaker_at_the_board_balance() {
        // One phrase that climbs to the top of the 12 bits and stays there.
        let mut samples = vec![0x77; 0x4_0000];
        samples[8..14].copy_from_slice(&[0, 4, 0, 3, 0xff, 0xff]);
        let play = |music: bool| {
            let mut m = demo();
            // Only the sound chips are of interest, so the Z80 sees NOPs.
            m.bus.z80_rom = vec![0; 0x1_0000].into();
            m.bus.oki6295 = Oki6295::new(samples.clone(), 1_000_000, true, AUDIO_SAMPLE_RATE);
            if music {
                // One operator at full level on both sides.
                for (reg, value) in [(0x20, 0xc7), (0x28, 0x4a), (0x40, 1), (0x80, 31), (8, 8)] {
                    m.bus.ym2151.write(0, reg);
                    m.bus.ym2151.write(1, value);
                }
            } else {
                m.bus.oki6295.write_command(0x81);
                m.bus.oki6295.write_command(0x10);
            }
            for _ in 0..12 {
                m.run_frame(&ArcadeInput::default());
            }
            let late = &m.audio_buf[m.audio_buf.len() / 2..];
            f64::from(*late.iter().max().unwrap())
        };
        // Of each chip's own full scale, times the two sides and gains of the board.
        let (music, voice) = (8188.0 / 32768.0 * 2.0 * 0.35, 2047.0 / 2048.0 * 0.30);
        let balance = play(true) / play(false);
        assert!((balance / (music / voice) - 1.0).abs() < 0.01, "{balance}");
    }

    #[test]
    fn vblank_is_held_until_one_acknowledgement() {
        let mut m = demo();
        m.bus.vblank_pending = true;
        m.m68k.set_sr(0x2700);
        m.m68k.step(&mut m.bus);
        assert_eq!(m.bus.current_ipl(), Some(2));
        m.m68k.set_sr(0x2000);
        assert_eq!(m.m68k.step(&mut m.bus), 44);
        assert_eq!(m.m68k.pc, 0x500);
        assert_eq!(m.bus.current_ipl(), Some(0));
        m.m68k.run_cycles(&mut m.bus, 200);
        assert_eq!(m.bus.read_u16(0xff0000), 1);
    }

    #[test]
    fn registers_are_independent_and_palette_updates_only_on_strobe() {
        let mut m = demo();
        let bus = &mut m.bus;
        bus.write_u16(0x800170, 2); // Enable page one only.
        bus.write_u16(0x900000, 0xff00);
        bus.write_u16(0x80014a, 0x9001);
        assert_eq!(bus.cps_a_regs[5], 0);
        bus.write_u16(0x80010a, 0x9000);
        assert_eq!(bus.read_u16(0x80014a), 0x9001);
        assert_eq!(bus.palette_raw[0], 0);
        assert_eq!(bus.palette_rgba[512], [255, 0, 0, 255]);
        bus.write_u16(0x900000, 0xf00f);
        assert_eq!(bus.palette_rgba[512], [255, 0, 0, 255]);
        bus.write_u8(0x80010b, 0);
        assert_eq!(bus.palette_rgba[512], [0, 0, 255, 255]);
    }

    #[test]
    fn snapshot_preserves_display_sound_queue_timing_and_reset() {
        let mut m = demo();
        let cold = m.save_state().unwrap();
        let run = |m: &mut CpsMachine| {
            let mut frames = Vec::new();
            let mut pcm = Vec::new();
            for _ in 0..10 {
                m.run_frame(&ArcadeInput::default());
                frames.push(crc32_ieee(&m.framebuffer));
                m.take_audio_samples(&mut pcm);
            }
            (frames, pcm, m.save_state().unwrap())
        };
        m.run_frame(&ArcadeInput::default());
        m.run_frame(&ArcadeInput::default());
        assert!(!m.audio_buf.is_empty());
        let mid = m.save_state().unwrap();
        let first = run(&mut m);
        assert!(first.0.windows(2).any(|w| w[0] != w[1]));
        assert!(first.1.iter().any(|&s| s != 0));
        m.load_state(&mid).unwrap();
        assert!(m.save_state().unwrap() == mid);
        assert!(first == run(&mut m));
        m.reset();
        assert!(m.save_state().unwrap() == cold);
    }

    #[test]
    fn invalid_state_never_partially_restores() {
        let mut m = demo();
        let mut saved = m.save_state().unwrap();
        m.run_frame(&ArcadeInput::default());
        let live = m.save_state().unwrap();
        assert!(m.load_state(&saved[..saved.len() - 1]).is_err());
        let mut trailing = saved.clone();
        trailing.push(0);
        assert!(m.load_state(&trailing).is_err());
        saved[8] ^= 1;
        assert!(m.load_state(&saved).is_err());
        // Same length game name and valid checksum, wrong game.
        let checksum = saved.len() - 4;
        let update = |data: &mut [u8]| {
            let crc = crc32_ieee(&data[..checksum]);
            data[checksum..].copy_from_slice(&crc.to_le_bytes());
        };
        update(&mut saved);
        assert!(m.load_state(&saved).is_err());
        // Corrupt the final length so the decoder fails after all chips and RAM.
        saved[8] ^= 1;
        saved[checksum - 8] ^= 2;
        update(&mut saved);
        assert!(m.load_state(&saved).is_err());
        assert!(live == m.save_state().unwrap());
    }
}
