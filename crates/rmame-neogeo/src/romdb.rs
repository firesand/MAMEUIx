use crate::cartridge::{self, Roms};
use crate::machine::NeoGeoMachine;
use RomLoadMode::{Linear, Load16WordSwap};
#[path = "catalog.rs"]
mod catalog;
pub use catalog::NEOGEO_MACHINES;
use rmame_core::{
    CoreError, LoadedRomSet, MachineMetadata, PlatformKind, RomEntry, RomLoadMode, RomSetLoader,
};

// Default four MVS system chips. Alternate panels and the dedicated
// four-player and trackball cabinets use their own BIOS selections.
const fn rom(
    name: &'static str,
    region: &'static str,
    offset: usize,
    size: usize,
    crc32: u32,
    sha1: &'static str,
    mode: RomLoadMode,
) -> RomEntry {
    RomEntry {
        name,
        region,
        offset,
        size,
        crc32,
        sha1: Some(sha1),
        mode,
        optional: false,
    }
}

#[rustfmt::skip]
const BIOS: &[RomEntry] = &[
    rom("sp-s2.sp1", "mainbios", 0x0000000, 0x020000, 0x9036d879, "4f5ed7105b7128794654ce82b51723e16e389543", Load16WordSwap),
    rom("sfix.sfix", "fixedbios", 0x0000000, 0x020000, 0xc2ea0cfd, "fd4a618cdcdbf849374f0a50dd8efe9dbab706c3", Linear),
    rom("000-lo.lo", "zoomy", 0x0000000, 0x020000, 0x5a86cff2, "5992277debadeb64d1c1c64b0a92d9293eaf7e4a", Linear),
    rom("sm1.sm1", "audiobios", 0x0000000, 0x020000, 0x94416d67, "42f9d7ddd6c0931fd64226a60dc73602b2819dcf", Linear),
];

const fn board(
    short_name: &'static str,
    description: &'static str,
    year: &'static str,
    manufacturer: &'static str,
    roms: &'static [RomEntry],
    is_bios: bool,
    clone_of: Option<&'static str>,
) -> MachineMetadata {
    MachineMetadata {
        short_name,
        description,
        year,
        manufacturer,
        platform: PlatformKind::NeoGeo,
        clone_of,
        rom_of: if is_bios || roms.is_empty() {
            None
        } else {
            Some("neogeo")
        },
        screen_width: 320,
        screen_height: 224,
        refresh_hz: 6_000_000.0 / (384.0 * 264.0),
        is_bios,
        is_synthetic_demo: roms.is_empty(),
        roms,
    }
}

pub fn find_neogeo_machine(short_name: &str) -> Option<&'static MachineMetadata> {
    NEOGEO_MACHINES
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(short_name))
}

