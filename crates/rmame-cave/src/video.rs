//! CAVE 038 tilemaps and 013 sprites. Coordinates stay in the board's
//! native raster until the final crop and monitor rotation.
//!
//! Hardware reference: MAME's atlus/cave{,_v}.cpp, video/tmap038 and
//! video/sprite013 (Luca Elia, Paul Priest, David Haywood).

use crate::{Board, VideoRam};
use rmame_core::{CoreError, LoadedRomSet};

const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const BANK_WORDS: usize = 0x2000;

// Decode once on load. A sprite is an arbitrary-width strip of pixels,
// whereas each tile ROM is indexed in 64-pixel units.
#[derive(Clone, Copy)]
enum Packing {
    HighFirst,
    LowFirst,
    Tile6,
    Tile8,
    Sprite8,
}

impl Packing {
    fn decode(self, mut bytes: Vec<u8>) -> Vec<u8> {
        match self {
            Self::HighFirst | Self::LowFirst => {
                let mut pixels = Vec::with_capacity(bytes.len() * 2);
                for b in bytes {
                    let pair = if matches!(self, Self::HighFirst) {
                        [b >> 4, b & 15]
                    } else {
                        [b & 15, b >> 4]
                    };
                    pixels.extend_from_slice(&pair);
                }
                pixels
            }
            Self::Tile6 => {
                // Air Gallet has four MSB-first packed low bits per pixel
                // on one chip and two LSB-first high bits on another.
                let (low, high) = bytes.split_at(bytes.len() / 3 * 2);
                let mut pixels = Vec::with_capacity(high.len() * 4);
                for (&[a, b], &pair) in low.as_chunks::<2>().0.iter().zip(high) {
                    for (i, nibble) in [a >> 4, a & 15, b >> 4, b & 15].into_iter().enumerate() {
                        pixels.push(nibble | (((pair >> (2 * i)) & 3) << 4));
                    }
                }
                pixels
            }
            Self::Tile8 => {
                // One byte of each pair supplies the low nibbles for both pixels.
                for pair in bytes.as_chunks_mut::<2>().0 {
                    let [lo, hi] = *pair;
                    *pair = [(hi & 0xf0) | (lo >> 4), (hi << 4) | (lo & 15)];
                }
                bytes
            }
            Self::Sprite8 => {
                // Each pre-interleaved 32-bit word contains four pixels.
                for group in bytes.as_chunks_mut::<4>().0 {
                    let [a, b, c, d] = *group;
                    *group = [
                        (b << 4) | (d & 15),
                        (b & 0xf0) | (d >> 4),
                        (a << 4) | (c & 15),
                        (a & 0xf0) | (c >> 4),
                    ];
                }
                bytes
            }
        }
    }
}

impl Board {
    /// Physical raster width and first visible column. Blanking outside
    /// the visible rectangle still affects layer and sprite flips.
    fn raster(self) -> (usize, usize) {
        match self {
            Self::Hotdogst | Self::Cellage => (384, 0),
            b if b.namco() => (512, 128),
            Self::Metmqstr => (512, 0x7d),
            Self::Agallet => (321, 1),
            _ => (WIDTH, 0),
        }
    }
}

pub(crate) struct Video {
    board: Board,
    tiles: [Vec<u8>; 3],
    objects: Vec<u8>,
    // The selected sprite list and the three registers affecting its geometry.
    latched: Vec<u16>,
    // High 16 bits are the pixel priority, low 16 bits the palette address.
    raster: Vec<u32>,
}

impl Video {
    pub(crate) fn new(board: Board, roms: &mut LoadedRomSet) -> Self {
        Self::for_screen(board, roms, 0)
    }

    pub(crate) fn for_screen(board: Board, roms: &mut LoadedRomSet, screen: usize) -> Self {
        let sprite_format = match board {
            Board::Donpachi | Board::Ddonpach => Packing::HighFirst,
            Board::Esprade | Board::Guwange => Packing::Sprite8,
            _ => Packing::LowFirst,
        };
        let objects = sprite_format.decode(
            roms.take_region(["sprites0", "sprites1", "sprites2"][screen])
                .unwrap_or_default(),
        );
        let tiles = std::array::from_fn(|index| {
            if board == Board::Ppsatan && index != screen {
                return Vec::new();
            }
            let format = match (board, index) {
                (b, _) if b.namco() => Packing::Tile8,
                (Board::Esprade | Board::Guwange | Board::Uopoko | Board::Gaia, _)
                | (Board::Ddonpach, 2) => Packing::Tile8,
                (Board::Agallet, 2) => Packing::Tile6,
                _ => Packing::HighFirst,
            };
            format.decode(
                roms.take_region(["layer0", "layer1", "layer2"][index])
                    .unwrap_or_default(),
            )
        });
        Self {
            board,
            tiles,
            objects,
            latched: vec![0; BANK_WORDS + 3 + usize::from(board.delayed_sprites())],
            raster: vec![0; board.raster().0 * HEIGHT],
        }
    }

