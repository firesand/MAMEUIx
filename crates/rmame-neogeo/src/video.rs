//! Neo Geo LSPC video. Hardware lines 16..240 make up the visible raster.
//! The C-ROM input is interleaved by byte, with C1 on the even lane.

#[cfg(test)]
mod tests;

pub const NEOGEO_WIDTH: usize = 320;
pub const NEOGEO_HEIGHT: usize = 224;
const FIRST_LINE: usize = 16;
const SPRITE_COUNT: usize = 381;
const LINE_LIMIT: usize = 96;

type Pixel = [u8; 4];
type Palette = [Pixel; 4096];
type Vram = [u16; 0x10000];

// The five digital inputs drive a resistor ladder. The palette's dark bit
// and the board's shadow latch each switch in a pull-down. Use whole ohms
// for the combined resistance, matching MAME's resistor model.
const fn dac(pull_down: u16) -> [u8; 32] {
    let resistors = [3900., 2200., 1000., 470., 220.];
    let mut total = if pull_down == 0 {
        0.
    } else {
        1. / pull_down as f64
    };
    let mut i = 0;
    while i < 5 {
        total += 1. / resistors[i];
        i += 1;
    }
    let mut values = [0; 32];
    let mut code = 0;
    while code < values.len() {
        let mut high = 0.;
        let mut bit = 0;
        while bit < 5 {
            if code & (1 << bit) != 0 {
                high += 1. / resistors[bit];
            }
            bit += 1;
        }
        values[code] = (255. * high / total + 0.5) as u8;
        code += 1;
    }
    values
}

// The fourth load is the parallel combination of both pull-downs.
const LEVELS: [[u8; 32]; 4] = [dac(0), dac(8200), dac(150), dac(147)];

/// Convert a 16-bit palette word with the global shadow latch off.
pub fn neogeo_color_to_rgba(raw: u16) -> Pixel {
    neogeo_color_to_rgba_shadow(raw, false)
}

/// Convert D-R0-G0-B0-R4..1-G4..1-B4..1 to RGBA8 at either shadow setting.
#[inline]
pub fn neogeo_color_to_rgba_shadow(raw: u16, shadow: bool) -> Pixel {
    let word = raw as usize;
    let levels = &LEVELS[(word >> 15) | ((shadow as usize) << 1)];
    let channel =
        |shift: usize, lsb: usize| levels[(((word >> shift) & 15) << 1) | ((word >> lsb) & 1)];
    [channel(8, 14), channel(4, 13), channel(0, 12), 255]
}

// The horizontal shrink circuit enables source columns in a fixed order.
// Bit x selects source column x before any per-tile horizontal flip.
const X_MASKS: [u16; 16] = {
    let order = [8, 4, 12, 2, 14, 6, 10, 0, 9, 3, 15, 7, 13, 1, 11, 5];
    let mut masks = [0; 16];
    let mut mask = 0;
    let mut i = 0;
    while i < 16 {
        mask |= 1 << order[i];
        masks[i] = mask;
        i += 1;
    }
    masks
};

// The LO ROM supplies a tile number and row for a 256-line half-strip.
// The second half addresses it backwards. Tall strips repeat the shrunk
// halves, alternating direction on each turn.
#[inline]
fn source_row(lo: &[u8], dy: usize, zoom: usize, rows: usize) -> usize {
    let mut mirror = dy >= 256;
    let mut row = if mirror { 511 - dy } else { dy };
    if rows > 32 {
        let height = zoom + 1;
        row %= 2 * height;
        if row >= height {
            row = 2 * height - 1 - row;
            mirror = !mirror;
        }
    }
    // The built-in demo has no LO chip and uses full-height sprites.
    let address = (zoom << 8) | row;
    let source = lo.get(address).copied().unwrap_or(row as u8) as usize;
    if mirror { 511 - source } else { source }
}

fn list_address(line: usize) -> usize {
    0x8600 + (line & 1) * 0x80
}

// The LSPC buffers strip numbers, including horizontally clipped strips.
// It consults the tile, zoom and coordinate registers again at draw time.
fn select_sprites(line: usize, scb3: &[u16], list: &mut [u16]) {
    let mut count = 0;
    let mut visible = false;
    for (id, &control) in scb3.iter().take(SPRITE_COUNT).enumerate() {
        if control & 0x40 == 0 {
            let dy = (line + (control >> 7) as usize) & 511;
            visible = dy < (control & 63) as usize * 16;
        }
        if visible {
            list[count] = id as u16;
            count += 1;
            if count == LINE_LIMIT {
                break;
            }
        }
    }
    list[count..=LINE_LIMIT].fill(0);
}

/// Latch the even or odd sprite list in CPU-visible VRAM at the start of a line.
pub fn prepare_neogeo_scanline(line: usize, vram: &mut Vram) {
    let (registers, list) = vram.split_at_mut(list_address(line));
    select_sprites(line, &registers[0x8200..], list);
}

