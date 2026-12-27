use crate::board::{CpsBoardConfig, GfxMapperKind};
use crate::cps2_crypt::decrypt_cps2_rom;
use crate::machine::CpsMachine;
use rmame_core::{CoreError, MachineMetadata, PlatformKind, RomEntry, RomLoadMode, RomSetLoader};

const fn rom(
    name: &'static str,
    region: &'static str,
    offset: usize,
    size: usize,
    crc32: u32,
    mode: RomLoadMode,
) -> RomEntry {
    RomEntry {
        name,
        region,
        offset,
        size,
        crc32,
        sha1: None,
        mode,
        optional: false,
    }
}

// --- MAME 0.289 CPS-1 ROM TABLES ---

#[rustfmt::skip]
static SF2_ROMS: &[RomEntry] = &[
    rom("sf2e_30g.11e", "maincpu", 0x000000, 0x20000, 0xfe39ee33, RomLoadMode::Load16Byte),
    rom("sf2e_37g.11f", "maincpu", 0x000001, 0x20000, 0xfb92cd74, RomLoadMode::Load16Byte),
    rom("sf2e_31g.12e", "maincpu", 0x040000, 0x20000, 0x69a0a301, RomLoadMode::Load16Byte),
    rom("sf2e_38g.12f", "maincpu", 0x040001, 0x20000, 0x5e22db70, RomLoadMode::Load16Byte),
    rom("sf2e_28g.9e", "maincpu", 0x080000, 0x20000, 0x8bf9f1e5, RomLoadMode::Load16Byte),
    rom("sf2e_35g.9f", "maincpu", 0x080001, 0x20000, 0x626ef934, RomLoadMode::Load16Byte),
    rom("sf2_29b.10e", "maincpu", 0x0c0000, 0x20000, 0xbb4af315, RomLoadMode::Load16Byte),
    rom("sf2_36b.10f", "maincpu", 0x0c0001, 0x20000, 0xc02a13eb, RomLoadMode::Load16Byte),
    rom("sf2-5m.4a", "gfx", 0x000000, 0x80000, 0x22c9cc8e, RomLoadMode::Load64Word),
    rom("sf2-7m.6a", "gfx", 0x000002, 0x80000, 0x57213be8, RomLoadMode::Load64Word),
    rom("sf2-1m.3a", "gfx", 0x000004, 0x80000, 0xba529b4f, RomLoadMode::Load64Word),
    rom("sf2-3m.5a", "gfx", 0x000006, 0x80000, 0x4b1b33a8, RomLoadMode::Load64Word),
    rom("sf2-6m.4c", "gfx", 0x200000, 0x80000, 0x2c7e2229, RomLoadMode::Load64Word),
    rom("sf2-8m.6c", "gfx", 0x200002, 0x80000, 0xb5548f17, RomLoadMode::Load64Word),
    rom("sf2-2m.3c", "gfx", 0x200004, 0x80000, 0x14b84312, RomLoadMode::Load64Word),
    rom("sf2-4m.5c", "gfx", 0x200006, 0x80000, 0x5e9cd89a, RomLoadMode::Load64Word),
    rom("sf2-13m.4d", "gfx", 0x400000, 0x80000, 0x994bfa58, RomLoadMode::Load64Word),
    rom("sf2-15m.6d", "gfx", 0x400002, 0x80000, 0x3e66ad9d, RomLoadMode::Load64Word),
    rom("sf2-9m.3d", "gfx", 0x400004, 0x80000, 0xc1befaa8, RomLoadMode::Load64Word),
    rom("sf2-11m.5d", "gfx", 0x400006, 0x80000, 0x0627c831, RomLoadMode::Load64Word),
    rom("sf2_9.12a", "audiocpu", 0x00000, 0x10000, 0xa4823a1b, RomLoadMode::Linear),
    rom("sf2_18.11c", "oki", 0x00000, 0x20000, 0x7f162009, RomLoadMode::Linear),
    rom("sf2_19.12c", "oki", 0x20000, 0x20000, 0xbeade53f, RomLoadMode::Linear),
];

