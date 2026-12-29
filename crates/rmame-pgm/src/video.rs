//! IGS023 tile and sprite planes. The tile chip is shared by packed 4-bit
//! text and 5-bit background graphics. Sprite opacity and colors use separate
//! ROMs, with one mask bit for each source pixel but no color for a hole.
use std::sync::Arc;

pub(crate) const WIDTH: usize = 448;
pub(crate) const HEIGHT: usize = 224;

#[derive(Clone)]
pub(crate) struct Video {
    tiles: Arc<[u8]>,
    colors: Arc<[u8]>,
    masks: Arc<[u8]>,
    pub bg: Vec<u16>,
    pub text: Vec<u16>,
    pub rows: Vec<u16>,
    pub palette: Vec<u16>,
    pub sprites: Vec<u16>,
    pub zoom: [u16; 32],
    pub latched_zoom: [u16; 32],
    pub registers: [u16; 6],
    // Temporary raster. Palette indices 0x400..0x7ff identify opaque BG.
    raster: Vec<u16>,
}

fn rgba(word: u16) -> [u8; 4] {
    let expand = |v: u16| ((v & 31) << 3 | (v & 31) >> 2) as u8;
    [expand(word >> 10), expand(word >> 5), expand(word), 255]
}

impl Video {
    pub fn new(tiles: Vec<u8>, colors: Vec<u8>, masks: Vec<u8>) -> Self {
        Self {
            tiles: tiles.into(),
            colors: colors.into(),
            masks: masks.into(),
            bg: vec![0; 0x800],
            text: vec![0; 0x1000],
            rows: vec![0; 0x800],
            palette: vec![0; 0xa00],
            sprites: vec![0; 0x800],
            zoom: [0; 32],
            latched_zoom: [0; 32],
            registers: [0; 6],
            raster: vec![0; WIDTH * HEIGHT],
        }
    }

    // 0x907000..7fff overlays the upper half of the text RAM mirror.
    pub fn ram(&mut self, addr: usize) -> &mut u16 {
        let word = (addr & 0x7fff) >> 1;
        match word {
            0..0x2000 => &mut self.bg[word & 0x7ff],
            0x2000..0x3800 => &mut self.text[word & 0xfff],
            _ => &mut self.rows[word & 0x7ff],
        }
    }

    pub fn register(&mut self, addr: usize) -> Option<&mut u16> {
        match addr & 0xfffe {
            n @ 0..=0xffe => Some(&mut self.sprites[n >> 1]),
            n @ 0x1000..=0x103e => Some(&mut self.zoom[(n - 0x1000) >> 1]),
            0x2000 => Some(&mut self.registers[0]),
            0x3000 => Some(&mut self.registers[1]),
            0x4000 => Some(&mut self.registers[2]),
            0x5000 => Some(&mut self.registers[3]),
            0x6000 => Some(&mut self.registers[4]),
            0xe000 => Some(&mut self.registers[5]),
            _ => None,
        }
    }

    pub fn latch_sprites(&mut self, work: &[u16]) {
        if self.registers[5] & 1 == 0 {
            return;
        }
        self.latched_zoom = self.zoom;
        for (source, dest) in work
            .as_chunks::<5>()
            .0
            .iter()
            .zip(self.sprites.as_chunks_mut::<8>().0)
        {
            dest[..5].copy_from_slice(source);
            dest[1] &= 0xfbff;
            dest[2] &= 0x7fff;
            if dest[4] & 0x7fff == 0 {
                break;
            }
        }
    }

