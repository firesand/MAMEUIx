//! Big-endian SH-3 memory system, peripheral registers and event timing.
use crate::{
    audio::Audio,
    peripherals::{Hopper, Nand, Panel, Rtc},
    video::Video,
};
use rmame_core::{ArcadeInput, PlayerInput};

pub(crate) struct Bus {
    pub cycles: u64,
    pub next_event: u64,
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub cache: Vec<u8>,
    pub regs: [u8; 1024],
    pub flash: Vec<u8>,
    pub nand: Nand,
    pub rtc: Rtc,
    pub panel: Panel,
    pub hopper: Hopper,
    /// Lamps and motors, a latch in the FPGA. Medal Mahjong drives its hopper
    /// with bit 0, the lamp in the payout button with bit 1 and sets bit 2
    /// from the start of a payout until everything is settled.
    pub outputs: u8,
    pub audio: Audio,
    pub video: Video,
    pub irq2: bool,
    pub timer_last: [u64; 3],
    pub inputs: [u8; 5],
    pub fpga_writes: u64,
    pub gpu_writes: u64,
    pub sound_writes: u64,
    pub polls: u64,
    pub dma_active: bool,
    /// Scratch flag used only during a CPU slice. A device read or any write
    /// rules out a passive polling loop, even when registers compare equal.
    pub passive: bool,
}
fn be16(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}
fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}
impl Bus {
    pub fn new(rom: Vec<u8>, ram_size: usize, flash: Vec<u8>, audio: Vec<u8>) -> Self {
        let mut b = Self {
            cycles: 0,
            next_event: u64::MAX,
            rom,
            ram: vec![0; ram_size],
            cache: vec![0; 0x4000],
            regs: [0; 1024],
            flash,
            nand: Default::default(),
            rtc: Default::default(),
            panel: Default::default(),
            hopper: Default::default(),
            outputs: 0,
            audio: Audio::new(audio),
            video: Video::new(),
            irq2: false,
            timer_last: [0; 3],
            inputs: [255, 255, 255, 255, 0],
            fpga_writes: 0,
            gpu_writes: 0,
            sound_writes: 0,
            polls: 0,
            dma_active: false,
            passive: false,
        };
        b.initialize_registers();
        b
    }
    fn initialize_registers(&mut self) {
        self.regs.fill(0);
        for i in 0..3 {
            self.regs[0x294 + 12 * i..0x29c + 12 * i].fill(255);
        }
        self.regs[0x288] = 0x84;
        self.regs[0x149] = 0x60;
        self.regs[0x159] = 0x60;
        self.regs[0x104..0x110].fill(0xaa);
    }
    pub fn reset(&mut self) {
        self.cycles = 0;
        self.next_event = u64::MAX;
        self.ram.fill(0);
        self.cache.fill(0);
        self.initialize_registers();
        self.timer_last = [0; 3];
        self.irq2 = false;
        self.nand = Default::default();
        self.panel = Panel::default();
        self.hopper = Hopper::default();
        self.outputs = 0;
        self.rtc.serial(0);
        self.rtc.last = 0;
        self.video = Video::new();
        self.audio.reset();
        self.inputs = [255, 255, 255, 255, 0];
        self.fpga_writes = 0;
        self.gpu_writes = 0;
        self.sound_writes = 0;
        self.polls = 0;
    }
    pub fn sample_input(&mut self, p: &ArcadeInput, special: bool) {
        let player = |p: PlayerInput| {
            !(p.up as u8
                | (p.down as u8) << 1
                | (p.left as u8) << 2
                | (p.right as u8) << 3
                | (p.buttons[0] as u8) << 4
                | (p.buttons[1] as u8) << 5
                | (p.buttons[2] as u8) << 6
                | (p.buttons[3] as u8) << 7)
        };
        self.inputs = [
            !(p.service as u8
                | (p.p1.select as u8) << 1
                | (p.p1.coin as u8) << 2
                | (p.p2.coin as u8) << 3
                | (p.p1.start as u8) << 4
                | (p.p2.start as u8) << 5),
            player(p.p1),
            !((p.test as u8) << 1),
            player(p.p2),
            p.dip_switches[0] & 15 | (p.test && special) as u8,
        ];
    }
    fn get16(&self, index: usize) -> u16 {
        be16(&self.regs, index)
    }
    fn get32(&self, index: usize) -> u32 {
        be32(&self.regs, index)
    }
    fn set32(&mut self, index: usize, v: u32) {
        self.regs[index..index + 4].copy_from_slice(&v.to_be_bytes());
    }