#[rustfmt::skip]
static FFIGHT_ROMS: &[RomEntry] = &[
    rom("ff_36.11f", "maincpu", 0x000000, 0x20000, 0xf9a5ce83, RomLoadMode::Load16Byte),
    rom("ff_42.11h", "maincpu", 0x000001, 0x20000, 0x65f11215, RomLoadMode::Load16Byte),
    rom("ff_37.12f", "maincpu", 0x040000, 0x20000, 0xe1033784, RomLoadMode::Load16Byte),
    rom("ffe_43.12h", "maincpu", 0x040001, 0x20000, 0x995e968a, RomLoadMode::Load16Byte),
    rom("ff-32m.8h", "maincpu", 0x080000, 0x80000, 0xc747696e, RomLoadMode::Load16WordSwap),
    rom("ff-5m.7a", "gfx", 0x000000, 0x80000, 0x9c284108, RomLoadMode::Load64Word),
    rom("ff-7m.9a", "gfx", 0x000002, 0x80000, 0xa7584dfb, RomLoadMode::Load64Word),
    rom("ff-1m.3a", "gfx", 0x000004, 0x80000, 0x0b605e44, RomLoadMode::Load64Word),
    rom("ff-3m.5a", "gfx", 0x000006, 0x80000, 0x52291cd2, RomLoadMode::Load64Word),
    rom("ff_09.12b", "audiocpu", 0x00000, 0x10000, 0xb8367eb5, RomLoadMode::Linear),
    rom("ff_18.11c", "oki", 0x00000, 0x20000, 0x375c66e7, RomLoadMode::Linear),
    rom("ff_19.12c", "oki", 0x20000, 0x20000, 0x1ef137f9, RomLoadMode::Linear),
];

#[rustfmt::skip]
static GHOULS_ROMS: &[RomEntry] = &[
    rom("dme_29.10h", "maincpu", 0x000000, 0x20000, 0x166a58a2, RomLoadMode::Load16Byte),
    rom("dme_30.10j", "maincpu", 0x000001, 0x20000, 0x7ac8407a, RomLoadMode::Load16Byte),
    rom("dme_27.9h", "maincpu", 0x040000, 0x20000, 0xf734b2be, RomLoadMode::Load16Byte),
    rom("dme_28.9j", "maincpu", 0x040001, 0x20000, 0x03d3e714, RomLoadMode::Load16Byte),
    rom("dm-17.7j", "maincpu", 0x080000, 0x80000, 0x3ea1b0f2, RomLoadMode::Linear),
    rom("dm-05.3a", "gfx", 0x000000, 0x80000, 0x0ba9c0b0, RomLoadMode::Load64Word),
    rom("dm-07.3f", "gfx", 0x000002, 0x80000, 0x5d760ab9, RomLoadMode::Load64Word),
    rom("dm-06.3c", "gfx", 0x000004, 0x80000, 0x4ba90b59, RomLoadMode::Load64Word),
    rom("dm-08.3g", "gfx", 0x000006, 0x80000, 0x4bdee9de, RomLoadMode::Load64Word),
    rom("09.4a", "gfx", 0x200000, 0x10000, 0xae24bb19, RomLoadMode::Load64Byte),
    rom("18.7a", "gfx", 0x200001, 0x10000, 0xd34e271a, RomLoadMode::Load64Byte),
    rom("13.4e", "gfx", 0x200002, 0x10000, 0x3f70dd37, RomLoadMode::Load64Byte),
    rom("22.7e", "gfx", 0x200003, 0x10000, 0x7e69e2e6, RomLoadMode::Load64Byte),
    rom("11.4c", "gfx", 0x200004, 0x10000, 0x37c9b6c6, RomLoadMode::Load64Byte),
    rom("20.7c", "gfx", 0x200005, 0x10000, 0x2f1345b4, RomLoadMode::Load64Byte),
    rom("15.4g", "gfx", 0x200006, 0x10000, 0x3c2a212a, RomLoadMode::Load64Byte),
    rom("24.7g", "gfx", 0x200007, 0x10000, 0x889aac05, RomLoadMode::Load64Byte),
    rom("10.4b", "gfx", 0x280000, 0x10000, 0xbcc0f28c, RomLoadMode::Load64Byte),
    rom("19.7b", "gfx", 0x280001, 0x10000, 0x2a40166a, RomLoadMode::Load64Byte),
    rom("14.4f", "gfx", 0x280002, 0x10000, 0x20f85c03, RomLoadMode::Load64Byte),
    rom("23.7f", "gfx", 0x280003, 0x10000, 0x8426144b, RomLoadMode::Load64Byte),
    rom("12.4d", "gfx", 0x280004, 0x10000, 0xda088d61, RomLoadMode::Load64Byte),
    rom("21.7d", "gfx", 0x280005, 0x10000, 0x17e11df0, RomLoadMode::Load64Byte),
    rom("16.4h", "gfx", 0x280006, 0x10000, 0xf187ba1c, RomLoadMode::Load64Byte),
    rom("25.7h", "gfx", 0x280007, 0x10000, 0x29f79c78, RomLoadMode::Load64Byte),
    rom("26.10a", "audiocpu", 0x000000, 0x10000, 0x3692f6e5, RomLoadMode::Linear),
    // No OKI sample ROMs fitted on this board.
];