    pub(crate) fn reset(&mut self) {
        self.latched.fill(0);
    }

    pub(crate) fn latch_sprites(&mut self, ram: &VideoRam) {
        // Metamoqester and Namco medal boards delay the bank select by one blanking interval,
        // while reading the current contents of the previously selected bank.
        let mut bank = ram.regs[4] & 3;
        if self.board.delayed_sprites() {
            std::mem::swap(&mut bank, &mut self.latched[BANK_WORDS + 3]);
        }
        let banks = if self.board.takumi() || self.board == Board::Ppsatan {
            2
        } else {
            4
        };
        let base = usize::from(bank) % banks * BANK_WORDS;
        self.latched[..BANK_WORDS].copy_from_slice(&ram.sprites[base..base + BANK_WORDS]);
        self.latched[BANK_WORDS..BANK_WORDS + 3].copy_from_slice(&[
            ram.regs[0],
            ram.regs[1],
            ram.regs[5],
        ]);
    }

    pub(crate) fn save(&self, out: &mut Vec<u8>) {
        for word in &self.latched {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }

    pub(crate) fn load(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        let (bytes, rest) = data
            .split_at_checked(self.latched.len() * 2)
            .ok_or_else(|| CoreError::InvalidState("truncated CAVE sprite latch".into()))?;
        for (word, &pair) in self.latched.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *word = u16::from_le_bytes(pair);
        }
        *data = rest;
        Ok(())
    }

    pub(crate) fn latch_size(&self) -> usize {
        self.latched.len() * 2
    }

    pub(crate) fn load_exact(&mut self, mut data: &[u8]) -> Result<(), CoreError> {
        if data.len() != self.latched.len() * 2 {
            return Err(CoreError::InvalidState(
                "invalid CAVE sprite latch size".into(),
            ));
        }
        self.load(&mut data)
    }