    /// Advance the three down-counters lazily. Pphi = CPU / 4, before each
    /// timer's own input divider. Counting continues while interrupts are masked.
    fn timers(&mut self) {
        let mut next = u64::MAX;
        for ch in 0..3 {
            let base = 0x294 + ch * 12;
            let mode = self.get16(base + 8);
            if self.regs[0x292] & (1 << ch) == 0 || mode & 7 > 4 {
                self.timer_last[ch] = self.cycles;
                continue;
            }
            let scale = 16u64 << (2 * (mode & 7));
            let ticks = (self.cycles - self.timer_last[ch]) / scale;
            let count = self.get32(base + 4) as u64;
            let remaining = if ticks > count {
                self.regs[base + 8] |= 1;
                let period = self.get32(base) as u64 + 1;
                period - 1 - (ticks - count - 1) % period
            } else {
                count - ticks
            };
            self.set32(base + 4, remaining as u32);
            self.timer_last[ch] += ticks * scale;
            if mode & 0x20 != 0 {
                next = next.min(self.timer_last[ch] + (remaining + 1) * scale);
            }
        }
        self.next_event = next;
    }
    pub fn vsync(&mut self) {
        self.irq2 = true;
        self.regs[4] |= 4;
        self.next_event = 0;
    }
    pub fn interrupt(&mut self, mask: u32) -> bool {
        self.timers();
        let mut priority = mask;
        let mut event = 0;
        if self.irq2 && (self.regs[0x16] & 15) as u32 > priority {
            event = 0x640;
            priority = (self.regs[0x16] & 15) as u32;
        }
        for ch in 0..3 {
            let level = (self.get16(0x2e2) >> (12 - ch * 4)) as u32 & 15;
            if level > priority && self.get16(0x29c + 12 * ch) & 0x120 == 0x120 {
                priority = level;
                event = 0x400 + ch as u32 * 0x20;
            }
        }
        // IPR E holds DMA priority in the high nibble. IPR D is for PINT and IRQ4/5.
        let dma = (self.regs[0x1a] >> 4) as u32;
        if dma > priority {
            for ch in 0..4 {
                if self.get32(0x2c + ch * 16) & 6 == 6 {
                    event = 0x800 + ch as u32 * 0x20;
                    priority = dma;
                    break;
                }
            }
        }
        if event == 0 {
            return false;
        }
        if event == 0x640 {
            self.irq2 = false;
        }
        self.set32(0, event);
        self.set32(
            0x3d8,
            if event >= 0x600 {
                0x3e0 - priority * 32
            } else {
                event
            },
        );
        self.set32(0x3d4, if event == 0x640 { 0x300 } else { event });
        true
    }
    #[inline]
    fn phys(addr: u32) -> u32 {
        if addr >= 0xe0000000 {
            addr
        } else {
            addr & 0x1fff_ffff
        }
    }
    #[inline]
    pub fn fetch(&self, addr: u32) -> u16 {
        let a = addr & 0x1fff_fffe;
        if a.wrapping_sub(0x0c000000) < self.ram.len() as u32 {
            return be16(&self.ram, a as usize & 0xffffff);
        }
        if a < 0x400000 {
            return be16(&self.rom, a as usize);
        }
        0xffff
    }
    #[inline]
    pub fn r8(&mut self, addr: u32) -> u8 {
        self.read::<1>(addr) as u8
    }
    #[inline]
    pub fn r16(&mut self, addr: u32) -> u16 {
        self.read::<2>(addr) as u16
    }
    #[inline]
    pub fn r32(&mut self, addr: u32) -> u32 {
        self.read::<4>(addr)
    }
    #[inline]
    fn read<const N: usize>(&mut self, addr: u32) -> u32 {
        let a = Self::phys(addr);
        let (source, i) = if a.wrapping_sub(0x0c000000) < self.ram.len() as u32 {
            (&self.ram, a as usize & 0xffffff)
        } else if a < 0x400000 {
            (&self.rom, a as usize)
        } else {
            return self.io_read(a, N);
        };
        if i + N > source.len() {
            return u32::MAX;
        }
        match N {
            1 => source[i] as u32,
            2 => be16(source, i) as u32,
            _ => be32(source, i),
        }
    }
    #[inline]
    pub fn w8(&mut self, addr: u32, v: u8) {
        self.write::<1>(addr, v as u32);
    }
    #[inline]
    pub fn w16(&mut self, addr: u32, v: u16) {
        self.write::<2>(addr, v as u32);
    }
    #[inline]
    pub fn w32(&mut self, addr: u32, v: u32) {
        self.write::<4>(addr, v);
    }
    #[inline]
    fn write<const N: usize>(&mut self, addr: u32, v: u32) {
        self.passive = false;
        let a = Self::phys(addr);
        let i = a.wrapping_sub(0x0c000000) as usize;
        if i + N <= self.ram.len() {
            self.ram[i..i + N].copy_from_slice(&v.to_be_bytes()[4 - N..]);
        } else {
            self.io_write(a, N, v);
        }
    }
    fn io_read(&mut self, a: u32, n: usize) -> u32 {
        self.passive = false;
        match a {
            0x10000000 => {
                self.cycles += 9;
                return self.nand.read(&self.flash, self.cycles) as u32;
            }
            0x10c00001 => {
                self.cycles += 9;
                return 0xfe | (self.rtc.output >> 15) as u32;
            }
            0x18000000..=0x18000057 => {
                self.cycles += 9;
                let off = a & 0xfc;
                let word = if off == 0x50 {
                    self.inputs[4] as u32
                } else {
                    self.video.read(off, self.cycles)
                };
                return word >> ((4 - (a & 3) as usize).saturating_sub(n) * 8);
            }
            0x04000124 => {
                self.polls += 1;
                return self.inputs[0] as u32;
            }
            0x04000126 => return self.inputs[1] as u32,
            0x04000128 => {
                return if self.nand.ready <= self.cycles {
                    255
                } else {
                    223
                };
            }
            0x0400012a => return self.inputs[2] as u32,
            0x04000130 => return 255,
            0x04000134 => return self.inputs[3] as u32,
            0x04000158 if n == 2 => return self.panel.status(self.cycles, self.regs[0x15c]) as u32,
            0x04000159 => return self.panel.status(self.cycles, self.regs[0x15c]) as u32,
            0x0400015a => return self.panel.read(self.cycles) as u32,
            0x0400015e if n == 2 => return self.panel.available(self.cycles) as u32,
            0x0400015f => return self.panel.available(self.cycles) as u32,
            _ => {}
        }
        let (s, i) = match a {
            0x04000000..=0x040001ff => (&self.regs[..], (a & 511) as usize),
            0xfffffe00..=0xffffffff => {
                if (0xfffffe90..0xfffffebc).contains(&a) {
                    self.timers();
                }
                (&self.regs[..], (a & 1023) as usize)
            }
            0xf0000000..=0xf0ffffff => (&self.cache[..], (a & 0x3fff) as usize),
            _ => return 0,
        };
        if i + n > s.len() {
            return 0;
        }
        match n {
            1 => s[i] as u32,
            2 => be16(s, i) as u32,
            _ => be32(s, i),
        }
    }

