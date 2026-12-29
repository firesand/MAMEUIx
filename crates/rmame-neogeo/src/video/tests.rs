use super::*;

// A color records the palette address that supplied it.
const BACKDROP: u16 = 0xfff;

struct Scene {
    vram: Box<Vram>,
    palette: Palette,
    c: Vec<u8>,
    s: Vec<u8>,
    text_banks: TextBanks,
    lo: Vec<u8>,
    animation: Option<u8>,
    frame: Vec<u8>,
}

impl Scene {
    fn new() -> Self {
        let mut vram = Box::new([0; 0x10000]);
        vram[0x8400] = 380 << 7; // Park the padding sprite off-screen.
        Self {
            vram,
            palette: std::array::from_fn(|i| [(i >> 8) as u8, i as u8, 0, 255]),
            c: vec![0; 128],
            s: vec![],
            text_banks: TextBanks::One,
            lo: vec![],
            animation: None,
            frame: vec![0; NEOGEO_WIDTH * NEOGEO_HEIGHT * 4],
        }
    }

    fn place(&mut self, id: usize, x: u16, top: u16, rows: u16) {
        self.vram[0x8000 + id] = 0x0fff;
        self.vram[0x8200 + id] = ((512 - top) << 7) | rows;
        self.vram[0x8400 + id] = x << 7;
    }

    fn draw_latched(&mut self, line: usize) {
        render_neogeo_scanline(
            line,
            &self.vram,
            &self.palette,
            &self.c,
            &self.s,
            self.text_banks,
            &self.lo,
            self.animation.unwrap_or(0),
            self.animation.is_none(),
            &mut self.frame,
        );
    }

    fn line(&mut self, line: usize) -> [u16; NEOGEO_WIDTH] {
        prepare_neogeo_scanline(line, &mut self.vram);
        self.draw_latched(line);
        let base = (line - FIRST_LINE) * NEOGEO_WIDTH * 4;
        std::array::from_fn(|x| {
            let i = base + x * 4;
            u16::from_be_bytes([self.frame[i], self.frame[i + 1]])
        })
    }
}

#[test]
fn palette_uses_split_channel_bits_and_independent_pull_downs() {
    assert_eq!(neogeo_color_to_rgba(0x8000), [0, 0, 0, 255]);
    assert_eq!(neogeo_color_to_rgba(0x4018), [8, 14, 138, 255]);
    assert_eq!(neogeo_color_to_rgba(0x7fff), [255; 4]);
    assert_eq!(neogeo_color_to_rgba(0xffff), [251, 251, 251, 255]);
    assert_eq!(
        neogeo_color_to_rgba_shadow(0x7fff, true),
        [142, 142, 142, 255]
    );
    assert_eq!(
        neogeo_color_to_rgba_shadow(0xffff, true),
        [141, 141, 141, 255]
    );
}

#[test]
fn interleaved_planes_half_order_and_flips_are_independent() {
    let mut s = Scene::new();
    s.place(1, 0, 16, 1);
    s.c[64..68].copy_from_slice(&[1, 2, 4, 8]);
    s.c[0] = 0x80;
    s.vram[65] = 0x3400;
    let row = s.line(16);
    assert_eq!(row[..4], [0x341, 0x344, 0x342, 0x348]);
    assert_eq!(row[15], 0x341);
    s.vram[65] |= 1;
    assert_eq!(s.line(16)[12..16], [0x348, 0x342, 0x344, 0x341]);
    s.vram[65] |= 2;
    assert_eq!(s.line(16)[0], BACKDROP);
    assert_eq!(s.line(31)[12..16], [0x348, 0x342, 0x344, 0x341]);
    assert_eq!(s.line(32)[0], BACKDROP);
}

#[test]
fn shrink_selects_columns_before_wrapping_and_chaining() {
    let mut s = Scene::new();
    s.place(1, 510, 16, 1);
    s.vram[0x8001] = 0x03ff; // Four outputs from source columns 2, 4, 8, 12.
    s.c[64] = 1 << 2;
    s.c[66] = 1 << 4;
    s.c[1] = 1;
    s.c[3] = 1 << 4;
    s.vram[0x8202] = 0x40; // One output, from source column 8.
    s.vram[129] = 0x0200;
    assert_eq!(s.line(16)[..4], [4, 8, 0x24, BACKDROP]);
    s.vram[0x8401] = 0;
    assert_eq!(s.line(16)[..6], [1, 2, 4, 8, 0x24, BACKDROP]);
    s.vram[0x8401] = 318 << 7;
    assert_eq!(s.line(16)[318..], [1, 2]);
}