    pub(crate) fn render(&mut self, ram: &VideoRam, rgba: &mut [u8]) {
        // DoDonPachi uses 256-entry palette banks even for its 4-bit objects.
        let (stride, backdrop) = match self.board {
            Board::Feveron | Board::Hotdogst | Board::Ppsatan => (16, 0x3f0),
            b if b.takumi() => (16, 0x7f0),
            Board::Donpachi | Board::Metmqstr | Board::Agallet => (16, 0x7f0),
            Board::Uopoko => (256, 0x3f00),
            _ => (256, 0x7f00),
        };
        self.raster.fill(backdrop);
        self.draw_sprites(stride);
        for (layer, gfx) in self.tiles.iter().enumerate() {
            draw_layer(&mut self.raster, gfx, ram, layer, stride, self.board);
        }
        let (native, left) = self.board.raster();
        let (width, height) = if self.board == Board::Ppsatan {
            (320, 224)
        } else {
            self.board.display()
        };
        let width = width as usize;
        let height = height as usize;
        if width > height {
            for (row, dst) in self
                .raster
                .chunks_exact(native)
                .zip(rgba.chunks_exact_mut(width * 4))
            {
                for (&value, pixel) in row[left..left + width]
                    .iter()
                    .zip(dst.as_chunks_mut::<4>().0)
                {
                    *pixel = color(ram.palette[(value & 0x7fff) as usize]);
                }
            }
        } else {
            let clockwise = self.board == Board::Hotdogst;
            for (y, dst) in rgba
                .as_chunks_mut::<{ HEIGHT * 4 }>()
                .0
                .iter_mut()
                .enumerate()
            {
                let x = left + if clockwise { y } else { height - 1 - y };
                for (i, pixel) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let line = if clockwise { HEIGHT - 1 - i } else { i };
                    let pen = self.raster[line * native + x] & 0x7fff;
                    *pixel = color(ram.palette[pen as usize]);
                }
            }
        }
    }

    fn draw_sprites(&mut self, stride: u32) {
        if self.objects.is_empty() {
            return;
        }
        let width = self.board.raster().0;
        let regs = &self.latched[BANK_WORDS..];
        let simple = matches!(self.board, Board::Donpachi | Board::Ddonpach);
        let fixed = !simple && regs[2] & 0x3000 != 0;
        // Boards with a 384-pixel visible raster have a longer scanline.
        let line_clocks = if matches!(
            self.board,
            Board::Hotdogst | Board::Metmqstr | Board::Cellage
        ) {
            512
        } else {
            448
        };
        let sprite_palette = if self.board.takumi() || self.board == Board::Ppsatan {
            0x3c00
        } else {
            0
        };
        let mut budget = line_clocks * 272 * 2;
        let mask = self.objects.len().next_power_of_two() - 1;
        for entry in self.latched[..BANK_WORDS].as_chunks::<8>().0 {
            budget -= 32;
            if budget < 0 {
                break;
            }
            let (attr, code, position, scale, size) = if simple {
                (
                    entry[0],
                    entry[1],
                    [entry[2], entry[3]],
                    [256, 256],
                    entry[4],
                )
            } else {
                (
                    entry[2],
                    entry[3],
                    [entry[0], entry[1]],
                    [entry[4], entry[5]],
                    entry[6],
                )
            };
            let w = i32::from((size >> 8) & 31) * 16;
            let h = i32::from(size & 31) * 16;
            if w == 0 || h == 0 {
                continue;
            }
            let x = Axis::new(position[0], w, scale[0], fixed, attr & 8 != 0);
            let y = Axis::new(position[1], h, scale[1], fixed, attr & 4 != 0);
            let clipped = x.offscreen(width) || y.offscreen(HEIGHT);
            if !simple || !clipped {
                budget -= w * h;
                if budget < 0 {
                    break;
                }
            }
            if clipped {
                continue;
            }
            let x = x.screen_flip(width, regs[0]);
            let y = y.screen_flip(HEIGHT, regs[1]);
            let base = ((usize::from(attr & 3) << 16) | usize::from(code)) << 8;
            let rank = u32::from((attr >> 4) & 3) << 20;
            let bank = sprite_palette + u32::from((attr >> 8) & 63) * stride;

            // Forward mapping is intentional. Enlargement inserts gaps, and
            // when shrinking the last opaque source pixel at a position wins.
            for iy in 0..h {
                let dy = y.destination(iy);
                if !(0..HEIGHT as i32).contains(&dy) {
                    continue;
                }
                let src = base + (y.source(iy) * w) as usize;
                let dst = &mut self.raster[dy as usize * width..][..width];
                if x.step == 256 {
                    // One pixel for one: cut the row to the screen and copy it.
                    let from = (-x.origin).max(0);
                    let to = w.min(width as i32 - x.origin);
                    let first = src & mask;
                    if let Some(row) = self.objects.get(first..first + w as usize) {
                        let dst = &mut dst[(x.origin + from) as usize..(x.origin + to) as usize];
                        let paint = |out: &mut u32, pen: u8| {
                            if pen != 0 {
                                *out = rank | bank | u32::from(pen);
                            }
                        };
                        if x.reverse {
                            let row = &row[(w - to) as usize..(w - from) as usize];
                            let pens = row.iter().rev();
                            dst.iter_mut().zip(pens).for_each(|(d, &p)| paint(d, p));
                        } else {
                            let row = &row[from as usize..to as usize];
                            dst.iter_mut().zip(row).for_each(|(d, &p)| paint(d, p));
                        }
                        continue;
                    }
                }
                for ix in 0..w {
                    let dx = x.destination(ix);
                    if !(0..width as i32).contains(&dx) {
                        continue;
                    }
                    let address = (src + x.source(ix) as usize) & mask;
                    let pen = self.objects.get(address).copied().unwrap_or(0);
                    if pen != 0 {
                        // The 013 resolves list order before the layer mixer.
                        dst[dx as usize] = rank | bank | u32::from(pen);
                    }
                }
            }
        }
    }
}

struct Axis {
    origin: i32,
    length: i32,
    extent: i32,
    step: i32,
    reverse: bool,
}

impl Axis {
    fn new(raw: u16, length: i32, scale: u16, fixed: bool, reverse: bool) -> Self {
        let step = i32::from(scale);
        let extent = (length * step) >> 8;
        // Convert the 10-bit or signed 9.6 coordinate to a common 8-bit fraction.
        let mut pos = i32::from(raw) << if fixed { 2 } else { 8 };
        if extent <= 1 {
            pos -= 128;
        }
        if reverse && step != 256 {
            pos += if fixed {
                length * (256 - step) - 128
            } else {
                (length - extent) << 8
            };
        }
        let origin = (((pos >> 8) + 512) & 1023) - 512;
        Self {
            origin,
            length,
            extent,
            step,
            reverse,
        }
    }