    fn io_write(&mut self, a: u32, n: usize, v: u32) {
        match a {
            0x10000000..=0x10000007 => {
                self.cycles += 9;
                if a == 0x10000001 {
                    self.nand.command(v as u8, self.cycles);
                }
                if a == 0x10000002 {
                    self.nand.address(v as u8);
                }
            }
            0x10c00001 => {
                self.cycles += 9;
                self.rtc.serial(v as u8);
            }
            0x10400000..=0x10400007 => {
                self.cycles += 9;
                self.sound_writes += 1;
                self.audio.write((a & 7) as u8, v as u8);
            }
            0x18000000..=0x18000057 => {
                self.cycles += 9;
                self.gpu_writes += 1;
                let shift = (4 - (a & 3) as usize).saturating_sub(n) * 8;
                let mask = (u32::MAX >> (8 * (4 - n))) << shift;
                if a & 0xfc == 0x28 && mask & 0xff != 0 {
                    self.outputs = (v << shift) as u8;
                    self.hopper.motor = self.outputs & 1 != 0;
                }
                self.video
                    .write(a & 0xfc, v << shift, mask, self.cycles, &self.ram);
            }
            0x04000156 if self.regs[0x154] & 0x20 != 0 && self.regs[0x15c] & 4 == 0 => {
                self.panel.command(v as u8, self.cycles)
            }
            0x0400015c => {
                self.regs[0x15c] = v as u8;
                if v & 2 != 0 {
                    self.panel.len = 0;
                    self.panel.rx_until = 0;
                }
                if v & 4 != 0 {
                    self.panel.tx_until = 0;
                }
            }
            0x04000130 => {
                self.fpga_writes += 1;
                self.video.fpga(v as u8);
            }
            0x04000000..=0x040001ff | 0xfffffe00..=0xffffffff => {
                let i = (a & 1023) as usize;
                if i + n > 1024 {
                    return;
                }
                let tmu = (0x290..0x2bc).contains(&i);
                if tmu {
                    self.timers();
                }
                self.regs[i..i + n].copy_from_slice(&v.to_be_bytes()[4 - n..]);
                if tmu {
                    if (0x294..0x2b8).contains(&i) {
                        self.timer_last[(i - 0x294) / 12] = self.cycles;
                    }
                    self.next_event = 0;
                }
                if i < 32 || i == 0x2e2 {
                    self.next_event = 0;
                }
                if (0x20..0x62).contains(&i) && !self.dma_active {
                    self.check_dma();
                }
            }
            0xf0000000..=0xf0ffffff => {
                let i = (a & 0x3fff) as usize;
                if i + n <= self.cache.len() {
                    self.cache[i..i + n].copy_from_slice(&v.to_be_bytes()[4 - n..]);
                }
            }
            _ => {}
        }
    }
    fn check_dma(&mut self) {
        if self.get16(0x60) & 7 != 1 {
            return;
        }
        self.dma_active = true;
        for ch in 0..4 {
            let base = 0x20 + ch * 16;
            let ctrl = self.get32(base + 12);
            if ctrl & 3 != 1 || !(4..=6).contains(&((ctrl >> 8) & 15)) {
                continue;
            }
            let mut src = self.get32(base);
            let mut dst = self.get32(base + 4);
            let count = self.get32(base + 8) & 0xffffff;
            let step = [1, 2, 4, 16][((ctrl >> 3) & 3) as usize];
            let sm = (ctrl >> 12) & 3;
            let dm = (ctrl >> 14) & 3;
            for _ in 0..count {
                if sm == 2 {
                    src = src.wrapping_sub(step)
                }
                if dm == 2 {
                    dst = dst.wrapping_sub(step)
                }
                match step {
                    1 => {
                        let v = self.r8(src);
                        self.w8(dst, v);
                    }
                    2 => {
                        let v = self.r16(src);
                        self.w16(dst, v);
                    }
                    _ => {
                        for off in (0..step).step_by(4) {
                            let v = self.r32(src.wrapping_add(off));
                            self.w32(dst.wrapping_add(off), v);
                        }
                    }
                }
                if sm == 1 {
                    src = src.wrapping_add(step)
                }
                if dm == 1 {
                    dst = dst.wrapping_add(step)
                }
            }
            self.set32(base, src);
            self.set32(base + 4, dst);
            self.set32(base + 8, 0);
            self.set32(base + 12, ctrl | 2);
            self.next_event = 0;
        }
        self.dma_active = false;
    }
}
