//! Checks of the unscrambled chips. The synthetic ones need no ROMs.
use super::*;
use crate::romdb::{cartridge_roms, find_neogeo_machine};
use rmame_core::{LoadedRomSet, MachineMetadata, RomLoadMode, RomSetLoader, crc32_ieee};

/// Size and CRC-32 of the program, text, sprites, sound program and samples
/// once MAME 0.289 has unscrambled them.
#[rustfmt::skip]
const MAME: &[(&str, [(usize, u32); 5])] = &[
    ("bangbead", [(0x200000, 0xa9c5f10f), (0x20000, 0xbb50fb2d), (0x1000000, 0xb7a3f083), (0x20000, 0x85668ee9), (0x500000, 0x0091e1f2)]),
    ("ct2k3sa", [(0x500000, 0x01208059), (0x20000, 0x4e1f7eae), (0x4000000, 0xde883691), (0x20000, 0x7dfce5c0), (0x1000000, 0xf5314040)]),
    ("ct2k3sp", [(0x500000, 0x99bb2a9d), (0x40000, 0x15fdf379), (0x4000000, 0xde883691), (0x20000, 0x7dfce5c0), (0x1000000, 0xf5314040)]),
    ("cthd2003", [(0x500000, 0xe364839e), (0x20000, 0xfc1f3809), (0x4000000, 0xde883691), (0x20000, 0x7dfce5c0), (0x1000000, 0xf5314040)]),
    ("fatfury2", [(0x100000, 0x2c9b8e6d), (0x20000, 0xd7dbbf39), (0x800000, 0x24c5b864), (0x20000, 0x820b0ba7), (0x400000, 0xd559fe79)]),
    ("ganryu", [(0x200000, 0xfdddab53), (0x20000, 0xa8dadec9), (0x1000000, 0x50fa1bd0), (0x20000, 0x30cc4099), (0x400000, 0xe5946733)]),
    ("garou", [(0x900000, 0x732f6415), (0x80000, 0xbe2ba1a5), (0x4000000, 0x1dcddf79), (0x40000, 0x36a806be), (0x1000000, 0x123d8987)]),
    ("garoubl", [(0x500000, 0x72a1fa07), (0x20000, 0x0ded51da), (0x4000000, 0x344d0a6a), (0x40000, 0xbbe464f7), (0x1000000, 0x3ae16bd4)]),
    ("garouh", [(0x900000, 0x1bf96e9e), (0x80000, 0xbe2ba1a5), (0x4000000, 0x1dcddf79), (0x40000, 0x36a806be), (0x1000000, 0x123d8987)]),
    ("garouha", [(0x900000, 0xcf9efacb), (0x80000, 0xbe2ba1a5), (0x4000000, 0x1dcddf79), (0x40000, 0x36a806be), (0x1000000, 0x123d8987)]),
    ("jockeygp", [(0x200000, 0x675ee81a), (0x20000, 0xbb0efa71), (0x1000000, 0xa4544a83), (0x40000, 0x374623ec), (0x200000, 0x443eadba)]),
    ("jockeygpa", [(0x100000, 0xd7b27a3f), (0x20000, 0xbb0efa71), (0x1000000, 0xa4544a83), (0x40000, 0x374623ec), (0x200000, 0x443eadba)]),
    ("kf10thep", [(0x800000, 0xd85ee546), (0x20000, 0x7f930e3c), (0x4000000, 0x27ead48e), (0x20000, 0x5a47d9ad), (0x1000000, 0x29d3cbc9)]),
    ("kf2k2mp", [(0x800000, 0x762ccc20), (0x20000, 0x29c0693e), (0x4000000, 0x466a0a91), (0x40000, 0xc7503351), (0x1000000, 0x29d3cbc9)]),
    ("kf2k2mp2", [(0x600000, 0x88366633), (0x20000, 0xdf4ce33b), (0x4000000, 0x466a0a91), (0x40000, 0xc7503351), (0x1000000, 0x29d3cbc9)]),
    ("kf2k2pla", [(0x500000, 0xfeaca548), (0x20000, 0x1a3ed064), (0x4000000, 0x466a0a91), (0x40000, 0xc7503351), (0x1000000, 0x29d3cbc9)]),
    ("kf2k2pls", [(0x500000, 0xdda07606), (0x20000, 0x595e0006), (0x4000000, 0x466a0a91), (0x40000, 0xc7503351), (0x1000000, 0x29d3cbc9)]),
    ("kf2k3bl", [(0x800000, 0xfd6ad490), (0x20000, 0xc47f8ac3), (0x4000000, 0xa0df78d4), (0x20000, 0x3a4969ff), (0x1000000, 0x2964f36e)]),
    ("kf2k3bla", [(0x700000, 0x7a4542d1), (0x20000, 0xc47f8ac3), (0x4000000, 0xa0df78d4), (0x20000, 0x3a4969ff), (0x1000000, 0x2964f36e)]),
    ("kf2k3pl", [(0x700000, 0xba3079d5), (0x20000, 0xa5d78a9a), (0x4000000, 0xa0df78d4), (0x20000, 0x3a4969ff), (0x1000000, 0x2964f36e)]),
    ("kf2k3upl", [(0x800000, 0x4c89b160), (0x20000, 0xeb232b3a), (0x4000000, 0xa0df78d4), (0x20000, 0x3a4969ff), (0x1000000, 0x2964f36e)]),
    ("kf2k5uni", [(0x800000, 0x080ba3d3), (0x20000, 0x6f074496), (0x4000000, 0x147f7acb), (0x20000, 0xf6fab859), (0x1000000, 0x29d3cbc9)]),
    ("kof10th", [(0x900000, 0xf6e46139), (0x40000, 0xe20eea22), (0x4000000, 0x147f7acb), (0x20000, 0xf6fab859), (0x1000000, 0x29d3cbc9)]),
    ("kof2000", [(0x900000, 0x14241a90), (0x80000, 0x38901d4d), (0x4000000, 0x358e050e), (0x40000, 0xd404db70), (0x1000000, 0xfe16ee57)]),
    ("kof2000n", [(0x500000, 0xef0f16a7), (0x80000, 0x38901d4d), (0x4000000, 0x358e050e), (0x40000, 0xd404db70), (0x1000000, 0xfe16ee57)]),
    ("kof2001", [(0x500000, 0x64d490a3), (0x20000, 0x6d209796), (0x4000000, 0xe823f915), (0x40000, 0x4bcc537b), (0x1000000, 0xf5314040)]),
    ("kof2001h", [(0x500000, 0xd206c9c3), (0x20000, 0x6d209796), (0x4000000, 0xe823f915), (0x40000, 0x4bcc537b), (0x1000000, 0xf5314040)]),
    ("kof2002", [(0x500000, 0x806c5687), (0x20000, 0xe0eaaba3), (0x4000000, 0x466a0a91), (0x40000, 0xc7503351), (0x1000000, 0x29d3cbc9)]),
    ("kof2002b", [(0x500000, 0x0c99dace), (0x20000, 0xe0eaaba3), (0x4000000, 0x802d2655), (0x40000, 0xc7503351), (0x1000000, 0x29d3cbc9)]),
    ("kof2003", [(0x900000, 0xaf17fc65), (0x80000, 0x3230e10f), (0x4000000, 0xa0df78d4), (0x40000, 0xdfcf8ef9), (0x1000000, 0x2964f36e)]),
    ("kof2003h", [(0x900000, 0xb4e0f0c7), (0x80000, 0x1d4ecb1e), (0x4000000, 0xaa4ccce6), (0x40000, 0xc08fa424), (0x1000000, 0x2964f36e)]),
    ("kof2k4se", [(0x500000, 0x164c058e), (0x20000, 0xa3c9b2d8), (0x4000000, 0xb5b2e848), (0x20000, 0x5a47d9ad), (0x1000000, 0x9e5f37b3)]),
    ("kof97oro", [(0x500000, 0xe7bb9d73), (0x20000, 0xcf6afb00), (0x2800000, 0x2f014174), (0x20000, 0x45348747), (0xc00000, 0x35656a78)]),
    ("kof98", [(0x600000, 0x4c73d1ca), (0x20000, 0x7f7b4805), (0x4000000, 0x882561a2), (0x40000, 0x4ef7016b), (0x1000000, 0xabeef163)]),
    ("kof98a", [(0x600000, 0x4c73d1ca), (0x20000, 0x7f7b4805), (0x4000000, 0x882561a2), (0x40000, 0x4ef7016b), (0x1000000, 0xabeef163)]),
    ("kof98k", [(0x600000, 0x4c73d1ca), (0x20000, 0x7f7b4805), (0x4000000, 0x882561a2), (0x40000, 0xce12da0c), (0x1000000, 0xabeef163)]),
    ("kof98ka", [(0x600000, 0x4c73d1ca), (0x20000, 0x7f7b4805), (0x4000000, 0x882561a2), (0x40000, 0xce9fb07c), (0x1000000, 0xabeef163)]),
    ("kof99", [(0x900000, 0x937518ff), (0x20000, 0x1b0133fe), (0x4000000, 0xf0db0638), (0x20000, 0x5e74539c), (0xe00000, 0x1fc7c930)]),
    ("kof99e", [(0x900000, 0xa3ea7cc9), (0x20000, 0x1b0133fe), (0x4000000, 0xf0db0638), (0x20000, 0x5e74539c), (0xe00000, 0x1fc7c930)]),
    ("kof99h", [(0x900000, 0x2bf5473e), (0x20000, 0x1b0133fe), (0x4000000, 0xf0db0638), (0x20000, 0x5e74539c), (0xe00000, 0x1fc7c930)]),
    ("kof99k", [(0x900000, 0x98b035f5), (0x20000, 0x1b0133fe), (0x4000000, 0xf0db0638), (0x20000, 0x5e74539c), (0xe00000, 0x1fc7c930)]),
    ("kof99ka", [(0x500000, 0x0bddb193), (0x20000, 0x1b0133fe), (0x4000000, 0xf0db0638), (0x20000, 0x5e74539c), (0xe00000, 0x1fc7c930)]),
    ("kog", [(0x600000, 0x5f7332c4), (0x20000, 0xec690592), (0x2800000, 0x79b7b827), (0x20000, 0x45348747), (0xc00000, 0x35656a78)]),
    ("lans2004", [(0x600000, 0x3bc017ee), (0x20000, 0x8699c63a), (0x3000000, 0x4f84d7ef), (0x20000, 0xd0604ad1), (0xa00000, 0x0c8b240d)]),
    ("matrim", [(0x500000, 0x4e09aab7), (0x80000, 0x10b1ce57), (0x4000000, 0x72a42784), (0x40000, 0x3a908482), (0x1000000, 0x40d12c68)]),
    ("matrimbl", [(0x500000, 0x4e09aab7), (0x80000, 0x631314cc), (0x4000000, 0x72a42784), (0x20000, 0x638ec96f), (0x1000000, 0x6853bf06)]),
    ("ms4plus", [(0x500000, 0xbc0fb49f), (0x20000, 0x07ff87ce), (0x3000000, 0x7d2c8109), (0x40000, 0x5229366b), (0x1000000, 0x3bf11f09)]),
    ("ms5plus", [(0x500000, 0x80ada704), (0x20000, 0x99ef577b), (0x4000000, 0xd8dbe2cf), (0x40000, 0xc946ea6d), (0x1000000, 0x4182838b)]),
    ("mslug3", [(0x900000, 0xe9655fc9), (0x80000, 0x2628d663), (0x4000000, 0x9787615e), (0x40000, 0x2f88e0c0), (0x1000000, 0x644b999c)]),
    ("mslug3a", [(0x900000, 0x6940f6c3), (0x80000, 0x2628d663), (0x4000000, 0x9787615e), (0x40000, 0x2f88e0c0), (0x1000000, 0x644b999c)]),
    ("mslug3b6", [(0x500000, 0xf565bdca), (0x20000, 0x39f1a271), (0x4000000, 0x9787615e), (0x40000, 0x2f88e0c0), (0x1000000, 0x644b999c)]),
    ("mslug3h", [(0x500000, 0xc20776a5), (0x80000, 0x2628d663), (0x4000000, 0x9787615e), (0x40000, 0x2f88e0c0), (0x1000000, 0x644b999c)]),
    ("mslug4", [(0x500000, 0x00614868), (0x80000, 0x1eaa05e0), (0x3000000, 0x7d2c8109), (0x40000, 0x5229366b), (0x1000000, 0x3bf11f09)]),
    ("mslug4h", [(0x500000, 0xe04b1f5a), (0x80000, 0x1eaa05e0), (0x3000000, 0x7d2c8109), (0x40000, 0x5229366b), (0x1000000, 0x3bf11f09)]),
    ("mslug5", [(0x800000, 0xf403831e), (0x20000, 0x64952683), (0x4000000, 0xd8dbe2cf), (0x40000, 0xc946ea6d), (0x1000000, 0x4182838b)]),
    ("mslug5b", [(0x500000, 0x28c8f4a7), (0x20000, 0x99ef577b), (0x4000000, 0xd8dbe2cf), (0x20000, 0xbf1601bc), (0x1000000, 0x98621844)]),
    ("mslug5h", [(0x800000, 0x0251c114), (0x20000, 0x64952683), (0x4000000, 0xd8dbe2cf), (0x40000, 0xc946ea6d), (0x1000000, 0x4182838b)]),
    ("mslugx", [(0x500000, 0x2acd134f), (0x20000, 0xfb6f441d), (0x3000000, 0x0c046464), (0x20000, 0xfd42a842), (0xa00000, 0x3a0d8e6a)]),
    ("nitd", [(0x100000, 0xe1846639), (0x20000, 0xdd3bf47c), (0x1000000, 0xd41fde05), (0x40000, 0x3ee3a748), (0x400000, 0x24b0480c)]),
    ("pnyaa", [(0x100000, 0x3db12b12), (0x20000, 0x88ffbb15), (0x1000000, 0xd238a4be), (0x40000, 0x2e1478d2), (0x400000, 0x1ac7db71)]),
    ("pnyaaa", [(0x100000, 0x603fdc4b), (0x20000, 0x88ffbb15), (0x1000000, 0xd238a4be), (0x40000, 0x2e1478d2), (0x400000, 0x1ac7db71)]),
    ("preisle2", [(0x500000, 0x04dbda82), (0x20000, 0x666cabdc), (0x3000000, 0x80f0c088), (0x20000, 0x8efd4014), (0x600000, 0x2eebf135)]),
    ("rotd", [(0x800000, 0x8446478a), (0x20000, 0xc155d4ff), (0x4000000, 0x41d5875e), (0x40000, 0x9085c96b), (0x1000000, 0x2964f8d1)]),
    ("rotdh", [(0x300000, 0x7ea79e00), (0x20000, 0xc155d4ff), (0x4000000, 0x41d5875e), (0x40000, 0x9085c96b), (0x1000000, 0x2964f8d1)]),
    ("s1945p", [(0x500000, 0x14ecbcc9), (0x20000, 0x121a4f94), (0x4000000, 0xa4d1c80f), (0x20000, 0x994b4487), (0x1000000, 0x7ea05e1c)]),
    ("samsh5sp", [(0x800000, 0xe74232bd), (0x20000, 0xc297f973), (0x4000000, 0x12cb7591), (0x40000, 0x65d0a072), (0x1000000, 0xae5a592d)]),
    ("samsh5sph", [(0x800000, 0x383a6c8b), (0x20000, 0xc297f973), (0x4000000, 0x12cb7591), (0x40000, 0x65d0a072), (0x1000000, 0xae5a592d)]),
    ("samsh5spho", [(0x800000, 0x3757a0e9), (0x20000, 0xc297f973), (0x4000000, 0x12cb7591), (0x40000, 0x65d0a072), (0x1000000, 0xae5a592d)]),
    ("samsho5", [(0x800000, 0x954e673f), (0x20000, 0x2ad6048b), (0x4000000, 0x5bd81e0a), (0x40000, 0x2fbed8b2), (0x1000000, 0xe32a49d0)]),
    ("samsho5a", [(0x800000, 0x0b5fa3a9), (0x20000, 0x2ad6048b), (0x4000000, 0x5bd81e0a), (0x40000, 0x2fbed8b2), (0x1000000, 0xe32a49d0)]),
    ("samsho5b", [(0x800000, 0x9347778b), (0x20000, 0x33227d62), (0x4000000, 0xe0a65633), (0x20000, 0x18114fb1), (0x1000000, 0xfbfb6ea1)]),
    ("samsho5h", [(0x800000, 0xc9238229), (0x20000, 0x2ad6048b), (0x4000000, 0x5bd81e0a), (0x40000, 0x2fbed8b2), (0x1000000, 0xe32a49d0)]),
    ("sengoku3", [(0x200000, 0xbb321921), (0x20000, 0xc1e27cc7), (0x2000000, 0x6162bc9b), (0x40000, 0xd24181dc), (0xe00000, 0x7f45a0b5)]),
    ("sengoku3a", [(0x200000, 0xe5ae0bc8), (0x20000, 0xc1e27cc7), (0x2000000, 0x6162bc9b), (0x40000, 0xd24181dc), (0xe00000, 0x7f45a0b5)]),
    ("ssideki", [(0x100000, 0xfcaa09eb), (0x20000, 0x97689804), (0x600000, 0x4633a24d), (0x20000, 0x49f17d2d), (0x200000, 0x22c097a5)]),
    ("svc", [(0x800000, 0xafe68f44), (0x80000, 0xad184232), (0x4000000, 0x5fb1bb50), (0x40000, 0xbbbd41c8), (0x1000000, 0x1bdd8c7c)]),
    ("svcboot", [(0x800000, 0x3c23e3e2), (0x20000, 0x3334ac31), (0x4000000, 0xf4b02ae1), (0x40000, 0xf3bbeee3), (0x1000000, 0xb2245d94)]),
    ("svcplus", [(0x600000, 0x0adb2019), (0x20000, 0xaaef740c), (0x4000000, 0xf4b02ae1), (0x40000, 0xf3bbeee3), (0x1000000, 0xb2245d94)]),
    ("svcplusa", [(0x600000, 0x824b2798), (0x20000, 0xaaef740c), (0x4000000, 0xf4b02ae1), (0x40000, 0xf3bbeee3), (0x1000000, 0xb2245d94)]),
    ("svcsplus", [(0x800000, 0x3ad55c92), (0x20000, 0x0b6fd62e), (0x4000000, 0xf4b02ae1), (0x40000, 0xf3bbeee3), (0x1000000, 0xb2245d94)]),
    ("zupapa", [(0x100000, 0xeb3b6492), (0x20000, 0x307967ba), (0x1000000, 0xcd6d809b), (0x20000, 0x5a3b3191), (0x200000, 0xd3a7e1ff)]),
];