#[test]
fn lo_selects_tile_and_row_and_reflects_tall_strips() {
    let mut s = Scene::new();
    s.place(1, 0, 16, 1);
    s.vram[0x8001] = 0x0f03;
    s.lo = vec![0; 1024];
    s.lo[0x300..0x304].copy_from_slice(&[0x25, 0x37, 0x54, 0xa6]);
    s.vram[64 + 2 * 2 + 1] = 0x1200;
    s.c[64 + 4 * 5] = 1;
    assert_eq!(s.line(16)[0], 0x121);
    assert_eq!(source_row(&s.lo, 511, 3, 32), 511 - 0x25);
    assert_eq!(source_row(&s.lo, 4, 3, 33), 511 - 0xa6);
    assert_eq!(source_row(&s.lo, 8, 3, 33), 0x25);
    assert_eq!(source_row(&s.lo, 507, 3, 33), 0xa6);
}

#[test]
fn auto_animation_replaces_only_enabled_low_bits() {
    let mut s = Scene::new();
    s.place(1, 0, 16, 1);
    s.c.resize(8 * 128, 0);
    s.c[4 * 128 + 64] = 1;
    s.c[7 * 128 + 66] = 1;
    s.c[3 * 128 + 65] = 1;
    s.vram[64] = 4;
    s.vram[65] = 4;
    s.animation = Some(3);
    assert_eq!(s.line(16)[0], 2);
    s.vram[65] = 12;
    assert_eq!(s.line(16)[0], 4);
    s.animation = None;
    assert_eq!(s.line(16)[0], 1);
}

#[test]
fn unpopulated_sprite_addresses_are_blank_then_wrap_at_a_power_of_two() {
    let mut s = Scene::new();
    s.place(1, 0, 16, 1);
    s.c.resize(3 * 128, 0);
    s.c[64] = 1;
    s.vram[64] = 3;
    assert_eq!(s.line(16)[0], BACKDROP);
    s.vram[64] = 4;
    assert_eq!(s.line(16)[0], 1);
}

#[test]
fn snapshot_and_live_scanout_agree_on_y_wrap_and_high_tile_bits() {
    let mut s = Scene::new();
    s.place(1, 0, 511, 2);
    // The first visible line is 17 rows into the strip. The high code
    // bit in its second entry addresses the first tile above 8 MiB.
    s.vram[64 + 3] = 0x1010;
    let bank = 0x10000 * 128;
    s.c.resize(bank + 128, 0);
    s.c[bank + 64 + 4] = 1;
    let mut snapshot = s.frame.clone();
    render_neogeo_frame(
        &s.vram,
        &s.palette,
        &s.c,
        &s.s,
        s.text_banks,
        &s.lo,
        0,
        true,
        &mut snapshot,
    );
    assert_eq!(s.line(16)[0], 0x101);
    for line in 17..240 {
        s.line(line);
    }
    assert_eq!(s.frame, snapshot);
}

#[test]
fn fix_overlays_sprites_in_column_major_order_with_transparent_pen_zero() {
    let mut s = Scene::new();
    s.place(1, 312, 16, 1);
    s.c[64] = 0xff;
    s.vram[65] = 0x3200;
    s.s.resize(64, 0);
    s.s[32 + 16] = 0x10;
    s.s[32 + 24] = 0x32;
    s.s[32] = 0x54;
    s.s[32 + 8] = 0x76;
    s.s[32 + 8 + 7] = 0xa0;
    s.vram[0x7000 + 39 * 32 + 2] = 0xc001;
    s.vram[0x7000 + 39 * 32 + 29] = 0xd001;
    assert_eq!(
        s.line(16)[312..],
        [0x321, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7]
    );
    assert_eq!(s.line(239)[319], 0xda);
}