    fn offscreen(&self, bound: usize) -> bool {
        self.origin + self.extent <= 0 || self.origin >= bound as i32
    }

    fn screen_flip(mut self, bound: usize, reg: u16) -> Self {
        if reg & 0x8000 != 0 {
            self.origin = bound as i32 - self.origin - self.extent;
            self.reverse = !self.reverse;
        }
        self
    }

    fn source(&self, i: i32) -> i32 {
        if self.reverse { self.length - 1 - i } else { i }
    }

    fn destination(&self, i: i32) -> i32 {
        self.origin + ((i * self.step) >> 8)
    }
}

fn draw_layer(
    raster: &mut [u32],
    gfx: &[u8],
    ram: &VideoRam,
    layer: usize,
    stride: u32,
    board: Board,
) {
    let width = board.raster().0;
    let text_only = layer == 2 && matches!(board, Board::Donpachi | Board::Ddonpach);
    let (base, stride, mask) = match (board, layer) {
        (Board::Agallet, 2) => (0xc00, 64, 15),
        (Board::Agallet, 1) => (0x800, 16, 63),
        (Board::Hotdogst | Board::Ppsatan, _) => (0, 16, 63),
        _ => (64 * stride, stride, 63),
    };
    let [cx, cy, mode] = ram.ctrl[layer];
    let count = gfx.len() / 64;
    if count == 0 || mode & 0x10 != 0 {
        return;
    }
    let tiles = &ram.layers[layer];
    let large = !text_only && cy & 0x2000 != 0;
    let flip_x = cx & 0x8000 == 0;
    let flip_y = cy & 0x8000 == 0;
    let align = 18 - layer as i32 - if large { 0 } else { 8 };
    let fine_x = match (board, layer, flip_x) {
        (Board::Cellage, _, false) => 48,
        (Board::Ppsatan, 0, false) => 2,
        (Board::Ppsatan, 1, false) => 1,
        (Board::Ppsatan, 2, true) => -57,
        _ => 0,
    };
    let sx = fine_x + i32::from(cx & 511) - i32::from(ram.regs[0])
        + if flip_x { align + 2 } else { -align };
    let sy = i32::from(cy & 511) - i32::from(ram.regs[1]) + if flip_y { -16 } else { 18 };
    let tie = (1 + 4 * u32::from(mode & 3) + layer as u32) << 16;

    for (line, row) in raster.chunks_exact_mut(width).enumerate() {
        let y = if flip_y { HEIGHT - 1 - line } else { line };
        let source_y = y as i32 + sy;
        let table = 0x800 + 2 * ((source_y + if flip_y { 1 } else { -1 }) as usize & 511);
        let wy = if !text_only && cy & 0x4000 != 0 {
            usize::from(tiles[table + 1])
        } else {
            source_y as usize
        } & 511;
        let offset = if !text_only && cx & 0x4000 != 0 {
            i32::from(tiles[table])
        } else {
            0
        };
        let mut wx = (sx + offset) as usize & 511;
        let mut x = 0;
        while x < width {
            let index = if large {
                2 * ((wy >> 4) * 32 + (wx >> 4))
            } else {
                0x2000 + 2 * ((wy >> 3) * 64 + (wx >> 3))
            };
            let attr = tiles[index];
            let number = usize::from(tiles[index + 1]);
            let code = if large {
                // Each 16-pixel tile is four consecutive 8-pixel tiles.
                number * 4 + ((wy >> 3) & 1) * 2 + ((wx >> 3) & 1)
            } else {
                (usize::from(attr & 3) << 16) | number
            };
            let palette = base + u32::from((attr >> 8) & mask) * stride;
            let priority = (u32::from(attr >> 14) << 20) | tie;
            let start = (code % count) * 64 + (wy & 7) * 8 + (wx & 7);
            let span = (8 - (wx & 7)).min(width - x);
            let pens = &gfx[start..start + span];
            // Most of a layer is empty.
            if pens.iter().any(|&p| p != 0) {
                let paint = |out: &mut u32, pen: u8| {
                    if pen != 0 && priority > *out {
                        *out = priority | palette | u32::from(pen);
                    }
                };
                if flip_x {
                    let dst = &mut row[width - x - span..width - x];
                    dst.iter_mut()
                        .rev()
                        .zip(pens)
                        .for_each(|(d, &p)| paint(d, p));
                } else {
                    let dst = &mut row[x..x + span];
                    dst.iter_mut().zip(pens).for_each(|(d, &p)| paint(d, p));
                }
            }
            x += span;
            wx = (wx + span) & 511;
        }
    }
}