/// How the text layer reaches tiles beyond the first 4,096. Games keep the
/// bank numbers in video memory that is never shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextBanks {
    One,
    /// A list of rows from where on another bank applies.
    ByRow,
    /// Six two-bit numbers a word, one for each cell.
    ByCell,
}

impl TextBanks {
    /// The bank of a row, or zero if it depends on the cell.
    fn for_row(self, vram: &Vram, row: usize) -> usize {
        if self != Self::ByRow {
            return 0;
        }
        let row = row.wrapping_sub(2) & 31;
        let (mut bank, mut at, mut entry) = (0, 0, 0x7500);
        while at <= row {
            let next = vram[entry + 0x80];
            if vram[entry] == 0x0200 && next & 0xff00 == 0xff00 {
                bank = usize::from(next & 3);
                at += 1;
            }
            at += 1;
            entry += 2;
        }
        bank ^ 3
    }

    fn for_cell(self, vram: &Vram, row: usize, col: usize) -> usize {
        if self != Self::ByCell {
            return 0;
        }
        let word = vram[0x7500 + (row.wrapping_sub(1) & 31) + 32 * (col / 6)];
        usize::from(!word >> ((5 - col % 6) * 2) & 3)
    }
}

struct Graphics<'a> {
    vram: &'a Vram,
    palette: &'a Palette,
    sprites: &'a [u8],
    fixed: &'a [u8],
    text_banks: TextBanks,
    lo: &'a [u8],
    animation: Option<u8>,
}

impl Graphics<'_> {
    fn sprites(&self, line: usize, pixels: &mut [Pixel], list: &[u16]) {
        let count = self.sprites.len() / 128;
        if count == 0 {
            return;
        }
        // Cartridge address lines wrap at a power of two. Unpopulated
        // sockets in a partial bank (e.g. Samurai Shodown) read as blank.
        let mask = count.next_power_of_two() - 1;
        // Empty slots repeat sprite zero, including when SCB3[0] has zero
        // height. Painting the trailing run once gives the same result.
        let used = list.iter().rposition(|&id| id != 0).map_or(0, |i| i + 1);
        let (mut next_x, mut rows, mut zoom_y, mut dy) = (1, 0, 0, line);
        for &slot in list.iter().take(used + 1) {
            let id = (slot & 0x1ff) as usize;
            let zoom = self.vram[0x8000 + id] as usize;
            let y_control = self.vram[0x8200 + id] as usize;
            // Chained strips use the previous strip's right edge and inherit
            // all vertical parameters. Horizontal zoom belongs to each strip.
            if y_control & 0x40 == 0 {
                next_x = (self.vram[0x8400 + id] >> 7) as usize;
                rows = y_control & 63;
                zoom_y = zoom & 255;
                dy = (line + (y_control >> 7)) & 511;
            }
            let x = next_x;
            let zoom_x = (zoom >> 8) & 15;
            next_x = (x + zoom_x + 1) & 511;
            if rows != 0 && dy >= rows * 16 {
                continue;
            }
            if x < NEOGEO_WIDTH || x + zoom_x >= 512 {
                let source = source_row(self.lo, dy, zoom_y, rows);
                let scb1 = 64 * id + (source / 16) * 2;
                let attr = self.vram[scb1 + 1] as usize;
                let mut code = self.vram[scb1] as usize | ((attr & 0xf0) << 12);
                if let Some(counter) = self.animation {
                    let bits = match attr & 12 {
                        0 => 0,
                        4 => 3,
                        _ => 7,
                    };
                    code = (code & !bits) | (counter as usize & bits);
                }
                let offset = (code & mask) * 128;
                if let Some(tile) = self.sprites.get(offset..offset + 128) {
                    let colors = &self.palette[(attr >> 8) * 16..];
                    let y = (source & 15) ^ if attr & 2 != 0 { 15 } else { 0 };
                    draw_strip_row(pixels, tile, colors, x, y, X_MASKS[zoom_x], attr & 1 != 0);
                }
            }
        }
    }

    fn fixed(&self, line: usize, pixels: &mut [Pixel]) {
        let count = self.fixed.len() / 32;
        if count == 0 {
            return;
        }
        let row_bank = self.text_banks.for_row(self.vram, line / 8);
        let (cells, _) = pixels.as_chunks_mut::<8>();
        for (col, cell) in cells.iter_mut().enumerate() {
            // The 40x32 FIX tile map is column-major. Rows 2..29 are visible.
            let entry = self.vram[0x7000 + col * 32 + line / 8] as usize;
            let bank = row_bank | self.text_banks.for_cell(self.vram, line / 8, col);
            let base = ((bank << 12 | entry & 0xfff) % count) * 32 + (line & 7);
            let colors = &self.palette[(entry >> 12) * 16..];
            let (pairs, _) = cell.as_chunks_mut::<2>();
            for (pair, offset) in pairs.iter_mut().zip([16, 24, 0, 8]) {
                let byte = self.fixed[base + offset] as usize;
                if byte & 15 != 0 {
                    pair[0] = colors[byte & 15];
                }
                if byte >> 4 != 0 {
                    pair[1] = colors[byte >> 4];
                }
            }
        }
    }

    fn draw(&self, line: usize, list: &[u16], fb_rgba: &mut [u8]) {
        let start = (line - FIRST_LINE) * NEOGEO_WIDTH * 4;
        let (row, _) = fb_rgba[start..start + NEOGEO_WIDTH * 4].as_chunks_mut::<4>();
        row.fill(self.palette[0xfff]);
        self.sprites(line, row, &list[..LINE_LIMIT]);
        self.fixed(line, row);
    }
}