/// Self-contained pure-Rust M68000 + Z80 + LSPC2-A2 Neo Geo hardware demo (`neogeo_demo`).
fn build_synthetic_neogeo_demo(meta: &'static MachineMetadata) -> NeoGeoMachine {
    let mut p_rom = vec![0u8; 0x10000];
    let put_u16 = |buf: &mut [u8], addr: usize, val: u16| {
        let [hi, lo] = val.to_be_bytes();
        buf[addr] = hi;
        buf[addr + 1] = lo;
    };
    let put_u32 = |buf: &mut [u8], addr: usize, val: u32| {
        buf[addr..addr + 4].copy_from_slice(&val.to_be_bytes());
    };

    // SSP = 0x0010F300, PC = 0x00000400, IPL 1 (VBlank) = 0x00000500
    put_u32(&mut p_rom, 0x0000, 0x0010_F300);
    put_u32(&mut p_rom, 0x0004, 0x0000_0400);
    for v in 2..64 {
        put_u32(&mut p_rom, v * 4, 0x0000_04FE);
    }
    put_u32(&mut p_rom, 25 * 4, 0x0000_0500);
    put_u16(&mut p_rom, 0x04FE, 0x4E73);

    // M68k program @ 0x0400:
    // Switch to cart vectors/S1 (`$3A0013`, `$3A001B`), program Palette 0 & Backdrop `$401FFE`,
    // configure Sprite 0 in VRAM (SCB1 @ $0000, SCB2 @ $8000, SCB3 @ $8200, SCB4 @ $8400),
    // write Fixed HUD tile 1 at col 4 row 4 ($7000 + 4*32 + 4 = $7084), enable IPL 1!
    let code: &[u16] = &[
        0x13FC, 0x0001, 0x003A, 0x0013, // SWPROM
        0x13FC, 0x0001, 0x003A, 0x001B, // CRTFIX
        0x33FC, 0x8114, 0x0040, 0x1FFE, // Backdrop $0FFF = dark Neo Geo purple-blue
        0x33FC, 0xCF22, 0x0040, 0x0002, // Pal 0 pen 1 = crimson red
        0x33FC, 0xFFEA, 0x0040, 0x0004, // Pal 0 pen 2 = bright gold
        0x33FC, 0x92FF, 0x0040, 0x0006, // Pal 0 pen 3 = sky cyan
        // LSPC2 VRAMMOD = 1
        0x33FC, 0x0001, 0x003C, 0x0004, // SCB1 Sprite 0 @ $0000: Tile 1, Attr = Pal 0
        0x33FC, 0x0000, 0x003C, 0x0000, 0x33FC, 0x0001, 0x003C, 0x0002, 0x33FC, 0x0000, 0x003C,
        0x0002, // SCB2 Sprite 0 @ $8000: full size $0FFF (16px wide, 100% Y)
        0x33FC, 0x8000, 0x003C, 0x0000, 0x33FC, 0x0FFF, 0x003C, 0x0002,
        // SCB3 Sprite 0 @ $8200: Y = (0x200 - 100) << 7 = $D800, height = 1 tile -> $D801
        0x33FC, 0x8200, 0x003C, 0x0000, 0x33FC, 0xD801, 0x003C, 0x0002,
        // SCB4 Sprite 0 @ $8400: X = 120 << 7 = $3C00
        0x33FC, 0x8400, 0x003C, 0x0000, 0x33FC, 0x3C00, 0x003C, 0x0002,
        // Fixed HUD layer @ $7084: Tile 1, Pal 0
        0x33FC, 0x7084, 0x003C, 0x0000, 0x33FC, 0x0001, 0x003C, 0x0002,
        // Clear pending IRQs & drop SR mask to 0
        0x33FC, 0x0007, 0x003C, 0x000C, 0x46FC, 0x2000, 0x60FE, // BRA.S $
    ];
    for (i, &w) in code.iter().enumerate() {
        put_u16(&mut p_rom, 0x0400 + i * 2, w);
    }

    // VBlank ISR @ 0x0500: animate Sprite 0 X + ack VBlank IRQ
    let isr: &[u16] = &[
        0x5279, 0x0010, 0x0000, // ADDQ.W #1, $100000
        0x3039, 0x0010, 0x0000, // MOVE.W $100000, D0
        0xEF48, // LSL.W #7, D0
        0x33FC, 0x8400, 0x003C, 0x0000, // VRAMADDR = $8400
        0x33C0, 0x003C, 0x0002, // VRAMRW = D0
        0x33FC, 0x0007, 0x003C, 0x000C, // IRQACK = 7
        0x4E73, // RTE
    ];
    for (i, &w) in isr.iter().enumerate() {
        put_u16(&mut p_rom, 0x0500 + i * 2, w);
    }

    // Build C-ROM (Tile 1 = 16x16 Neo Geo crest emblem) and S-ROM (Tile 1 = 8x8 HUD badge)
    let mut c_rom = vec![0u8; 4 * 128];
    for y in 0..16 {
        for x in 0i32..16 {
            let pen: u8 = if x == 0 || x == 15 || y == 0 || y == 15 {
                2
            } else if (x - 8).abs() + (y as i32 - 8).abs() <= 5 {
                1
            } else {
                3
            };
            let half_base = if x < 8 { 64 } else { 0 };
            let bit = x & 7;
            let row_off = 128 + half_base + y * 4;
            for p in 0..4 {
                if ((pen >> p) & 1) != 0 {
                    c_rom[row_off + [0, 2, 1, 3][p]] |= 1 << bit;
                }
            }
        }
    }
    let mut s_rom = vec![0u8; 4 * 32];
    for b in &mut s_rom[32..64] {
        *b = 0x22;
    }

    // Z80 sound program: plays YM2610 SSG Ch A square wave
    let z80_prog: &[u8] = &[
        0x31, 0xFF, 0xFF, // LD SP, $FFFF
        0x3E, 0x00, 0xD3, 0x04, 0x3E, 0x80, 0xD3, 0x05, // SSG Ch A period = $080
        0x3E, 0x07, 0xD3, 0x04, 0x3E, 0x3E, 0xD3, 0x05, // Enable Ch A tone
        0x3E, 0x08, 0xD3, 0x04, 0x3E, 0x0C, 0xD3, 0x05, // Vol = 12
        0x18, 0xFE, // JR $
    ];
    let mut m_rom = vec![0u8; 0x8000];
    m_rom[..z80_prog.len()].copy_from_slice(z80_prog);

    NeoGeoMachine::new(
        meta,
        Vec::new(),
        p_rom,
        Vec::new(),
        s_rom,
        Vec::new(),
        c_rom,
        Vec::new(),
        m_rom,
        Vec::new(),
        Vec::new(),
    )
}