fn color(word: u16) -> [u8; 4] {
    let expand = |n: u16| {
        let v = (n & 31) as u8;
        (v << 3) | (v >> 2)
    };
    [expand(word >> 5), expand(word >> 10), expand(word), 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(board: Board, regions: &[(&str, Vec<u8>)]) -> (Video, VideoRam) {
        let mut roms = LoadedRomSet::default();
        for (name, bytes) in regions {
            roms.regions.insert(name.to_string(), bytes.clone());
        }
        (Video::new(board, &mut roms), VideoRam::default())
    }

    fn frame(video: &mut Video, ram: &VideoRam) -> Vec<u8> {
        let mut rgba = vec![0; WIDTH * HEIGHT * 4];
        video.render(ram, &mut rgba);
        rgba
    }

    fn native_pixel(rgba: &[u8], x: usize, y: usize) -> &[u8] {
        let i = 4 * ((WIDTH - 1 - x) * HEIGHT + y);
        &rgba[i..i + 4]
    }

    #[test]
    fn distinct_pixel_wiring() {
        assert_eq!(Packing::HighFirst.decode(vec![0xa2]), [10, 2]);
        assert_eq!(Packing::LowFirst.decode(vec![0xa2]), [2, 10]);
        assert_eq!(Packing::Tile8.decode(vec![0x12, 0x34]), [0x31, 0x42]);
        assert_eq!(
            Packing::Sprite8.decode(vec![0x12, 0x34, 0x56, 0x78]),
            [0x48, 0x37, 0x26, 0x15]
        );
    }

    #[test]
    fn ddonpach_text_forces_small_tiles_and_rotates_to_portrait() {
        let mut tiles = vec![0; 128];
        tiles[64..66].copy_from_slice(&[0x12, 0x34]);
        let (mut video, mut ram) = fixture(Board::Ddonpach, &[("layer2", tiles)]);
        ram.ctrl[2] = [0x8008, 0xa1ee, 0];
        ram.layers[2][0x2000..0x2002].copy_from_slice(&[0x0500, 1]);
        ram.palette[0x4531] = 0x03e0;
        ram.palette[0x4542] = 0x7c00;
        ram.palette[0x7f00] = 0x001f;
        let rgba = frame(&mut video, &ram);
        let bottom = 319 * 240 * 4;
        assert_eq!(rgba[bottom..bottom + 4], [255, 0, 0, 255]);
        assert_eq!(native_pixel(&rgba, 1, 0), [0, 255, 0, 255]);
        assert_eq!(native_pixel(&rgba, 2, 0), [0, 0, 255, 255]);
    }

    #[test]
    fn sprite_bank_is_latched_clipped_and_restored_independently() {
        let mut objects = vec![0; 128];
        objects[0] = 0xab;
        let (mut video, mut ram) = fixture(Board::Ddonpach, &[("sprites0", objects)]);
        ram.regs[4] = 2;
        ram.sprites[0x4000..0x4005].copy_from_slice(&[0x0300, 0, 0x03ff, 0, 0x0101]);
        ram.palette[0x30b] = 0x7fff;
        video.latch_sprites(&ram);
        ram.regs[4] = 0;
        ram.sprites.fill(0);
        let rgba = frame(&mut video, &ram);
        assert_eq!(native_pixel(&rgba, 0, 0), [255; 4]);
        assert_eq!(native_pixel(&rgba, 1, 0), [0, 0, 0, 255]);

        let mut state = vec![];
        video.save(&mut state);
        video.reset();
        assert!(video.load(&mut &state[..state.len() - 1]).is_err());
        state.push(0);
        assert!(video.load_exact(&state).is_err());
        state.pop();
        assert_ne!(frame(&mut video, &ram), rgba);
        video.load_exact(&state).unwrap();
        assert_eq!(frame(&mut video, &ram), rgba);
    }

    #[test]
    fn layer_wins_tie_against_final_sprite_in_list() {
        let (mut video, mut ram) = fixture(
            Board::Donpachi,
            &[("layer0", vec![0x11; 32]), ("sprites0", vec![0x22; 128])],
        );
        ram.ctrl[0] = [0x800a, 0x81ee, 0];
        ram.sprites[0..5].copy_from_slice(&[0x30, 0, 0, 0, 0x0101]);
        ram.sprites[8..13].copy_from_slice(&[0, 0, 8, 0, 0x0101]);
        ram.palette[0x401] = 0x7c00;
        ram.palette[2] = 0x001f;
        video.latch_sprites(&ram);
        let rgba = frame(&mut video, &ram);
        assert_eq!(native_pixel(&rgba, 0, 0), [0, 0, 255, 255]);
        assert_eq!(native_pixel(&rgba, 8, 0), [0, 255, 0, 255]);
    }

    #[test]
    fn line_effects_select_quadrants_of_large_tile() {
        let tiles = [0x11, 0x22, 0x33, 0x44].map(|byte| [byte; 32]).concat();
        let (mut video, mut ram) = fixture(Board::Donpachi, &[("layer0", tiles)]);
        ram.ctrl[0] = [0xc012, 0xe1ee, 0];
        // First scan line reads the last pair in the wrapping line table.
        ram.layers[0][0xbfe..0xc00].copy_from_slice(&[8, 8]);
        ram.palette[0x404] = 0x7fff;
        ram.palette[0x403] = 0x03e0;
        ram.palette[0x401] = 0x7c00;
        let rgba = frame(&mut video, &ram);
        assert_eq!(native_pixel(&rgba, 0, 0), [255; 4]);
        assert_eq!(native_pixel(&rgba, 8, 0), [255, 0, 0, 255]);
        assert_eq!(native_pixel(&rgba, 0, 1), [0, 255, 0, 255]);
    }

    #[test]
    fn feveron_zoom_spaces_pixels_over_backdrop() {
        let mut objects = vec![0; 128];
        objects[0] = 0x21;
        let (mut video, mut ram) = fixture(Board::Feveron, &[("sprites0", objects)]);
        ram.regs[5] = 0x3000;
        ram.sprites[..7].copy_from_slice(&[2 * 64, 3 * 64, 0, 0, 512, 256, 0x0101]);
        ram.palette[0x3f0] = 0x03e0;
        ram.palette[1] = 0x7c00;
        ram.palette[2] = 0x001f;
        video.latch_sprites(&ram);
        let rgba = frame(&mut video, &ram);
        assert_eq!(native_pixel(&rgba, 2, 3), [0, 255, 0, 255]);
        assert_eq!(native_pixel(&rgba, 3, 3), [255, 0, 0, 255]);
        assert_eq!(native_pixel(&rgba, 4, 3), [0, 0, 255, 255]);
    }

    #[test]
    fn esprade_and_guwange_use_full_sprite_palette_and_flip_about_screen() {
        for board in [Board::Esprade, Board::Guwange] {
            let mut objects = vec![0; 256];
            objects[..4].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
            let (mut video, mut ram) = fixture(board, &[("sprites0", objects)]);
            ram.regs[..2].fill(0x8000);
            ram.sprites[..7].copy_from_slice(&[0, 0, 0x3f00, 0, 256, 256, 0x0101]);
            ram.palette[0x3f48] = 0x03e0;
            ram.palette[0x3f37] = 0x7c00;
            video.latch_sprites(&ram);
            let rgba = frame(&mut video, &ram);
            assert_eq!(native_pixel(&rgba, 319, 239), [255, 0, 0, 255]);
            assert_eq!(native_pixel(&rgba, 318, 239), [0, 255, 0, 255]);
        }
    }

    #[test]
    fn tile_priority_precedes_layer_priority_and_number() {
        let (mut video, mut ram) = fixture(
            Board::Donpachi,
            &[("layer0", vec![0x11; 32]), ("layer1", vec![0x22; 32])],
        );
        ram.ctrl[0] = [0x800a, 0x81ee, 0];
        ram.ctrl[1] = [0x8009, 0x81ee, 0];
        ram.palette[0x401] = 0x7c00;
        ram.palette[0x402] = 0x001f;
        let pixel = |v: &mut Video, ram: &VideoRam| native_pixel(&frame(v, ram), 0, 0).to_vec();
        assert_eq!(pixel(&mut video, &ram), [0, 0, 255, 255]);
        ram.ctrl[0][2] = 3;
        assert_eq!(pixel(&mut video, &ram), [0, 255, 0, 255]);
        ram.layers[1][0x2000] = 0x4000;
        assert_eq!(pixel(&mut video, &ram), [0, 0, 255, 255]);
        ram.ctrl[1][2] = 0x10;
        assert_eq!(pixel(&mut video, &ram), [0, 255, 0, 255]);
    }
}