#[test]
#[ignore = "needs ROMs in RMAME_ROMPATH"]
fn chips_match_mame() {
    let path = std::env::var("RMAME_ROMPATH").expect("RMAME_ROMPATH");
    let loader = RomSetLoader::from_rompath_str(&path);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some((game, expected)) =
                    MAME.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let Some(meta) = find_neogeo_machine(game) else {
                        continue;
                    };
                    let mut set = loader.load_verified(meta).unwrap();
                    let roms = cartridge_roms(meta, &mut set);
                    let parts = [
                        ("program", &roms.program),
                        ("text", &roms.text),
                        ("sprites", &roms.sprites),
                        ("sound", &roms.sound),
                        ("samples", &roms.samples),
                    ];
                    for ((name, rom), expected) in parts.into_iter().zip(expected) {
                        let found = (rom.len(), crc32_ieee(rom));
                        if found != *expected {
                            wrong.lock().unwrap().push(format!(
                                "{game} {name}: {:x} {:08x}, MAME has {:x} {:08x}",
                                found.0, found.1, expected.0, expected.1
                            ));
                        }
                    }
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The same for made-up chips, so that a slip shows without any ROMs. Each
/// value is the CRC-32 of the sizes and CRCs of all regions, and dates from
/// when `chips_match_mame` passed for every board.
#[rustfmt::skip]
const MADE_UP: &[(&str, u32)] = &[
    ("bangbead", 0x23e37c8e), ("ct2k3sa", 0x60005531), ("ct2k3sp", 0xa1166f2f), ("cthd2003", 0x81a7715b),
    ("fatfury2", 0x26681dee), ("ganryu", 0x7036acd4), ("garou", 0x351c0c8b), ("garoubl", 0xcc943813),
    ("garouh", 0x80f9215f), ("garouha", 0x351c0c8b), ("jockeygp", 0x9c4eb934), ("jockeygpa", 0x9d6c0781),
    ("kf10thep", 0x9804c06f), ("kf2k2mp", 0x82509645), ("kf2k2mp2", 0xf24f607a), ("kf2k2pla", 0xe5944885),
    ("kf2k2pls", 0xe5944885), ("kf2k3bl", 0xd93581a4), ("kf2k3bla", 0x3fe4208a), ("kf2k3pl", 0x3fe4208a),
    ("kf2k3upl", 0x7534f62a), ("kf2k5uni", 0x3f792844), ("kof10th", 0x94c07a1a), ("kof2000", 0xd3fc5584),
    ("kof2000n", 0xf3fa3e1d), ("kof2001", 0xe7c3e1ec), ("kof2001h", 0xe7c3e1ec), ("kof2002", 0xb39e3b07),
    ("kof2002b", 0x51df4e02), ("kof2003", 0x98bf4a5d), ("kof2003h", 0x08cb21de), ("kof2k4se", 0xf98af71d),
    ("kof97oro", 0x49614fb6), ("kof98", 0x6ad28891), ("kof98a", 0x6ad28891), ("kof98k", 0x6ad28891),
    ("kof98ka", 0x6ad28891), ("kof99", 0x4c9efe06), ("kof99e", 0x4c9efe06), ("kof99h", 0x4c9efe06),
    ("kof99k", 0x4c9efe06), ("kof99ka", 0x6ab736e8), ("kog", 0xc84d0162), ("lans2004", 0xf082245b),
    ("matrim", 0x53df927d), ("matrimbl", 0x7edc58bf), ("ms4plus", 0xbc1afd0f), ("ms5plus", 0x60ee64d8),
    ("mslug3", 0xce8c6e3f), ("mslug3a", 0x3ca2c802), ("mslug3b6", 0x9ce42a92), ("mslug3h", 0xc7532c0a),
    ("mslug4", 0x8c1779e7), ("mslug4h", 0x8c1779e7), ("mslug5", 0x906bc73e), ("mslug5b", 0x68c2199b),
    ("mslug5h", 0x906bc73e), ("mslugx", 0xbdc2c323), ("nitd", 0x4bbbe488), ("pnyaa", 0x35c025b5),
    ("pnyaaa", 0x35c025b5), ("preisle2", 0xc137d5bd), ("rotd", 0x2fcf5e3b), ("rotdh", 0x6f39809a),
    ("s1945p", 0x9c22ba9a), ("samsh5sp", 0xd7cec24a), ("samsh5sph", 0xd7cec24a), ("samsh5spho", 0xd7cec24a),
    ("samsho5", 0x399fe9b5), ("samsho5a", 0x399fe9b5), ("samsho5b", 0x5019c024), ("samsho5h", 0x399fe9b5),
    ("sengoku3", 0x3ba38109), ("sengoku3a", 0x3ba38109), ("ssideki", 0x6f40ba4f), ("svc", 0x198e350f),
    ("svcboot", 0x8250a096), ("svcplus", 0xf5e4ce9e), ("svcplusa", 0x6ae99c75), ("svcsplus", 0x7eca7c9e),
    ("zupapa", 0x4b84bb82),
];

/// A cartridge with noise in its chips, as large as the real ones. Sprites
/// are cut down, which leaves the patterns intact.
fn made_up(meta: &MachineMetadata, noise: &[u8]) -> LoadedRomSet {
    let mut set = LoadedRomSet::default();
    for chip in meta.roms {
        let end = match chip.mode {
            RomLoadMode::Load16Byte => (chip.offset & !1) + 2 * chip.size,
            RomLoadMode::Load32Byte => (chip.offset & !3) + 4 * chip.size,
            RomLoadMode::Load32WordSwap => (chip.offset & !3) + 2 * chip.size,
            RomLoadMode::Load16WordSwapContinue => chip.offset + chip.size / 2,
            _ => chip.offset + chip.size,
        };
        let region = set.regions.entry(chip.region.into()).or_default();
        region.resize(region.len().max(end), 0);
    }
    for (name, region) in &mut set.regions {
        while name == "sprites" && region.len() > 0x600000 {
            region.truncate(region.len() / 2);
        }
        region.clone_from(&noise[name.len()..][..region.len()].to_vec());
        if name == "maincpu" {
            // Calls and loads the copies' boards look for.
            for (n, at) in (0..region.len()).step_by(0x3a).enumerate() {
                let code: [u8; 4] = [[0x4e, 0xb9], [0x43, 0xf9], [0x4e, 0xb8], [0x43, 0xb9]]
                    .map(|code: [u8; 2]| [code[0], code[1], 0, 0])[n & 3];
                if let Some(to) = region.get_mut(at..at + 4) {
                    to.copy_from_slice(&code);
                }
            }
        }
    }
    set
}

#[test]
fn made_up_chips_unscramble_as_before() {
    let mut seed = 1u64;
    let noise: Vec<u8> = (0..0x200000 + 1)
        .flat_map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed.to_le_bytes()
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some((game, _)) =
                    MAME.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let meta = find_neogeo_machine(game).unwrap();
                    let roms = cartridge_roms(meta, &mut made_up(meta, &noise));
                    let parts = [
                        &roms.program,
                        &roms.text,
                        &roms.sprites,
                        &roms.sound,
                        &roms.samples,
                        &roms.samples_b,
                    ];
                    let sums = parts.map(|rom| [rom.len() as u32, crc32_ieee(rom)]);
                    let sum = crc32_ieee(
                        &sums
                            .concat()
                            .iter()
                            .flat_map(|v| v.to_le_bytes())
                            .collect::<Vec<_>>(),
                    );
                    if !MADE_UP.contains(&(game, sum)) {
                        wrong
                            .lock()
                            .unwrap()
                            .push(format!("(\"{game}\", 0x{sum:08x}),"));
                    }
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn every_scrambled_board_is_checked() {
    let checked = |game: &str| MAME.iter().any(|(name, _)| *name == game);
    let chips = ["mslug", "kof97", "samsho2", "mmmbanc"];
    for game in chips {
        assert!(!checked(game));
        let mut roms = Roms {
            program: (0..=255).cycle().take(0x200000).collect(),
            ..Default::default()
        };
        let plain = roms.program.clone();
        unscramble(game, &mut roms);
        assert!(roms.program == plain && roms.sprites.is_empty(), "{game}");
    }
    for (n, (game, _)) in MAME.iter().enumerate() {
        assert!(find_neogeo_machine(game).is_some(), "{game}");
        assert!(MAME[..n].iter().all(|(other, _)| other < game), "{game}");
    }
    assert_eq!(MAME.len(), 81);
}