#[rustfmt::skip]
static GAME_1941_ROMS: &[RomEntry] = &[
    rom("41em_30.11f", "maincpu", 0x000000, 0x20000, 0x4249ec61, RomLoadMode::Load16Byte),
    rom("41em_35.11h", "maincpu", 0x000001, 0x20000, 0xddbee5eb, RomLoadMode::Load16Byte),
    rom("41em_31.12f", "maincpu", 0x040000, 0x20000, 0x584e88e5, RomLoadMode::Load16Byte),
    rom("41em_36.12h", "maincpu", 0x040001, 0x20000, 0x3cfc31d0, RomLoadMode::Load16Byte),
    rom("41-32m.8h", "maincpu", 0x080000, 0x80000, 0x4e9648ca, RomLoadMode::Load16WordSwap),
    rom("41-5m.7a", "gfx", 0x000000, 0x80000, 0x01d1cb11, RomLoadMode::Load64Word),
    rom("41-7m.9a", "gfx", 0x000002, 0x80000, 0xaeaa3509, RomLoadMode::Load64Word),
    rom("41-1m.3a", "gfx", 0x000004, 0x80000, 0xff77985a, RomLoadMode::Load64Word),
    rom("41-3m.5a", "gfx", 0x000006, 0x80000, 0x983be58f, RomLoadMode::Load64Word),
    rom("41_9.12b", "audiocpu", 0x00000, 0x10000, 0x0f9d8527, RomLoadMode::Linear),
    rom("41_18.11c", "oki", 0x00000, 0x20000, 0xd1f15aeb, RomLoadMode::Linear),
    rom("41_19.12c", "oki", 0x20000, 0x20000, 0x15aec3a6, RomLoadMode::Linear),
];

// --- MAME 0.289 CPS-2 ROM TABLES ---

#[rustfmt::skip]
static AVSP_ROMS: &[RomEntry] = &[
    rom("avpe.03d", "maincpu", 0x000000, 0x80000, 0x774334a9, RomLoadMode::Load16WordSwap),
    rom("avpe.04d", "maincpu", 0x080000, 0x80000, 0x7fa83769, RomLoadMode::Load16WordSwap),
    rom("avp.05d", "maincpu", 0x100000, 0x80000, 0xfbfb5d7a, RomLoadMode::Load16WordSwap),
    rom("avp.06", "maincpu", 0x180000, 0x80000, 0x190b817f, RomLoadMode::Load16WordSwap),
    rom("avp.13m", "gfx", 0x000000, 0x200000, 0x8f8b5ae4, RomLoadMode::Load64Word),
    rom("avp.15m", "gfx", 0x000002, 0x200000, 0xb00280df, RomLoadMode::Load64Word),
    rom("avp.17m", "gfx", 0x000004, 0x200000, 0x94403195, RomLoadMode::Load64Word),
    rom("avp.19m", "gfx", 0x000006, 0x200000, 0xe1981245, RomLoadMode::Load64Word),
    rom("avp.14m", "gfx", 0x800000, 0x100000, 0x39933b1e, RomLoadMode::Load64Word),
    rom("avp.16m", "gfx", 0x800002, 0x100000, 0x85412860, RomLoadMode::Load64Word),
    rom("avp.18m", "gfx", 0x800004, 0x100000, 0x2e2beb06, RomLoadMode::Load64Word),
    rom("avp.20m", "gfx", 0x800006, 0x100000, 0xe4798d1a, RomLoadMode::Load64Word),
    rom("avp.01", "audiocpu", 0x00000, 0x20000, 0x2d3b4220, RomLoadMode::Linear),
    rom("avp.11m", "qsound", 0x000000, 0x200000, 0x83499817, RomLoadMode::Linear),
    rom("avp.12m", "qsound", 0x200000, 0x200000, 0xf4110d49, RomLoadMode::Linear),
    rom("avsp.key", "key", 0, 20, 0xe69fa35b, RomLoadMode::Linear),
];