/// Verify the cartridge and BIOS against the exact chip layout before powering up.
pub fn instantiate_neogeo_machine(
    short_name: &str,
    loader: &RomSetLoader,
) -> Result<NeoGeoMachine, CoreError> {
    let meta = find_neogeo_machine(short_name)
        .ok_or_else(|| CoreError::UnsupportedMachine(short_name.into()))?;
    if meta.is_synthetic_demo {
        return Ok(build_synthetic_neogeo_demo(meta));
    }
    let mut romset = loader.load_verified(meta)?;
    let cart = (!meta.is_bios).then(|| cartridge_roms(meta, &mut romset));
    let mut region = |name| romset.take_region(name).unwrap_or_default();
    let Some(mut roms) = cart else {
        // Empty slot. All P-bus reads outside the BIOS return open bus.
        return Ok(NeoGeoMachine::new(
            meta,
            region("mainbios"),
            vec![],
            region("fixedbios"),
            vec![],
            region("zoomy"),
            vec![],
            region("audiobios"),
            vec![],
            vec![],
            vec![],
        ));
    };
    if meta.short_name == "kog" {
        // A jumper on the board answers here. It selects the English title.
        roms.program[0xffffe..0x100000].copy_from_slice(&[0xff, 0x01]);
    }
    Ok(NeoGeoMachine::new(
        meta,
        region("mainbios"),
        roms.program,
        region("fixedbios"),
        roms.text,
        region("zoomy"),
        roms.sprites,
        region("audiobios"),
        roms.sound,
        roms.samples,
        roms.samples_b,
    ))
}