    pub fn render(&mut self, portrait: bool, frame: &mut [u8]) {
        let [by, bx, _, ty, tx, ctrl] = self.registers;
        self.raster.fill(0x3ff);
        if ctrl & 0x1000 == 0 {
            tilemap::<32>(&self.bg, &self.tiles, &mut self.raster, bx, by, &self.rows);
        }
        if !self.masks.is_empty() && !self.colors.is_empty() {
            let rows = self.sprites.as_chunks::<8>().0;
            let count = rows.iter().take_while(|s| s[4] & 0x7fff != 0).count();
            for row in rows[..count].iter().rev() {
                if ctrl & 0x2000 != 0 && row[2] & 0x80 == 0 {
                    continue;
                }
                sprite(
                    row,
                    &self.latched_zoom,
                    &self.colors,
                    &self.masks,
                    &mut self.raster,
                );
            }
        }
        if ctrl & 0x0800 == 0 {
            tilemap::<8>(&self.text, &self.tiles, &mut self.raster, tx, ty, &[]);
        }
        let palette: [[u8; 4]; 0xa00] = std::array::from_fn(|i| rgba(self.palette[i]));
        let color = |pen: u16| palette[(pen & 0xfff) as usize];
        let (frame, _) = frame.as_chunks_mut::<4>();
        if !portrait {
            for (out, &pen) in frame.iter_mut().zip(&self.raster) {
                *out = color(pen);
            }
            return;
        }
        // The bottom row of an upright monitor is the first column scanned.
        for (column, out) in frame
            .as_chunks_mut::<HEIGHT>()
            .0
            .iter_mut()
            .rev()
            .enumerate()
        {
            let pens = self.raster[column..].iter().step_by(WIDTH);
            for (out, &pen) in out.iter_mut().zip(pens) {
                *out = color(pen);
            }
        }
    }
}

fn tilemap<const SIZE: usize>(
    map: &[u16],
    rom: &[u8],
    pixels: &mut [u16],
    scroll_x: u16,
    scroll_y: u16,
    rows: &[u16],
) {
    let text = SIZE == 8;
    let stride = if text { 32 } else { 640 };
    let count = rom.len() / stride;
    if count == 0 {
        return;
    }
    for (y, output) in pixels.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate() {
        let sy = scroll_y as usize + y;
        let sx = scroll_x as usize + if text { 0 } else { rows[y] as usize };
        let mut x = 0;
        while x < WIDTH {
            let col = sx + x;
            let entry = (((sy / SIZE) * 64 + ((col / SIZE) & 63)) * 2) & (map.len() - 1);
            let tile = map[entry] as usize % count;
            let attr = map[entry + 1] as usize;
            let mask = SIZE - 1;
            let flipx = if attr & 0x40 != 0 { mask } else { 0 };
            let flipy = if attr & 0x80 != 0 { mask } else { 0 };
            let v = (sy & mask) ^ flipy;
            let group = (attr >> 1) & 31;
            let last = (x + SIZE - (col & mask)).min(WIDTH);
            // Eight pixels at a time fill whole bytes at either depth.
            let line = &rom[tile * stride + v * if text { 4 } else { 20 }..];
            let (bits, clear, color) = if text {
                (4, 15, 0x800 + group * 16)
            } else {
                (5, 31, 0x400 + group * 32)
            };
            while x < last {
                let u = (sx + x) & mask;
                let block = (u ^ flipx) / 8 * bits;
                let mut packed = 0u64;
                for (n, &byte) in line[block..block + bits].iter().enumerate() {
                    packed |= u64::from(byte) << (8 * n);
                }
                let end = (x + 8 - (u & 7)).min(last);
                if packed != (1 << (8 * bits)) - 1 {
                    for (n, out) in output[x..end].iter_mut().enumerate() {
                        let pen = (packed >> ((((u + n) ^ flipx) & 7) * bits)) as usize & clear;
                        if pen != clear {
                            *out = (color + pen) as u16;
                        }
                    }
                }
                x = end;
            }
        }
    }
}

struct Scale {
    flags: u32,
    grow: bool,
}
impl Scale {
    fn new(coord: u16, table: &[u16; 32]) -> Self {
        let grow = coord & 0x8000 != 0;
        let mut id = ((coord >> 11) & 15) as usize;
        if grow {
            id = 16 - id;
        }
        let flags = match id {
            16 => 0,
            15 => 1,
            i => (table[i * 2] as u32) << 16 | table[i * 2 + 1] as u32,
        };
        Self { flags, grow }
    }
    fn copies(&self, n: usize) -> i32 {
        if self.flags & (1 << (n & 31)) == 0 {
            1
        } else if self.grow {
            2
        } else {
            0
        }
    }
    fn extent(&self, n: usize) -> i32 {
        let bits = (n / 32) as u32 * self.flags.count_ones()
            + (self.flags & ((1u32 << (n % 32)) - 1)).count_ones();
        if self.grow {
            n as i32 + bits as i32
        } else {
            n as i32 - bits as i32
        }
    }
}