#[test]
fn text_tiles_come_from_the_bank_of_their_row_or_cell() {
    let mut s = Scene::new();
    // Tile 1 of each of the four banks shows its own pen.
    s.s.resize(0x80000, 0);
    for bank in 0..4 {
        s.s[(bank << 17) + 32..][..32].fill(0x11 * (bank as u8 + 1));
    }
    s.vram[0x7000..0x7000 + 40 * 32].fill(1);
    let bank = |s: &mut Scene, row: usize, col: usize| s.line(8 * row)[8 * col] - 1;
    assert_eq!(bank(&mut s, 5, 7), 0);

    s.text_banks = TextBanks::ByRow;
    // Rows count from the first visible one, and a bank is stored inverted.
    // Row 3 starts bank 1, and row 10 bank 2.
    s.vram[0x7500..0x7600].fill(0);
    let mut entry = 0x7500;
    let mut row = 0;
    for (start, bank) in [(0, 3), (3, 1), (10, 2)] {
        while row < start {
            entry += 2;
            row += 1;
        }
        s.vram[entry] = 0x0200;
        s.vram[entry + 0x80] = 0xff00 | (bank ^ 3);
        entry += 2;
        row += 2;
    }
    let found: Vec<_> = (2..16).map(|row| bank(&mut s, row, 9)).collect();
    assert_eq!(found, [3, 3, 3, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2]);

    s.text_banks = TextBanks::ByCell;
    s.vram[0x7500..0x7600].fill(0xffff);
    // Row 5, cells 6 to 11: banks 3, 2, 1, 0, 3 and 1.
    s.vram[0x7500 + 4 + 32] = !0b11_10_01_00_11_01;
    let found: Vec<_> = (5..13).map(|col| bank(&mut s, 5, col)).collect();
    assert_eq!(found, [0, 3, 2, 1, 0, 3, 1, 0]);
    assert_eq!(bank(&mut s, 6, 6), 0);
    // A board with fewer tiles repeats them.
    s.s.truncate(0x40000);
    assert_eq!(bank(&mut s, 5, 6), 1);
}

#[test]
fn even_and_odd_lists_include_clipped_strips_and_stop_at_96_of_381() {
    let mut s = Scene::new();
    s.c.fill(0xff);
    for id in 1..=96 {
        s.place(id, 320, 16, 1);
    }
    s.place(97, 0, 16, 1);
    s.place(380, 16, 16, 1);
    s.place(381, 32, 16, 1);
    s.vram[0x8600..0x8680].fill(0xface);
    assert_eq!(s.line(16)[0], BACKDROP);
    assert_eq!(s.vram[0x865f..0x8662], [96, 0, 0xface]);
    s.vram[0x8201..=0x8260].fill(0);
    assert_eq!(s.line(17)[0], 15);
    assert_eq!(s.vram[0x8680..0x8683], [97, 380, 0]);
    assert_eq!(s.vram[0x8600], 1);
}

#[test]
fn selection_is_latched_but_drawing_uses_current_registers_and_palette() {
    let mut s = Scene::new();
    s.place(1, 0, 16, 1);
    s.c.fill(0xff);
    prepare_neogeo_scanline(16, &mut s.vram);
    s.place(1, 1, 16, 1);
    s.place(2, 0, 16, 1);
    s.vram[65] = 0x1200;
    s.draw_latched(16);
    assert_eq!(s.frame[..4], s.palette[BACKDROP as usize]);
    assert_eq!(s.frame[4..8], s.palette[0x12f]);
    s.palette[15] = [0, 33, 0, 255];
    assert_eq!(s.line(17)[0], 33);
    let visible = s.frame.clone();
    s.draw_latched(15);
    s.draw_latched(240);
    assert_eq!(s.frame, visible);
}

#[test]
fn empty_list_slots_repeat_sprite_zero_after_higher_numbered_strips() {
    let mut s = Scene::new();
    s.place(0, 0, 16, 0);
    s.place(1, 0, 16, 1);
    s.c[64] = 1;
    s.vram[1] = 0x0500;
    s.vram[65] = 0x0400;
    assert_eq!(s.line(16)[0], 0x51);
    assert_eq!(s.vram[0x8600..0x8602], [1, 0]);
}