/// The cartridge's own chips, in the order the machine reads them.
pub(crate) fn cartridge_roms(meta: &MachineMetadata, romset: &mut LoadedRomSet) -> Roms {
    // Region boundaries follow the address lines, even with empty sockets.
    // A handful of early cartridges route a subset of A to the B sample bus.
    let mut region = |name| romset.take_region(name).unwrap_or_default();
    let mut program = region("maincpu");
    program.resize(program.len().max(0x100000), 0);
    let mut fixed = region("fixed");
    fixed.resize(fixed.len().max(0x20000), 0);
    let mut sprites = region("sprites");
    let mut audio_program = region("audiocpu");
    let mut adpcma = region("adpcma");
    let mut adpcmb = region("adpcmb");
    match meta.short_name {
        "alpham2p" => adpcmb = adpcma[0x180000..0x200000].to_vec(),
        "burningfp" => {
            adpcmb = adpcma[0x100000..0x180000].to_vec();
            adpcma.resize(0x200000, 0);
        }
        // Empty sockets and lost development SRAM use their electrical
        // defaults. Never fabricate a sound driver or substitute samples.
        "dragonsh" => {
            audio_program.resize(0x30000, 0xff);
            adpcma.resize(0x200000, 0);
        }
        "mvstemp" => {
            program.resize(0x200000, 0);
            sprites.resize(0x1000000, 0);
            adpcma.resize(0x800000, 0);
        }
        "stakwindev" => {
            sprites.resize(0x800000, 0);
            adpcma.resize(0x200000, 0);
        }
        "vliner" | "vliner53" | "vliner54" | "vliner6e" | "vliner7e" => {
            sprites.resize(0x400000, 0);
            adpcma.resize(0x200000, 0);
        }
        "diggerma" => adpcma.resize(0x200000, 0),
        // The text ROM is four times as large as the slot can address.
        "sbp" => fixed.truncate(0x20000),
        "shocktr2" => adpcma.resize(0x1000000, 0),
        // The second program socket is empty on one of the two boards.
        "jockeygp" => program.resize(0x200000, 0xff),
        // The board can change its text tiles, and has room for twice as many.
        "kof10th" => fixed.resize(0x40000, 0),
        // The serializer stands where a third pair of sprite ROMs would be.
        "ssideki" => sprites.resize(0x600000, 0),
        _ => {}
    }
    let mut roms = Roms {
        program,
        text: fixed,
        sprites,
        sound: audio_program,
        samples: adpcma,
        samples_b: adpcmb,
    };
    cartridge::unscramble(meta.short_name, &mut roms);
    roms
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmame_core::{ArcadeInput, Machine};

    #[test]
    fn synthetic_neogeo_demo_renders_lspc2_sprites_and_ym2610_audio() {
        let loader = RomSetLoader::new(Vec::new());
        let mut machine = instantiate_neogeo_machine("neogeo_demo", &loader).unwrap();
        let input = ArcadeInput::default();

        for _ in 0..5 {
            machine.run_frame(&input);
        }

        let fb = machine.framebuffer_rgba();
        assert_eq!(fb.len(), 320 * 224 * 4);
        let mut unique_colors = std::collections::HashSet::new();
        for px in fb.as_chunks::<4>().0 {
            unique_colors.insert([px[0], px[1], px[2]]);
        }
        assert!(
            unique_colors.len() >= 4,
            "expected >=4 colors in Neo Geo LSPC2 demo frame, got {}",
            unique_colors.len()
        );

        let mut samples = Vec::new();
        machine.take_audio_samples(&mut samples);
        assert!(samples.iter().any(|&s| s.abs() > 100));

        let state = machine.save_state().unwrap();
        machine.run_frame(&input);
        let expected = machine.framebuffer_rgba().to_vec();
        machine.load_state(&state).unwrap();
        machine.run_frame(&input);
        assert_eq!(machine.framebuffer_rgba(), expected.as_slice());
    }

    #[test]
    fn catalog_entries_have_distinct_names_and_verifiable_chips() {
        let mut names = std::collections::HashSet::new();
        let mut without_text = Vec::new();
        for meta in NEOGEO_MACHINES {
            assert!(names.insert(meta.short_name.to_ascii_lowercase()));
            if meta.is_synthetic_demo {
                continue;
            }
            for chip in meta.roms {
                assert!(chip.size > 0);
                assert!(
                    chip.sha1
                        .is_some_and(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                );
                assert_ne!(chip.crc32, 0);
            }
            if meta.is_bios {
                continue;
            }
            for region in [
                "mainbios",
                "fixedbios",
                "zoomy",
                "maincpu",
                "audiocpu",
                "sprites",
            ] {
                if matches!(
                    (meta.short_name, region),
                    ("dragonsh", "audiocpu") | ("mvstemp", "sprites")
                ) {
                    continue;
                }
                assert!(
                    meta.roms.iter().any(|chip| chip.region == region),
                    "{} missing {region}",
                    meta.short_name
                );
            }
            if meta.roms.iter().all(|chip| chip.region != "fixed") {
                without_text.push(meta.short_name);
            }
        }
        // Boards with a CMC chip keep their text tiles in the sprite ROMs,
        // `kof10th` writes its own, and `mvstemp` has an empty socket.
        without_text.sort_unstable();
        let expected = "\
            bangbead ganryu garou garouh garouha jockeygp jockeygpa kof10th \
            kof2000 kof2000n kof2001 kof2001h kof2002 kof2003 kof2003h kof99 \
            kof99e kof99h kof99k kof99ka matrim matrimbl mslug3 mslug3a mslug3h \
            mslug4 mslug4h mslug5 mslug5h mvstemp nitd pnyaa pnyaaa preisle2 rotd \
            rotdh s1945p samsh5sp samsh5sph samsh5spho samsho5 samsho5a samsho5h \
            sengoku3 sengoku3a svc zupapa";
        assert_eq!(
            without_text,
            expected.split_whitespace().collect::<Vec<_>>()
        );
    }

    #[test]
    fn arbitrary_zip_is_not_a_cartridge() {
        let loader = RomSetLoader::new(Vec::new());
        assert!(find_neogeo_machine("neogeo").unwrap().is_bios);
        assert!(matches!(
            instantiate_neogeo_machine("arbitrary", &loader),
            Err(CoreError::UnsupportedMachine(_))
        ));
    }
}