fn word(data: &[u8], pos: usize) -> u16 {
    let offset = (pos * 2) & (data.len() - 1);
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

// A foreground sprite can cover the background. A sprite behind the
// background still claims its position against lower priority sprites.
fn sprite(row: &[u16], zoom: &[u16; 32], colors: &[u8], masks: &[u8], pixels: &mut [u16]) {
    let attr = row[2];
    let base = (attr >> 8 & 31) * 32;
    let under = attr & 0x80 != 0;
    let fx = attr & 0x2000 != 0;
    let fy = attr & 0x4000 != 0;
    let x = ((row[0] as i16) << 5 >> 5) as i32;
    let y = ((row[1] as i16) << 6 >> 6) as i32;
    let w = ((row[4] >> 9) & 63) as usize * 16;
    let h = (row[4] & 511) as usize;
    let sx = Scale::new(row[0], zoom);
    let sy = Scale::new(row[1], zoom);
    let width = sx.extent(w);
    let height = sy.extent(h);
    if x >= WIDTH as i32 || y >= HEIGHT as i32 || x + width <= 0 || y + height <= 0 {
        return;
    }
    let mut mask_addr = ((attr & 127) as usize) << 16 | row[3] as usize;
    let ptr = (word(masks, mask_addr) as usize) | ((word(masks, mask_addr + 1) as usize) << 16);
    mask_addr += 2;
    // Each color word holds three pens, used in order by the opaque pixels.
    let mut index = (ptr >> 2) * 3;
    let (plain_x, plain_y) = (sx.flags == 0, sy.flags == 0);
    let columns = 0..WIDTH as i32;
    let mut dy = 0;
    for v in 0..h {
        let ny = if plain_y { 1 } else { sy.copies(v) };
        let mut lines = [None; 2];
        for (iy, line) in (dy..dy + ny).zip(&mut lines) {
            let py = y + if fy { height - 1 - iy } else { iy };
            *line = (0..HEIGHT as i32)
                .contains(&py)
                .then_some(py as usize * WIDTH);
        }
        dy += ny;
        let shown = lines != [None; 2];
        let mut dx = 0;
        for group in 0..w / 16 {
            let mut solid = !word(masks, mask_addr);
            mask_addr += 1;
            let left = if fx { x + width - dx - 16 } else { x + dx };
            if solid == 0 || !shown || (plain_x && (left <= -16 || left >= WIDTH as i32)) {
                index += solid.count_ones() as usize;
                dx = if plain_x {
                    dx + 16
                } else {
                    sx.extent(group * 16 + 16)
                };
                continue;
            }
            let (mut pens, mut phase) = (word(colors, index / 3), index % 3);
            index += solid.count_ones() as usize;
            let start = dx;
            let mut bit = 0;
            while solid != 0 {
                let skip = solid.trailing_zeros() as usize;
                solid &= solid - 1;
                let color = base + ((pens >> (phase * 5)) & 31);
                phase += 1;
                if phase == 3 && solid != 0 {
                    phase = 0;
                    pens = word(colors, (index - solid.count_ones() as usize) / 3);
                }
                let nx = if plain_x {
                    dx = start + skip as i32;
                    1
                } else {
                    while bit < skip {
                        dx += sx.copies(group * 16 + bit);
                        bit += 1;
                    }
                    sx.copies(group * 16 + skip)
                };
                for ix in dx..dx + nx {
                    let px = x + if fx { width - 1 - ix } else { ix };
                    if !columns.contains(&px) {
                        continue;
                    }
                    for line in lines.iter().flatten() {
                        let dst = &mut pixels[line + px as usize];
                        if *dst & 0x8000 == 0 {
                            if !under || *dst < 0x400 {
                                *dst = color;
                            }
                            *dst |= 0x8000;
                        }
                    }
                }
            }
            dx = if plain_x {
                start + 16
            } else {
                sx.extent(group * 16 + 16)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_five_bit_packing_row_scroll_and_flips() {
        let mut rom = vec![0; 640];
        // 3, 29 and 10 straddle byte boundaries. A pen of 31 is transparent.
        let codes = [3u8, 29, 10, 31, 6, 7, 8, 9];
        for (x, pen) in codes.into_iter().enumerate() {
            for n in 0..5 {
                let b = x * 5 + n;
                rom[b / 8] |= ((pen >> n) & 1) << (b & 7);
            }
        }
        let mut map = vec![0; 2048];
        let mut output = vec![0x3ff; WIDTH];
        map[1] = 4;
        tilemap::<32>(&map, &rom, &mut output, 0, 0, &[1]);
        assert_eq!(&output[..4], &[0x45d, 0x44a, 0x3ff, 0x446]);
        map[1] = 0xc0;
        tilemap::<32>(&map, &rom, &mut output, 0, 31, &[0]);
        assert_eq!(output[31], 0x403);
        assert_eq!(output[30], 0x41d);
    }

    #[test]
    fn text_overlays_packed_pixels_and_rotates_with_the_monitor() {
        let mut tiles = vec![0xff; 640];
        tiles[0] = 0xf1;
        tiles[1] = 0x32;
        let mut v = Video::new(tiles, Vec::new(), Vec::new());
        v.palette[0x801] = 0x7c00;
        v.palette[0x802] = 0x03e0;
        v.palette[0x803] = 0x001f;
        v.palette[0x3ff] = 0x7fff;
        v.registers[5] = 0x1000;
        let mut out = vec![0; WIDTH * HEIGHT * 4];
        v.render(false, &mut out);
        assert_eq!(
            &out[..16],
            &[
                255, 0, 0, 255, 255, 255, 255, 255, 0, 255, 0, 255, 0, 0, 255, 255
            ]
        );
        v.render(true, &mut out);
        let i = (WIDTH - 1) * HEIGHT * 4;
        assert_eq!(&out[i..i + 4], &[255, 0, 0, 255]);
        v.registers[5] |= 0x800;
        v.render(false, &mut out);
        assert_eq!(&out[..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn sprite_dma_uses_five_words_per_entry_and_holds_when_disabled() {
        let mut v = Video::new(Vec::new(), Vec::new(), Vec::new());
        let work = [2, 0xffff, 0xffff, 6, 0x201, 5, 4, 3, 2, 0x8000];
        v.zoom[1] = 0x8000;
        v.latch_sprites(&work);
        assert_eq!(v.sprites[0], 0);
        v.registers[5] = 1;
        v.latch_sprites(&work);
        assert_eq!(&v.sprites[..5], &[2, 0xfbff, 0x7fff, 6, 0x201]);
        assert_eq!(&v.sprites[8..13], &work[5..]);
        assert_eq!(v.latched_zoom[1], 0x8000);
        v.registers[5] = 0;
        v.zoom.fill(0);
        v.latch_sprites(&[0; 5]);
        assert_eq!(v.sprites[0], 2);
        assert_eq!(v.latched_zoom[1], 0x8000);
    }

    #[test]
    fn sprite_holes_zoom_direction_and_priority_use_source_coverage() {
        // The mask header points to color word one. Opaque columns are
        // 0, 2, 3 and 4. Their four pens span two 15-bit packed words.
        let masks = [4, 0, 0, 0, 0xe2, 0xff, 0xff, 0xff];
        let colors = [0, 0, 0x41, 0x0c, 4, 0, 0, 0];
        let mut output = vec![0x3ff; WIDTH * HEIGHT];
        let mut zoom = [0; 32];
        zoom[3] = 1;
        let mut entry = [0, 0, 0x0100, 0, 0x201];
        sprite(&entry, &zoom, &colors, &masks, &mut output);
        assert_eq!(&output[..5], &[0x8021, 0x3ff, 0x8022, 0x8023, 0x8024]);
        output.fill(0x3ff);
        entry[0] = 1 << 11;
        sprite(&entry, &zoom, &colors, &masks, &mut output);
        assert_eq!(&output[..4], &[0x3ff, 0x8022, 0x8023, 0x8024]);
        output.fill(0x3ff);
        entry[0] = 0x8000 | 15 << 11;
        entry[2] |= 0x2000;
        sprite(&entry, &zoom, &colors, &masks, &mut output);
        assert_eq!(&output[15..17], &[0x8021, 0x8021]);
        output.fill(0x400);
        entry[0] = 0;
        entry[2] = 0x80;
        sprite(&entry, &zoom, &colors, &masks, &mut output);
        assert_eq!(output[0], 0x8400);
        entry[2] = 0;
        sprite(&entry, &zoom, &colors, &masks, &mut output);
        assert_eq!(output[0], 0x8400);
    }
}
