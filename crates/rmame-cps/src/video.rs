use crate::board::{CpsBoardConfig, CpsLayer, GfxMapperKind};

pub const CPS_WIDTH: usize = 384;
pub const CPS_HEIGHT: usize = 224;
const X_ORIGIN: i32 = 64;
const Y_ORIGIN: i32 = 16;

/// Convert a 16-bit CPS-1/CPS-2 palette word (`BBBB RRRR GGGG BBBB`) into `[R, G, B, 255]`.
#[inline]
pub fn cps_color_to_rgba(raw: u16) -> [u8; 4] {
    let br = ((raw >> 12) & 0x0F) as u32;
    let r4 = ((raw >> 8) & 0x0F) as u32;
    let g4 = ((raw >> 4) & 0x0F) as u32;
    let b4 = (raw & 0x0F) as u32;

    if r4 == 0 && g4 == 0 && b4 == 0 {
        return [0, 0, 0, 255];
    }
    // Capcom CPS-A resistor DAC: 4-bit color weighted from one third to full intensity
    let weight = 15 + 2 * br;
    let scale = |c: u32| -> u8 { (((c * 17) * weight) / 45).min(255) as u8 };
    [scale(r4), scale(g4), scale(b4), 255]
}

/// Transfer enabled palette pages from `gfx_ram` into `palette_rgba` (6 pages × 512 colors).
pub fn refresh_palette(
    gfx_ram: &[u8],
    cps_a_regs: &[u16; 32],
    pal_ctrl: u16,
    palette_raw: &mut [u16; 3072],
    palette_rgba: &mut [[u8; 4]; 3072],
) {
    let pal_base_word = cps_a_regs[0x0A / 2] as usize;
    let mut ram_offset = (pal_base_word << 8) & 0x3fc00;
    if ram_offset >= gfx_ram.len() {
        ram_offset %= gfx_ram.len().max(1);
    }

    // A disabled prefix does not consume source pages. Once the first
    // page is copied, subsequent holes advance the source normally.
    let first = (pal_ctrl & 0x3f).trailing_zeros() as usize;
    for page in first..6 {
        if (pal_ctrl & (1 << page)) != 0 {
            let src_page_base = ram_offset + (page - first) * 1024;
            let dst_color_base = page * 512;
            for i in 0..512usize {
                let b_addr = src_page_base + i * 2;
                if b_addr + 1 < gfx_ram.len() {
                    let word = u16::from_be_bytes([gfx_ram[b_addr], gfx_ram[b_addr + 1]]);
                    palette_raw[dst_color_base + i] = word;
                    palette_rgba[dst_color_base + i] = cps_color_to_rgba(word);
                }
            }
        }
    }
}

#[inline]
fn read_gfx_ram_u16(gfx_ram: &[u8], byte_addr: usize) -> u16 {
    if let Some(&[a, b]) = gfx_ram.get(byte_addr..byte_addr + 2) {
        return u16::from_be_bytes([a, b]);
    }
    let a = byte_addr % gfx_ram.len();
    let b = (byte_addr + 1) % gfx_ram.len();
    u16::from_be_bytes([gfx_ram[a], gfx_ram[b]])
}

/// One bit plane of eight pixels, leftmost first, spread over eight bytes.
const SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut x = 0;
        while x < 8 {
            table[i] |= ((i as u64 >> (7 - x)) & 1) << (8 * x);
            x += 1;
        }
        i += 1;
    }
    table
};
/// Eight pixels of pen 15, which is transparent.
const CLEAR: u64 = 0x0f0f_0f0f_0f0f_0f0f;

/// Decode eight 4bpp pixels from the planes `[p0, p1, p2, p3]`.
#[inline]
fn decode_planar(planes: [u8; 4], flip: bool) -> u64 {
    let [a, b, c, d] = planes.map(|p| SPREAD[usize::from(p)]);
    let pens = a | b << 1 | c << 2 | d << 3;
    if flip { pens.swap_bytes() } else { pens }
}

