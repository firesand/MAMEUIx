//! Poka Poka Satan. Each of the three monitors has its own tilemap,
//! sprite generator and palette. Player one sits on the right.
use crate::{
    Board, VideoRam,
    machine::{invalid, read_words, take},
    video::Video,
};
use rmame_core::{ArcadeInput, CoreError, LoadedRomSet};

const HZ: u32 = 16_000_000;
const WIDTH: usize = 320;
const HEIGHT: usize = 224;
const LINE: usize = WIDTH * 4;

#[derive(Default)]
pub(super) struct Panels {
    pub lower: [VideoRam; 2],
    touch: [Option<[u16; 2]>; 2],
    pub system: u16,
    pub mux: u16,
    phase: u32,
    pub irq: bool,
}

impl Panels {
    pub fn sample(&mut self, input: &ArcadeInput) {
        self.touch = input.touch;
        self.system = !(u16::from(input.p1.coin)
            | u16::from(input.service) << 2
            | u16::from(input.p1.select) << 3
            | u16::from(input.dip_switches[0]) << 8
            | u16::from(input.test) << 15);
    }

    // The controller scans a 15 by 11 matrix. Several rows share select
    // strobes and each return byte contains the sensed columns for that strobe.
    pub fn scan(&self, player: usize) -> u16 {
        let Some([x, y]) = self.touch[player] else {
            return 0;
        };
        let x = (307u16.saturating_sub(x) / 20).min(14);
        let y = (209u16.saturating_sub(y) / 18).min(10);
        let xmask = self.mux | self.mux << 13;
        let ymask = (self.mux >> 2) | (self.mux << 6);
        let col = if xmask & (1 << x) != 0 {
            1 << (x % 8)
        } else {
            0
        };
        let row = if ymask & (1 << y) != 0 {
            1 << (y % 6)
        } else {
            0
        };
        col | row << 8
    }

    pub fn until_irq(&self) -> u32 {
        (HZ - self.phase).div_ceil(60)
    }

    pub fn clock(&mut self, ticks: u32) {
        self.phase += ticks * 60;
        if self.phase >= HZ {
            self.phase -= HZ;
            self.irq = true;
        }
    }

    pub fn ram_word<'a>(
        &'a mut self,
        top: &'a mut VideoRam,
        address: u32,
        write: bool,
    ) -> Option<&'a mut u16> {
        let (ram, layer) = match address >> 22 {
            0 => (&mut self.lower[0], 1),
            1 => (&mut self.lower[1], 2),
            2 => (top, 0),
            _ => return None,
        };
        let index = ((address & 0xffff) >> 1) as usize;
        match address & 0x3fffff {
            0x080000..=0x080005 => Some(&mut ram.ctrl[layer][index]),
            0x100000..=0x107fff => Some(&mut ram.layers[layer][index]),
            0x180000..=0x188fff => Some(&mut ram.palette[index]),
            0x1c0000..=0x1c7fff => Some(&mut ram.sprites[index]),
            0x2c0000..=0x2c007f if write => Some(&mut ram.regs[index]),
            _ => None,
        }
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        out.extend(self.phase.to_le_bytes());
        out.push(self.irq as u8);
        out.extend(self.mux.to_le_bytes());
        for (index, ram) in self.lower.iter().enumerate() {
            for region in [
                &ram.ctrl[index + 1][..],
                &ram.layers[index + 1],
                &ram.sprites[..0x4000],
                &ram.palette[..0x4800],
                &ram.regs,
            ] {
                for word in region {
                    out.extend(word.to_le_bytes());
                }
            }
        }
    }

    pub fn load(data: &mut &[u8]) -> Result<Box<Self>, CoreError> {
        let phase = u32::from_le_bytes(take(data)?);
        let [irq] = take(data)?;
        let mux = u16::from_le_bytes(take(data)?);
        if phase >= HZ || irq > 1 {
            return Err(invalid("invalid touch panel timer"));
        }
        let mut panels = Box::new(Self {
            phase,
            irq: irq != 0,
            mux,
            ..Self::default()
        });
        for (index, ram) in panels.lower.iter_mut().enumerate() {
            for region in [
                &mut ram.ctrl[index + 1][..],
                &mut ram.layers[index + 1],
                &mut ram.sprites[..0x4000],
                &mut ram.palette[..0x4800],
                &mut ram.regs,
            ] {
                read_words(data, region)?;
            }
        }
        Ok(panels)
    }
}

pub(super) struct Displays {
    primary: Video,
    lower: Vec<Video>,
    buffer: Vec<u8>,
    mirror: bool,
}

impl Displays {
    pub fn new(board: Board, roms: &mut LoadedRomSet) -> Self {
        let primary = Video::new(board, roms);
        let mut lower = Vec::new();
        let mut buffer = Vec::new();
        if board == Board::Ppsatan {
            lower.extend((1..=2).map(|i| Video::for_screen(board, roms, i)));
            buffer.resize(LINE * HEIGHT, 0);
        }
        Self {
            primary,
            lower,
            buffer,
            mirror: board == Board::Cellage,
        }
    }
    pub fn reset(&mut self) {
        self.primary.reset();
        for panel in &mut self.lower {
            panel.reset();
        }
    }

    pub fn latch(&mut self, ram: &VideoRam, panels: Option<&Panels>) {
        self.primary.latch_sprites(ram);
        if let Some(panels) = panels {
            for (video, ram) in self.lower.iter_mut().zip(&panels.lower) {
                video.latch_sprites(ram);
            }
        }
    }

    pub fn render(&mut self, ram: &VideoRam, panels: Option<&Panels>, rgba: &mut [u8]) {
        let Some(panels) = panels else {
            self.primary.render(ram, rgba);
            if self.mirror {
                // The photo booth's player sees the image through a mirror.
                for line in rgba.as_chunks_mut::<{ 384 * 4 }>().0 {
                    line.as_chunks_mut::<4>().0.reverse();
                }
            }
            return;
        };
        for pixel in rgba[..LINE * HEIGHT * 2].as_chunks_mut::<4>().0 {
            *pixel = [0, 0, 0, 255];
        }
        let screens = std::iter::once((&mut self.primary, ram))
            .chain(self.lower.iter_mut().zip(&panels.lower));
        for ((video, ram), (x, y)) in screens.zip([(WIDTH / 2, 0), (0, HEIGHT), (WIDTH, HEIGHT)]) {
            video.render(ram, &mut self.buffer);
            let offset = y * 2 * LINE + x * 4;
            for (src, dst) in self
                .buffer
                .as_chunks::<LINE>()
                .0
                .iter()
                .zip(rgba[offset..].chunks_mut(2 * LINE))
            {
                dst[..LINE].copy_from_slice(src);
            }
        }
    }
    pub fn save(&self, out: &mut Vec<u8>) {
        self.primary.save(out);
        for video in &self.lower {
            video.save(out);
        }
    }
    pub fn load_exact(&mut self, data: &[u8]) -> Result<(), CoreError> {
        if self.lower.is_empty() {
            return self.primary.load_exact(data);
        }
        if data.len() != self.primary.latch_size() * (1 + self.lower.len()) {
            return Err(invalid("invalid CAVE panel latches"));
        }
        let mut bytes = data;
        self.primary.load(&mut bytes)?;
        for video in &mut self.lower {
            video.load(&mut bytes)?;
        }
        Ok(())
    }
}