static DEMO_ROMS: &[RomEntry] = &[];

pub static CPS_MACHINES: &[MachineMetadata] = &[
    MachineMetadata {
        short_name: "cps1_demo",
        description: "RMAME CPS-1 Pure-Rust Built-In Diagnostic & Sprite Demo",
        year: "2026",
        manufacturer: "RMAME Pure-Rust",
        platform: PlatformKind::Cps1,
        clone_of: None,
        rom_of: None,
        screen_width: 384,
        screen_height: 224,
        refresh_hz: 8_000_000.0 / (512.0 * 262.0),
        is_bios: false,
        is_synthetic_demo: true,
        roms: DEMO_ROMS,
    },
    MachineMetadata {
        short_name: "sf2",
        description: "Street Fighter II: The World Warrior (World 910522)",
        year: "1991",
        manufacturer: "Capcom",
        platform: PlatformKind::Cps1,
        clone_of: None,
        rom_of: None,
        screen_width: 384,
        screen_height: 224,
        refresh_hz: 8_000_000.0 / (512.0 * 262.0),
        is_bios: false,
        is_synthetic_demo: false,
        roms: SF2_ROMS,
    },
    MachineMetadata {
        short_name: "ffight",
        description: "Final Fight (World, set 1)",
        year: "1989",
        manufacturer: "Capcom",
        platform: PlatformKind::Cps1,
        clone_of: None,
        rom_of: None,
        screen_width: 384,
        screen_height: 224,
        refresh_hz: 8_000_000.0 / (512.0 * 262.0),
        is_bios: false,
        is_synthetic_demo: false,
        roms: FFIGHT_ROMS,
    },
    MachineMetadata {
        short_name: "ghouls",
        description: "Ghouls'n Ghosts (World)",
        year: "1988",
        manufacturer: "Capcom",
        platform: PlatformKind::Cps1,
        clone_of: None,
        rom_of: None,
        screen_width: 384,
        screen_height: 224,
        refresh_hz: 8_000_000.0 / (512.0 * 262.0),
        is_bios: false,
        is_synthetic_demo: false,
        roms: GHOULS_ROMS,
    },
    MachineMetadata {
        short_name: "1941",
        description: "1941: Counter Attack (World)",
        year: "1990",
        manufacturer: "Capcom",
        platform: PlatformKind::Cps1,
        clone_of: None,
        rom_of: None,
        screen_width: 224,
        screen_height: 384,
        refresh_hz: 8_000_000.0 / (512.0 * 262.0),
        is_bios: false,
        is_synthetic_demo: false,
        roms: GAME_1941_ROMS,
    },
    MachineMetadata {
        short_name: "avsp",
        description: "Alien vs. Predator (Europe 940520)",
        year: "1994",
        manufacturer: "Capcom",
        platform: PlatformKind::Cps2,
        clone_of: None,
        rom_of: None,
        screen_width: 384,
        screen_height: 224,
        refresh_hz: 8_000_000.0 / (512.0 * 262.0),
        is_bios: false,
        is_synthetic_demo: false,
        roms: AVSP_ROMS,
    },
];

pub fn find_cps_machine(short_name: &str) -> Option<&'static MachineMetadata> {
    CPS_MACHINES
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(short_name))
}