/// One bit plane of eight pixels, lowest bit first, spread over eight bytes.
const SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut x = 0;
        while x < 8 {
            table[i] |= ((i as u64 >> x) & 1) << (8 * x);
            x += 1;
        }
        i += 1;
    }
    table
};

// In each row, even bytes hold planes 0/1 and odd bytes planes 2/3.
// The left half of the tile starts 64 bytes after the right half.
#[inline]
fn draw_strip_row(
    pixels: &mut [Pixel],
    tile: &[u8],
    colors: &[Pixel],
    mut x: usize,
    y: usize,
    mut columns: u16,
    flip: bool,
) {
    let half = |start: usize| {
        let planes: [u8; 4] = *tile[start + 4 * y..].first_chunk().unwrap();
        let [a, b, c, d] = planes.map(|p| SPREAD[usize::from(p)]);
        a | c << 1 | b << 2 | d << 3
    };
    let (left, right) = (half(64), half(0));
    if left | right == 0 {
        return;
    }
    let row = if flip {
        [right.swap_bytes(), left.swap_bytes()]
    } else {
        [left, right]
    };
    let colors: &[Pixel; 16] = colors.first_chunk().unwrap();
    if columns == 0xffff && x + 16 <= NEOGEO_WIDTH {
        let (blocks, _) = pixels[x..x + 16].as_chunks_mut::<8>();
        for (block, pens) in blocks.iter_mut().zip(row) {
            if pens == 0 {
                continue;
            }
            for (out, pen) in block.iter_mut().zip(pens.to_le_bytes()) {
                if pen != 0 {
                    *out = colors[usize::from(pen & 15)];
                }
            }
        }
        return;
    }
    while columns != 0 {
        let src = columns.trailing_zeros() as usize;
        columns &= columns - 1;
        if x < NEOGEO_WIDTH {
            let pen = (row[src / 8] >> (8 * (src & 7))) as usize & 15;
            if pen != 0 {
                pixels[x] = colors[pen];
            }
        }
        x = (x + 1) & 511;
    }
}

/// Draw one hardware scanline using the list from [`prepare_neogeo_scanline`]
/// and the current VRAM and palette bank. Blank lines leave the frame untouched.
#[allow(clippy::too_many_arguments)]
pub fn render_neogeo_scanline(
    line: usize,
    vram: &Vram,
    palette_rgba: &Palette,
    c_rom: &[u8],
    s_rom: &[u8],
    text_banks: TextBanks,
    lo_rom: &[u8],
    auto_anim_counter: u8,
    auto_anim_disabled: bool,
    fb_rgba: &mut [u8],
) {
    if !(FIRST_LINE..FIRST_LINE + NEOGEO_HEIGHT).contains(&line) {
        return;
    }
    let gfx = Graphics {
        vram,
        palette: palette_rgba,
        sprites: c_rom,
        fixed: s_rom,
        text_banks,
        lo: lo_rom,
        animation: (!auto_anim_disabled).then_some(auto_anim_counter),
    };
    gfx.draw(line, &vram[list_address(line)..], fb_rgba);
}

/// Render a snapshot using the same registers for every visible scanline.
#[allow(clippy::too_many_arguments)]
pub fn render_neogeo_frame(
    vram: &Vram,
    palette_rgba: &Palette,
    c_rom: &[u8],
    s_rom: &[u8],
    text_banks: TextBanks,
    lo_rom: &[u8],
    auto_anim_counter: u8,
    auto_anim_disabled: bool,
    fb_rgba: &mut [u8],
) {
    let gfx = Graphics {
        vram,
        palette: palette_rgba,
        sprites: c_rom,
        fixed: s_rom,
        text_banks,
        lo: lo_rom,
        animation: (!auto_anim_disabled).then_some(auto_anim_counter),
    };
    let mut list = [0; LINE_LIMIT + 1];
    for line in FIRST_LINE..FIRST_LINE + NEOGEO_HEIGHT {
        select_sprites(line, &vram[0x8200..], &mut list);
        gfx.draw(line, &list, fb_rgba);
    }
}