#[inline]
fn wrap(unit: usize, count: usize) -> usize {
    if unit < count { unit } else { unit % count }
}

/// Render an entire `384x224` CPS-1 or CPS-2 video frame into `fb_rgba`.
#[allow(clippy::too_many_arguments)]
pub fn render_cps_frame(
    board: &CpsBoardConfig,
    gfx_rom: &[u8],
    gfx_ram: &[u8],
    obj_ram_override: Option<&[u8]>,
    cps_a_regs: &[u16; 32],
    cps_b_regs: &[u16; 32],
    palette_rgba: &[[u8; 4]; 3072],
    fb_rgba: &mut [u8],
) {
    fb_rgba.as_chunks_mut::<4>().0.fill(palette_rgba[0xbff]);
    if gfx_rom.is_empty() || gfx_ram.is_empty() {
        return;
    }

    let layer_ctrl = cps_b_regs[(board.layer_ctrl_reg as usize / 2) & 31];

    // Decode draw order from bits [7..6] (bottom), [9..8], [11..10], [13..12] (top)
    // Hardware encoding: 0 = Sprites, 1 = Scroll 1, 2 = Scroll 2, 3 = Scroll 3
    let order_raw = [
        ((layer_ctrl >> 6) & 3) as u8,
        ((layer_ctrl >> 8) & 3) as u8,
        ((layer_ctrl >> 10) & 3) as u8,
        ((layer_ctrl >> 12) & 3) as u8,
    ];
    // If all 4 fields are 0 (uninitialized during early POST), fall back to canonical [Scr3, Scr2, Obj, Scr1]
    let all_same = board.is_cps2
        && order_raw[0] == order_raw[1]
        && order_raw[1] == order_raw[2]
        && order_raw[2] == order_raw[3];
    let draw_order: [CpsLayer; 4] = if all_same {
        [
            CpsLayer::Scroll3,
            CpsLayer::Scroll2,
            CpsLayer::Sprites,
            CpsLayer::Scroll1,
        ]
    } else {
        order_raw.map(|v| match v {
            0 => CpsLayer::Sprites,
            1 => CpsLayer::Scroll1,
            2 => CpsLayer::Scroll2,
            _ => CpsLayer::Scroll3,
        })
    };

    let video = cps_a_regs[0x22 / 2];
    let en_masks = board.layer_enable_masks;
    let layer_enabled = |layer: CpsLayer| -> bool {
        if all_same {
            return true;
        }
        match layer {
            CpsLayer::Sprites => true,
            CpsLayer::Scroll1 => (layer_ctrl & en_masks[0]) != 0,
            CpsLayer::Scroll2 => {
                (layer_ctrl & en_masks[1]) != 0 && (board.is_cps2 || video & 4 != 0)
            }
            CpsLayer::Scroll3 => {
                (layer_ctrl & en_masks[2]) != 0 && (board.is_cps2 || video & 8 != 0)
            }
        }
    };

    if !board.is_cps2 {
        // A tile's group selects which pens on the layer directly under
        // the sprite slot also appear in front of objects.
        let high = board
            .pri_regs
            .map(|offset| cps_b_regs[usize::from(offset) / 2] & 0x7fff);
        let mut previous = None;
        for layer in draw_order {
            if layer_enabled(layer) {
                if layer == CpsLayer::Sprites {
                    draw_sprites(
                        board,
                        gfx_rom,
                        gfx_ram,
                        obj_ram_override,
                        cps_a_regs,
                        palette_rgba,
                        fb_rgba,
                        None,
                    );
                    if let Some(under) = previous
                        && high != [0; 4]
                    {
                        draw_scroll_layer(
                            board,
                            under,
                            gfx_rom,
                            gfx_ram,
                            cps_a_regs,
                            palette_rgba,
                            fb_rgba,
                            high,
                        );
                    }
                } else {
                    draw_scroll_layer(
                        board,
                        layer,
                        gfx_rom,
                        gfx_ram,
                        cps_a_regs,
                        palette_rgba,
                        fb_rgba,
                        [0x7fff; 4],
                    );
                }
            }
            previous = (layer != CpsLayer::Sprites && layer_enabled(layer)).then_some(layer);
        }
        if video & 0x8000 != 0 {
            fb_rgba.as_chunks_mut::<4>().0.reverse();
        }
        return;
    }

    // Deduplicate while keeping highest priority appearance so a repeated code doesn't double-draw
    let mut visited = [false; 4];
    let mut final_order = Vec::with_capacity(4);
    for &layer in draw_order.iter().rev() {
        let idx = layer as usize;
        if !visited[idx] {
            visited[idx] = true;
            final_order.push(layer);
        }
    }
    final_order.reverse();
    // Keep the existing CPS-2 fallback for missing object slots.
    if !visited[CpsLayer::Sprites as usize] {
        final_order.insert(final_order.len().saturating_sub(1), CpsLayer::Sprites);
    }

    // CPS-2 interleaves Sprites by 3-bit sprite Z-priority (0..=7) against tilemap layers!
    // Compute effective Z threshold for each enabled tilemap layer based on its draw_order slot (1..=6)
    let mut drawn_prio_mask = 0u8;
    for (slot_idx, &layer) in final_order.iter().enumerate() {
        let max_sprite_prio = ((slot_idx as u8) * 2).min(7);
        for prio in 0..=max_sprite_prio {
            if (drawn_prio_mask & (1 << prio)) == 0 {
                drawn_prio_mask |= 1 << prio;
                draw_sprites(
                    board,
                    gfx_rom,
                    gfx_ram,
                    obj_ram_override,
                    cps_a_regs,
                    palette_rgba,
                    fb_rgba,
                    Some(prio),
                );
            }
        }
        if layer != CpsLayer::Sprites && layer_enabled(layer) {
            draw_scroll_layer(
                board,
                layer,
                gfx_rom,
                gfx_ram,
                cps_a_regs,
                palette_rgba,
                fb_rgba,
                [0x7fff; 4],
            );
        }
    }
    for prio in 0..=7u8 {
        if (drawn_prio_mask & (1 << prio)) == 0 {
            draw_sprites(
                board,
                gfx_rom,
                gfx_ram,
                obj_ram_override,
                cps_a_regs,
                palette_rgba,
                fb_rgba,
                Some(prio),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_scroll_layer(
    board: &CpsBoardConfig,
    layer: CpsLayer,
    gfx_rom: &[u8],
    gfx_ram: &[u8],
    cps_a_regs: &[u16; 32],
    palette_rgba: &[[u8; 4]; 3072],
    fb_rgba: &mut [u8],
    visible_pens: [u16; 4],
) {
    // A copy of the loop for each tile size turns its divisions into shifts.
    let draw = match layer {
        CpsLayer::Scroll1 => draw_tiles::<8>,
        CpsLayer::Scroll2 => draw_tiles::<16>,
        CpsLayer::Scroll3 => draw_tiles::<32>,
        CpsLayer::Sprites => return,
    };
    draw(
        board,
        gfx_rom,
        gfx_ram,
        cps_a_regs,
        palette_rgba,
        fb_rgba,
        visible_pens,
    );
}

fn draw_tiles<const TILE: usize>(
    board: &CpsBoardConfig,
    gfx_rom: &[u8],
    gfx_ram: &[u8],
    cps_a_regs: &[u16; 32],
    palette_rgba: &[[u8; 4]; 3072],
    fb_rgba: &mut [u8],
    visible_pens: [u16; 4],
) {
    let tile_px = TILE;
    let (layer, base_reg, scx_reg, scy_reg, pal_page_base) = match TILE {
        8 => (CpsLayer::Scroll1, 1, 0x0C / 2, 0x0E / 2, 512usize),
        16 => (CpsLayer::Scroll2, 0x04 / 2, 0x10 / 2, 0x12 / 2, 1024usize),
        _ => (CpsLayer::Scroll3, 0x06 / 2, 0x14 / 2, 0x16 / 2, 1536usize),
    };

    let mapped_cps1 = matches!(
        board.mapper,
        GfxMapperKind::Stf29 | GfxMapperKind::S224b | GfxMapperKind::Yi24b | GfxMapperKind::Dm620
    );
    let tmap_base =
        ((cps_a_regs[base_reg] as usize) << 8) & if board.is_cps2 { 0x3ffff } else { 0x3c000 };
    let scx = cps_a_regs[scx_reg] as i16 as i32;
    let scy = cps_a_regs[scy_reg] as i16 as i32;

    let vid_ctrl = cps_a_regs[0x22 / 2];
    let rowscroll_en = layer == CpsLayer::Scroll2 && (vid_ctrl & 1) != 0;
    let rowscroll_base =
        ((cps_a_regs[0x08 / 2] as usize) << 8) & if board.is_cps2 { 0x3ffff } else { 0x3f800 };
    let rowscroll_start = cps_a_regs[0x20 / 2] as usize;

    let wrap_mask = (64 * tile_px) - 1; // 511, 1023, or 2047
    let num_128b_units = gfx_rom.len() / 128;
    if num_128b_units == 0 {
        return;
    }

    for sy in 0..CPS_HEIGHT {
        let wy = ((scy + (sy as i32) + Y_ORIGIN) as usize) & wrap_mask;
        let ty = wy / tile_px;
        let in_ty = wy % tile_px;

        let line_x_adj = if rowscroll_en {
            let rs_idx = (rowscroll_start + sy + (Y_ORIGIN as usize)) & 0x3FF;
            read_gfx_ram_u16(gfx_ram, rowscroll_base + rs_idx * 2) as i16 as i32
        } else {
            0
        };

        let fb_row_offset = sy * CPS_WIDTH * 4;

        // Decode one planar group at a time. Fine scroll can leave
        // partial groups at the start and end of a scanline.
        let mut sx = 0;
        while sx < CPS_WIDTH {
            let wx = ((scx + line_x_adj + (sx as i32) + X_ORIGIN) as usize) & wrap_mask;
            let tx = wx / tile_px;
            let in_tx = wx % tile_px;
            let start = sx;
            sx += (8 - (wx & 7)).min(CPS_WIDTH - sx);

            let entry_idx = match layer {
                CpsLayer::Scroll1 if mapped_cps1 => (ty & 31) | (tx << 5) | ((ty & 32) << 6),
                CpsLayer::Scroll1 => ((tx & 0x3F) << 6) | (ty & 0x3F),
                CpsLayer::Scroll2 => ((ty & 0x30) << 6) | ((tx & 0x3F) << 4) | (ty & 0x0F),
                CpsLayer::Scroll3 => ((ty & 0x38) << 6) | ((tx & 0x3F) << 3) | (ty & 0x07),
                CpsLayer::Sprites => unreachable!(),
            };

            let cell_addr = tmap_base + entry_idx * 4;
            let mut code = read_gfx_ram_u16(gfx_ram, cell_addr) as usize;
            if layer == CpsLayer::Scroll3 {
                code &= 0x3fff;
            }
            let attr = read_gfx_ram_u16(gfx_ram, cell_addr + 2);

            let Some((base_unit, lane)) = board.mapper.map_tile(layer, code) else {
                continue;
            };

            let flip_x = (attr & 0x20) != 0;
            let flip_y = (attr & 0x40) != 0;
            let eff_x = if flip_x { (tile_px - 1) - in_tx } else { in_tx };
            let eff_y = if flip_y { (tile_px - 1) - in_ty } else { in_ty };

            let row_addr = match layer {
                CpsLayer::Scroll1 if mapped_cps1 => {
                    base_unit * 128 + lane + eff_y * 8 + (tx & 1) * 4
                }
                CpsLayer::Scroll3 if mapped_cps1 => base_unit * 128 + eff_y * 16 + (eff_x / 8) * 4,
                CpsLayer::Scroll1 => wrap(base_unit, num_128b_units) * 128 + eff_y * 8 + lane,
                CpsLayer::Scroll2 => {
                    wrap(base_unit, num_128b_units) * 128 + eff_y * 8 + (eff_x / 8) * 4
                }
                CpsLayer::Scroll3 => {
                    let unit = wrap(base_unit + (eff_y / 16) * 2 + eff_x / 16, num_128b_units);
                    unit * 128 + (eff_y & 15) * 8 + (eff_x & 8) / 2
                }
                CpsLayer::Sprites => unreachable!(),
            };
            let mask = visible_pens[usize::from((attr >> 7) & 3)];
            if mask == 0 {
                continue;
            }
            let Some(&planes) = gfx_rom.get(row_addr..).and_then(|r| r.first_chunk()) else {
                continue;
            };
            let pens = decode_planar(planes, flip_x);
            if pens == CLEAR {
                continue;
            }
            let pens = pens.to_le_bytes();
            let colors: &[[u8; 4]; 16] = palette_rgba
                [pal_page_base + usize::from(attr & 31) * 16..]
                .first_chunk()
                .unwrap();
            let pixels = &mut fb_rgba[fb_row_offset + start * 4..fb_row_offset + sx * 4];
            for (dst, &pen) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(&pens[wx & 7..])
            {
                if mask & (1 << pen) != 0 {
                    *dst = colors[usize::from(pen & 15)];
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_sprites(
    board: &CpsBoardConfig,
    gfx_rom: &[u8],
    gfx_ram: &[u8],
    obj_ram_override: Option<&[u8]>,
    cps_a_regs: &[u16; 32],
    palette_rgba: &[[u8; 4]; 3072],
    fb_rgba: &mut [u8],
    only_cps2_prio: Option<u8>,
) {
    let num_128b_units = gfx_rom.len() / 128;
    if num_128b_units == 0 {
        return;
    }

    let (ram_slice, obj_base) = if let Some(cps2_obj) = obj_ram_override {
        (cps2_obj, 0usize)
    } else {
        let base =
            ((cps_a_regs[0x00] as usize) << 8) & if board.is_cps2 { 0x3ffff } else { 0x3f800 };
        (gfx_ram, base)
    };
    if ram_slice.len() < 8 {
        return;
    }

    // On CPS-1 the first opaque object wins at each pixel. Paint the
    // valid list back-to-front, stopping before the first 0xffxx attribute.
    let count = if board.is_cps2 {
        1024
    } else {
        let limit = 256.min(ram_slice.len().saturating_sub(obj_base) / 8);
        (0..limit)
            .find(|i| ram_slice[obj_base + i * 8 + 6] == 0xff)
            .unwrap_or(limit)
    };
    for pos in 0..count {
        let idx = if board.is_cps2 { pos } else { count - 1 - pos };
        let entry_addr = obj_base + idx * 8;
        if entry_addr + 7 >= ram_slice.len() && obj_ram_override.is_some() {
            break;
        }
        let raw_x = read_gfx_ram_u16(ram_slice, entry_addr);
        let raw_y = read_gfx_ram_u16(ram_slice, entry_addr + 2);
        let base_code = read_gfx_ram_u16(ram_slice, entry_addr + 4) as usize;
        let attr = read_gfx_ram_u16(ram_slice, entry_addr + 6);

        if board.is_cps2 {
            if (raw_y & 0x8000) != 0 || (attr & 0xFF00) == 0x8000 {
                break;
            }
            let sp_prio = ((raw_x >> 13) & 7) as u8;
            if let Some(want_p) = only_cps2_prio
                && sp_prio != want_p
            {
                continue;
            }
        }

        if base_code == 0 && raw_x == 0 && raw_y == 0 && attr == 0 {
            continue;
        }

        let mut sx0 = (raw_x & 0x03FF) as i32;
        if sx0 >= 0x200 {
            sx0 -= 0x400;
        }
        let mut sy0 = (raw_y & 0x03FF) as i32;
        if sy0 >= 0x200 {
            sy0 -= 0x400;
        }

        let Some((base, _)) = board.mapper.map_tile(CpsLayer::Sprites, base_code) else {
            continue;
        };
        let nx = (((attr >> 8) & 0x0F) + 1) as i32;
        let ny = (((attr >> 12) & 0x0F) + 1) as i32;
        let flip_x = (attr & 0x20) != 0;
        let flip_y = (attr & 0x40) != 0;
        let pal = (attr & 0x1F) as usize;

        for by in 0..ny {
            for bx in 0..nx {
                let code_dx = if flip_x {
                    (nx - 1 - bx) as usize
                } else {
                    bx as usize
                };
                let code_dy = if flip_y {
                    (ny - 1 - by) as usize
                } else {
                    by as usize
                };
                // Multi-tile objects wrap horizontally within a 16-code
                // row. Each component's screen position wraps independently.
                let (tile, x, y) = if board.is_cps2 {
                    (base + code_dy * 16 + code_dx, sx0 + bx * 16, sy0 + by * 16)
                } else {
                    let col = (base & !15) | ((base + code_dx) & 15);
                    (
                        col + code_dy * 16,
                        (sx0 + bx * 16) & 511,
                        (sy0 + by * 16) & 511,
                    )
                };
                let unit = tile % num_128b_units;
                let tile_scr_x = x - X_ORIGIN;
                let tile_scr_y = y - Y_ORIGIN;

                if tile_scr_x + 16 <= 0
                    || tile_scr_x >= (CPS_WIDTH as i32)
                    || tile_scr_y + 16 <= 0
                    || tile_scr_y >= (CPS_HEIGHT as i32)
                {
                    continue;
                }

                for py in 0..16i32 {
                    let dst_y = tile_scr_y + py;
                    if dst_y < 0 || dst_y >= (CPS_HEIGHT as i32) {
                        continue;
                    }
                    let src_y = if flip_y {
                        (15 - py) as usize
                    } else {
                        py as usize
                    };
                    let row_base = unit * 128 + src_y * 8;

                    let colors: &[[u8; 4]; 16] = palette_rgba[pal * 16..].first_chunk().unwrap();
                    for half in 0..2 {
                        let from = row_base + if (half == 1) != flip_x { 4 } else { 0 };
                        let planes = *gfx_rom[from..].first_chunk().unwrap();
                        let pens = decode_planar(planes, flip_x);
                        if pens == CLEAR {
                            continue;
                        }
                        for (px, pen) in (half * 8..).zip(pens.to_le_bytes()) {
                            let dst_x = tile_scr_x + px;
                            if pen != 15 && (0..CPS_WIDTH as i32).contains(&dst_x) {
                                let dst = (dst_y as usize * CPS_WIDTH + dst_x as usize) * 4;
                                fb_rgba[dst..dst + 4].copy_from_slice(&colors[usize::from(pen)]);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pal_code_ranges_and_noncontiguous_banks() {
        use CpsLayer::*;
        use GfxMapperKind::*;
        assert_eq!(Stf29.map_tile(Scroll1, 0x4001), Some((0xa000, 64)));
        assert_eq!(Stf29.map_tile(Scroll2, 0x2800), Some((0xa800, 0)));
        assert_eq!(Stf29.map_tile(Scroll3, 0x400), Some((0x9000, 0)));
        assert_eq!(Stf29.map_tile(Sprites, 0x9000), None);
        assert_eq!(S224b.map_tile(Scroll1, 0x4400), Some((0x2200, 0)));
        assert_eq!(S224b.map_tile(Scroll3, 0x97f), None);
        assert_eq!(Yi24b.map_tile(Sprites, 0x1000), None);
        assert_eq!(Yi24b.map_tile(Scroll2, 0x2400), Some((0x2400, 0)));
        assert_eq!(Dm620.map_tile(Sprites, 0x1000), Some((0x5000, 0)));
        assert_eq!(Dm620.map_tile(Scroll3, 0x1000), Some((0x4000, 0)));
    }

    #[test]
    fn paired_scroll_columns_select_lanes_after_fine_scrolling() {
        let board = CpsBoardConfig::cps_b_01(GfxMapperKind::Dm620);
        let mut a = [0; 32];
        let mut b = [0; 32];
        a[1] = 0x9003; // low bits ignored at a 16 KiB boundary
        a[6] = 3;
        b[0x26 / 2] = 0x12c2;
        let mut rom = [0xff; 128];
        rom[64..72].copy_from_slice(&[0xff, 0, 0, 0, 0, 0xff, 0, 0]);
        let mut palette = [[0; 4]; 3072];
        palette[513] = [1; 4];
        palette[514] = [2; 4];
        let mut ram = vec![0; 0x4000];
        for cell in ram.as_chunks_mut::<4>().0 {
            cell[1] = 1;
        }
        let mut fb = vec![0; CPS_WIDTH * CPS_HEIGHT * 4];
        render_cps_frame(&board, &rom, &ram, Some(&[]), &a, &b, &palette, &mut fb);
        assert_eq!(&fb[..5 * 4], &[1; 5 * 4]);
        assert_eq!(&fb[5 * 4..13 * 4], &[2; 8 * 4]);
        assert_eq!(&fb[13 * 4..21 * 4], &[1; 8 * 4]);
        a[17] = 0x8000;
        render_cps_frame(&board, &rom, &ram, Some(&[]), &a, &b, &palette, &mut fb);
        assert_eq!(&fb[fb.len() - 5 * 4..], &[1; 5 * 4]);
    }

    #[test]
    fn objects_wrap_within_code_rows_and_obey_foreground_pens() {
        let board = CpsBoardConfig::cps_b_01(GfxMapperKind::Dm620);
        let mut a = [0; 32];
        let mut b = [0; 32];
        a[17] = 4;
        b[0x26 / 2] = 0x12c4; // Scroll 3, Scroll 2, objects, Scroll 1
        let mut rom = [0xff; 128 * 17];
        for (code, pen) in [(15, 1u8), (0, 2), (1, 3)] {
            for group in rom[code * 128..][..128].as_chunks_mut::<4>().0 {
                *group =
                    std::array::from_fn(|plane| if pen & (1 << plane) != 0 { 0xff } else { 0 });
            }
        }
        let mut palette = [[0; 4]; 3072];
        palette[1] = [1; 4];
        palette[2] = [2; 4];
        palette[3] = [3; 4];
        palette[1026] = [4; 4];
        let mut fb = vec![0; CPS_WIDTH * CPS_HEIGHT * 4];
        let objects: Vec<u8> = [
            64u16, 16, 15, 0x0100, // codes 15 and 0, in front
            64, 16, 1, 0, // behind the first sprite
            0, 0, 0, 0xff00, 96, 16, 1, 0, // ignored after terminator
        ]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
        let mut render = |a: &[u16; 32], b: &[u16; 32]| {
            render_cps_frame(
                &board,
                &rom,
                &[0; 0x4000],
                Some(&objects),
                a,
                b,
                &palette,
                &mut fb,
            );
            [fb[0], fb[16 * 4], fb[32 * 4]]
        };
        assert_eq!(render(&a, &b), [1, 2, 4]);
        b[0x28 / 2] = 1 << 2;
        assert_eq!(render(&a, &b), [4, 4, 4]);
        a[17] = 0; // video control also gates Scroll 2
        assert_eq!(render(&a, &b), [1, 2, 0]);
    }
}