fn board_for_machine(short_name: &str) -> CpsBoardConfig {
    match short_name {
        "sf2" => CpsBoardConfig::cps_b_11(GfxMapperKind::Stf29),
        "ffight" => CpsBoardConfig::cps_b_04(GfxMapperKind::S224b),
        "ghouls" => CpsBoardConfig::cps_b_01(GfxMapperKind::Dm620),
        "1941" => CpsBoardConfig::cps_b_05(GfxMapperKind::Yi24b),
        "avsp" | "ssf2" | "ssf2t" | "mvsc" | "sfa3" => {
            CpsBoardConfig::cps_b_21(GfxMapperKind::Linear, 16_000_000, true)
        }
        _ => CpsBoardConfig::cps_b_01(GfxMapperKind::Linear),
    }
}

/// Assemble a self-contained pure-Rust M68000 + Z80 + CPS-A demo ROM (`cps1_demo`)
/// that renders an animated arcade test pattern, moving sprite, and YM2151 FM chord!
fn build_synthetic_cps1_demo(meta: &'static MachineMetadata) -> CpsMachine {
    let mut prog = vec![0u8; 0x10000];
    let put_u16 = |buf: &mut [u8], addr: usize, val: u16| {
        let [hi, lo] = val.to_be_bytes();
        buf[addr] = hi;
        buf[addr + 1] = lo;
    };
    let put_u32 = |buf: &mut [u8], addr: usize, val: u32| {
        buf[addr..addr + 4].copy_from_slice(&val.to_be_bytes());
    };

    // Reset vector: SSP = 0x00FF8000, PC = 0x00000400; Level 2 VBlank ISR = 0x00000500
    put_u32(&mut prog, 0x0000, 0x00FF_8000);
    put_u32(&mut prog, 0x0004, 0x0000_0400);
    for vec in 2..64 {
        put_u32(&mut prog, vec * 4, 0x0000_04FE);
    }
    put_u32(&mut prog, 26 * 4, 0x0000_0500); // Level 2 VBlank
    put_u16(&mut prog, 0x04FE, 0x4E73); // Dummy RTE

    // Main program @ 0x0400:
    // Set CPS-A bases: Obj=$9000 ($900000), Scr1=$9040 ($904000), Pal=$9080 ($908000)
    // Populate Palette Page 0 (Sprites) & Page 1 (Scroll1), fill 64x64 Scroll1 grid, trigger Sound latch, enable IPL 0!
    let code: &[u16] = &[
        0x33FC, 0x9000, 0x0080, 0x0100, // MOVE.W #$9000, $800100 (Obj base)
        0x33FC, 0x9040, 0x0080, 0x0102, // MOVE.W #$9040, $800102 (Scr1 base)
        0x33FC, 0x90C0, 0x0080, 0x0104, // MOVE.W #$90C0, $800104 (Scr2 base)
        0x33FC, 0x9100, 0x0080, 0x0106, // MOVE.W #$9100, $800106 (Scr3 base)
        // Write colors into Palette RAM at $908000 (Page 0) and $908400 (Page 1)
        0x33FC, 0xF113, 0x0090, 0x97FE, // Backdrop 0xBFF = deep blue
        0x33FC, 0xFF42, 0x0090, 0x8002, // Sprite pen 1 = bright orange-red
        0x33FC, 0xFFF2, 0x0090, 0x8004, // Sprite pen 2 = bright gold
        0x33FC, 0xF2DF, 0x0090, 0x8402, // Scr1 pen 1 = neon cyan
        0x33FC, 0xF24A, 0x0090, 0x8404, // Scr1 pen 2 = grid indigo
        0x33FC, 0x003F, 0x0080, 0x0170, // Pal ctrl = all 6 pages
        0x33FC, 0x9080, 0x0080, 0x010A, // Trigger Palette DMA from $908000
        0x33FC, 0x12CE, 0x0080, 0x0166, // Layer ctrl: Scr3, Scr2, Sprites, Scr1 + enable bits
        // Fill Scroll 1 (4096 entries @ $904000) with tile 1, pal 0
        0x41F9, 0x0090, 0x4000, // LEA $904000, A0
        0x303C, 0x0FFF, // MOVE.W #4095, D0
        // loop:
        0x30FC, 0x0001, // MOVE.W #1, (A0)+
        0x30FC, 0x0000, // MOVE.W #0, (A0)+
        0x51C8, 0xFFF6, // DBRA D0, loop (-10 bytes back to first 0x30FC)
        // Place Sprite 0 @ X=200, Y=110, Tile=2, Attr=0x0000; Sprite 1 end-of-list 0xff00
        0x33FC, 0x00C8, 0x0090, 0x0000, // X = 200
        0x33FC, 0x006E, 0x0090, 0x0002, // Y = 110
        0x33FC, 0x0002, 0x0090, 0x0004, // Tile = 2
        0x33FC, 0x0000, 0x0090, 0x0006, // Attr = pal 0, 1x1
        0x33FC, 0xff00, 0x0090, 0x000E, // Sprite 1 end marker
        // Trigger Z80 FM chime via sound latch
        0x13FC, 0x0001, 0x0080, 0x0181, // MOVE.B #1, $800181
        0x46FC, 0x2000, // MOVE #$2000, SR (enable VBlank IPL 2!)
        // spin:
        0x60FE, // BRA.S spin
    ];
    for (i, &w) in code.iter().enumerate() {
        put_u16(&mut prog, 0x0400 + i * 2, w);
    }

    // Level 2 VBlank ISR @ 0x0500: scroll background & move sprite horizontally!
    let isr: &[u16] = &[
        0x5279, 0x00FF, 0x0000, // ADDQ.W #1, $FF0000 (frame counter)
        0x33F9, 0x00FF, 0x0000, 0x0080, 0x010C, // MOVE.W $FF0000, $80010C (Scroll 1 X)
        0x5479, 0x0090, 0x0000, // ADDQ.W #2, $900000 (Sprite 0 X)
        0x0279, 0x01FF, 0x0090, 0x0000, // ANDI.W #$01FF, $900000
        0x4E73, // RTE
    ];
    for (i, &w) in isr.iter().enumerate() {
        put_u16(&mut prog, 0x0500 + i * 2, w);
    }

    // Build 4 planar tiles in GFX ROM (Tile 0 = transparent 15, Tile 1 = 8x8 neon grid, Tile 2 = 16x16 diamond emblem)
    let mut gfx = vec![0xFFu8; 16 * 128];
    // Tile 1 (8x8 @ offset 1 * 128, lane 0..4): border pen 2 (0010), center cross pen 1 (0001), bg pen 15 (1111)
    for y in 0..8 {
        let mut p = [0xFFu8; 4];
        for x in 0..8 {
            let pen: u8 = if x == 0 || y == 0 {
                2
            } else if (x == 4 && y == 4) || (x == 3 && y == 3) {
                1
            } else {
                15
            };
            let bit = 7 - x;
            for (plane, slot) in p.iter_mut().enumerate() {
                if ((pen >> plane) & 1) == 0 {
                    *slot &= !(1 << bit);
                }
            }
        }
        let off = 128 + y * 8;
        gfx[off..off + 4].copy_from_slice(&p);
    }
    // Tile 2 (16x16 @ offset 2 * 128): glowing diamond sprite (pen 1 & pen 2)
    for y in 0..16 {
        for half in 0..2 {
            let mut p = [0xFFu8; 4];
            for lx in 0..8 {
                let x = half * 8 + lx;
                let dx = (x as i32 - 7).abs();
                let dy = (y as i32 - 7).abs();
                let pen: u8 = if dx + dy <= 3 {
                    2
                } else if dx + dy <= 7 {
                    1
                } else {
                    15
                };
                let bit = 7 - lx;
                for (plane, slot) in p.iter_mut().enumerate() {
                    if ((pen >> plane) & 1) == 0 {
                        *slot &= !(1 << bit);
                    }
                }
            }
            let off = 2 * 128 + y * 8 + half * 4;
            gfx[off..off + 4].copy_from_slice(&p);
        }
    }

    // Z80 sound program: programs YM2151 Ch 0 to play a warm 440 Hz FM note!
    let z80_prog: &[u8] = &[
        0x31, 0xFF, 0xD7, // LD SP, $D7FF
        0x21, 0x00, 0xF0, // LD HL, $F000 (YM2151 addr)
        0x36, 0x20, 0x23, 0x36, 0xC7, 0x2B, // Reg $20 = $C7 (L+R, Alg 7)
        0x36, 0x28, 0x23, 0x36, 0x48, 0x2B, // Reg $28 = $48 (A4)
        0x36, 0x60, 0x23, 0x36, 0x0A, 0x2B, // Reg $60 = $0A (TL)
        0x36, 0x80, 0x23, 0x36, 0x1F, 0x2B, // Reg $80 = $1F (AR=31)
        0x36, 0x08, 0x23, 0x36, 0x78, 0x2B, // Reg $08 = $78 (Key On Ch 0)
        0x18, 0xFE, // JR $
    ];
    let mut z80_rom = vec![0u8; 0x8000];
    z80_rom[..z80_prog.len()].copy_from_slice(z80_prog);

    CpsMachine::new(
        meta,
        CpsBoardConfig::cps_b_01(GfxMapperKind::Linear),
        prog.clone(),
        prog,
        gfx,
        z80_rom,
        Vec::new(),
    )
}

/// Load and instantiate any registered CPS-1 or CPS-2 machine from `loader`.
pub fn instantiate_cps_machine(
    short_name: &str,
    loader: &RomSetLoader,
) -> Result<CpsMachine, CoreError> {
    let meta = find_cps_machine(short_name)
        .ok_or_else(|| CoreError::UnsupportedMachine(short_name.to_string()))?;

    if meta.is_synthetic_demo {
        return Ok(build_synthetic_cps1_demo(meta));
    }

    let mut romset = if meta.platform == PlatformKind::Cps1 {
        loader.load_verified(meta)?
    } else {
        loader.load(meta)?
    };
    let board = board_for_machine(meta.short_name);
    let prog_rom = romset.take_region("maincpu").unwrap_or_default();
    let gfx_rom = romset.take_region("gfx").unwrap_or_default();
    let z80_rom = romset.take_region("audiocpu").unwrap_or_default();
    let sample_rom = if board.has_qsound {
        romset.take_region("qsound").unwrap_or_default()
    } else {
        romset.take_region("oki").unwrap_or_default()
    };

    let opcode_rom = if board.is_cps2 {
        let key = romset.take_region("key").unwrap_or_default();
        if key.len() == 20 {
            decrypt_cps2_rom(&prog_rom, &key)
        } else {
            prog_rom.clone()
        }
    } else {
        prog_rom.clone()
    };

    Ok(CpsMachine::new(
        meta, board, opcode_rom, prog_rom, gfx_rom, z80_rom, sample_rom,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmame_core::{ArcadeInput, Machine};

    #[test]
    fn synthetic_cps1_demo_renders_graphics_audio_and_roundtrips_savestate() {
        let loader = RomSetLoader::new(Vec::new());
        let mut machine = instantiate_cps_machine("cps1_demo", &loader).unwrap();
        let input = ArcadeInput::default();

        for _ in 0..5 {
            machine.run_frame(&input);
        }

        let fb = machine.framebuffer_rgba();
        assert_eq!(fb.len(), 384 * 224 * 4);
        // Verify multiple distinct RGB colors were rendered by Scroll 1 + Sprite 0
        let mut unique_colors = std::collections::HashSet::new();
        for px in fb.as_chunks::<4>().0 {
            unique_colors.insert([px[0], px[1], px[2]]);
        }
        assert!(
            unique_colors.len() >= 4,
            "expected >=4 distinct colors in CPS-1 demo frame, got {}",
            unique_colors.len()
        );

        let mut samples = Vec::new();
        machine.take_audio_samples(&mut samples);
        assert!(samples.len() >= 3000);
        assert!(samples.iter().any(|&s| s.unsigned_abs() > 200));

        // Verify save_state / load_state determinism
        let state = machine.save_state().unwrap();
        machine.run_frame(&input);
        let expected_after_1 = machine.framebuffer_rgba().to_vec();

        machine.load_state(&state).unwrap();
        machine.run_frame(&input);
        assert_eq!(machine.framebuffer_rgba(), expected_after_1.as_slice());
    }
}
