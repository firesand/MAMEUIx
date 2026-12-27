//! Cartridge labels, hashes and orientations from MAME 0.289 cv1k.cpp.
//! CPU and sound flash have crossed byte lanes, the NAND is byte-wide.
use rmame_core::{
    MachineMetadata, PlatformKind, RomEntry,
    RomLoadMode::{self, Linear, Load16WordSwap},
};

const fn chip(
    region: &'static str,
    offset: usize,
    size: usize,
    mode: RomLoadMode,
    name: &'static str,
    crc32: u32,
    sha1: &'static str,
) -> RomEntry {
    RomEntry {
        region,
        offset,
        size,
        mode,
        name,
        crc32,
        sha1: Some(sha1),
        optional: false,
    }
}

const fn game(
    short_name: &'static str,
    description: &'static str,
    year: &'static str,
    manufacturer: &'static str,
    clone_of: Option<&'static str>,
    portrait: bool,
    roms: &'static [RomEntry],
) -> MachineMetadata {
    MachineMetadata {
        short_name,
        description,
        year,
        manufacturer,
        platform: PlatformKind::Cv1000,
        clone_of,
        rom_of: clone_of,
        screen_width: if portrait { 240 } else { 320 },
        screen_height: if portrait { 320 } else { 240 },
        refresh_hz: 6_400_000.0 / (407.0 * 262.0),
        is_bios: false,
        is_synthetic_demo: false,
        roms,
    }
}

pub fn find_cv1000_machine(name: &str) -> Option<&'static MachineMetadata> {
    CV1000_MACHINES
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(name))
}

#[rustfmt::skip]
pub static CV1000_MACHINES:&[MachineMetadata]=&[
    game("ddpdfk", "DoDonPachi Dai-Fukkatsu Ver 1.5 (Japan, 2008/06/23 MASTER VER 1.5)", "2008", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x400000, Load16WordSwap, "ddpdfk_u4", 0x9976d699, "9dfe9d1daf6f638cafce8cdc5230209e2bcb7522"),
        chip("nand", 0x0, 0x8400000, Linear, "ddpdfk_u2", 0x84a51a4f, "291a6279c0746d2eb8630e7d6d886043f0cfdd94"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x27032cde, "5b58d0140d72b91db4e763ca4af93060d36ac74d"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xa6178c2c, "7742ad1de2e4b0d0206ad11d467ea35da36352df"),
    ]),
    game("ddpdfk10", "DoDonPachi Dai-Fukkatsu Ver 1.0 (Japan, 2008/05/16 MASTER VER)", "2008", "Cave (AMI license)", Some("ddpdfk"), true, &[
        chip("maincpu", 0x0, 0x400000, Load16WordSwap, "ddpdfk10_u4", 0xa3d650b2, "46a7551760e18c2cecd372c3f4be16f6600efc2c"),
        chip("nand", 0x0, 0x8400000, Linear, "ddpdfk10_u2", 0xd349cb2a, "c364c36b69b93f8f62390f185d044f51056669ff"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x27032cde, "5b58d0140d72b91db4e763ca4af93060d36ac74d"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xa6178c2c, "7742ad1de2e4b0d0206ad11d467ea35da36352df"),
    ]),
    game("deathsml", "Deathsmiles (Japan, 2007/10/09 MASTER VER)", "2007", "Cave (AMI license)", None, false, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "u4", 0x1a7b98bf, "07798a4a846e5802756396b34df47d106895c1f1"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x59ef5d78, "426e506b6d88948aa55aec71c0db6e91da3d490d"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xaab718c8, "0e636c46d06151abd6f73232bc479dafcafe5327"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0x83881d84, "6e2294b247dfcbf0ced155dc45c706f29052775d"),
    ]),
    game("dfkbl", "DoDonPachi Dai-Fukkatsu Black Label (Japan, 2010/1/18 BLACK LABEL)", "2010", "Cave", None, true, &[
        chip("maincpu", 0x0, 0x400000, Load16WordSwap, "u4", 0x8092ca9d, "75e16cd7c8d0f9c715115ce12da5c245fbcd2416"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x29f9d73a, "ed978ab5e3ad8c05e7778a91bfb5aaa17b0f72d9"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x36d4093b, "4aed7e2f7c0d2c9bceeb110a9907d8d99d55f4c3"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0x31f9eb0a, "322158779e969bb321241065dd49c1167b91ff6c"),
    ]),
    game("dsmbl", "Deathsmiles MegaBlack Label (Japan, 2008/10/06 MEGABLACK LABEL VER)", "2008", "Cave (AMI license)", None, false, &[
        chip("maincpu", 0x0, 0x400000, Load16WordSwap, "u4", 0x77fc5ad1, "afe044fc16e9494143c876879b033caccd08cf22"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0xd6b85b7a, "4674f6ad07f6a03904ca3d05060816b8fe061add"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xa9536a6a, "4b9dcaf6803b1fcfdf73ae9daabc4508fec71631"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0x3b673326, "1ae847eb4e752fef1d72081d82344f0ad0537c31"),
    ]),
    game("espgal2", "Espgaluda II (Japan, 2005/11/14.MASTER VER.)", "2005", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "espgal2_u4", 0x2cb37c03, "da438efc497f72aa345d2cdb0143d269e51576d3"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x222f58c7, "d47a5085a1debd9cb8c61d88cd39e4f5036d1797"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xb9a10c22, "4561f95c6018c9716077224bfe9660e61fb84681"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc76b1ec4, "b98a53d41a995d968e0432ed824b0b06d93dcea8"),
    ]),
    game("espgal2a", "Espgaluda II (Japan, 2005/11/14 MASTER VER, newer CV1000-B PCB)", "2005", "Cave (AMI license)", Some("espgal2"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "espgal2a_u4", 0x843608b8, "2f5fcd38e76df531a923cd9956104cef5185aaa9"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x222f58c7, "d47a5085a1debd9cb8c61d88cd39e4f5036d1797"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xb9a10c22, "4561f95c6018c9716077224bfe9660e61fb84681"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc76b1ec4, "b98a53d41a995d968e0432ed824b0b06d93dcea8"),
    ]),
    game("espgal2b", "Espgaluda II (Japan, 2005/11/14 MASTER VER, original CV1000-B PCB)", "2005", "Cave (AMI license)", Some("espgal2"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "espgal2b_u4", 0x09c908bb, "7d6031fd3542b3e1d296ff218feb40502fd78694"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x222f58c7, "d47a5085a1debd9cb8c61d88cd39e4f5036d1797"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xb9a10c22, "4561f95c6018c9716077224bfe9660e61fb84681"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc76b1ec4, "b98a53d41a995d968e0432ed824b0b06d93dcea8"),
    ]),
    game("futari10", "Mushihime-Sama Futari Ver 1.0 (Japan, 2006/10/23 MASTER VER.)", "2006", "Cave (AMI license)", Some("futari15"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "futari10_u4", 0xb127dca7, "e1f518bc72fc1cdf69aefa89eafa4edaf4e84778"),
        chip("nand", 0x0, 0x8400000, Linear, "futari10_u2", 0x78ffcd0c, "0e2937edec15ce3f5741b72ebd3bbaaefffb556e"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x39f1e1f4, "53d12f59a56df35c705408c76e6e02118da656f1"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc631a766, "8bb6934a2f5b8a9841c3dcf85192b1743773dd8b"),
    ]),
    game("futari15", "Mushihime-Sama Futari Ver 1.5 (Japan, 2006/12/8.MASTER VER. 1.54.)", "2006", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "futari15_u4", 0xe8c5f128, "45fb8066fdbecb83fdc2e14555c460d0c652cd5f"),
        chip("nand", 0x0, 0x8400000, Linear, "futari15_u2", 0xb9eae1fc, "410f8e7cfcbfd271b41fb4f8d049a13a3191a1f9"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x39f1e1f4, "53d12f59a56df35c705408c76e6e02118da656f1"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc631a766, "8bb6934a2f5b8a9841c3dcf85192b1743773dd8b"),
    ]),
    game("futari15a", "Mushihime-Sama Futari Ver 1.5 (Japan, 2006/12/8 MASTER VER 1.54)", "2006", "Cave (AMI license)", Some("futari15"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "futari15a_u4", 0xa609cf89, "56752fae9f42fa852af8ee2eae79e25ec7f17953"),
        chip("nand", 0x0, 0x8400000, Linear, "futari15_u2", 0xb9eae1fc, "410f8e7cfcbfd271b41fb4f8d049a13a3191a1f9"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x39f1e1f4, "53d12f59a56df35c705408c76e6e02118da656f1"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc631a766, "8bb6934a2f5b8a9841c3dcf85192b1743773dd8b"),
    ]),
    game("futaribl", "Mushihime-Sama Futari Black Label - Another Ver (World, 2009/11/27 INTERNATIONAL BL)", "2007", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "futaribli_u4", 0x1971dd16, "e75993f2978cbaaf925b4b8bb33d094a5a7cebf0"),
        chip("nand", 0x0, 0x8400000, Linear, "futariblk_u2", 0x08c6fd62, "e1fc386b2b0e41906c724287cbf82304297e0150"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x39f1e1f4, "53d12f59a56df35c705408c76e6e02118da656f1"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc631a766, "8bb6934a2f5b8a9841c3dcf85192b1743773dd8b"),
    ]),
    game("futariblj", "Mushihime-Sama Futari Black Label (Japan, 2007/12/11 BLACK LABEL VER)", "2007", "Cave (AMI license)", Some("futaribl"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "futariblk_u4", 0xb9467b6d, "64782807fe69acb4ae028e36c5c689d8bd9b7857"),
        chip("nand", 0x0, 0x8400000, Linear, "futariblk_u2", 0x08c6fd62, "e1fc386b2b0e41906c724287cbf82304297e0150"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x39f1e1f4, "53d12f59a56df35c705408c76e6e02118da656f1"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xc631a766, "8bb6934a2f5b8a9841c3dcf85192b1743773dd8b"),
    ]),
    game("ibara", "Ibara (Japan, 2005/03/22 MASTER VER.., '06. 3. 7 ver.)", "2005", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "ibara_u4", 0xd5fb6657, "4b2c9057cc765054232f520ee1c93495bc6b301e"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x55840976, "4982bdce84f9603adfed7a618f18bc80359ab81e"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xee5e585d, "7eeba4ee693060e927f8c46b16e39227c6a62392"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xf0aa3cb6, "f9d137cd879e718811b2d21a0af2a9c6b7dca2f9"),
    ]),
    game("ibarablk", "Ibara Kuro Black Label (Japan, 2006/02/06. MASTER VER.)", "2006", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "ibarablk_u4", 0xee1f1f77, "ac276f3955aa4dde2544af4912819a7ae6bcf8dd"),
        chip("nand", 0x0, 0x8400000, Linear, "ibarablk_u2", 0x5e46be44, "bed5f1bf452f2cac58747ecabec3c4392566a3a7"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xa436bb22, "0556e771cc02638bf8814315ba671c2d442594f1"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xd11ab6b6, "2132191cbe847e2560423e4545c969f21f8ff825"),
    ]),
    game("ibarablka", "Ibara Kuro Black Label (Japan, 2006/02/06 MASTER VER.)", "2006", "Cave (AMI license)", Some("ibarablk"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "ibarablka_u4", 0xa9d43839, "507696e616608c05893c7ac2814b3365e9cb0720"),
        chip("nand", 0x0, 0x8400000, Linear, "ibarablka_u2", 0x33400d96, "09c22b5431ac3726bf88c56efd970f56793f825a"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xa436bb22, "0556e771cc02638bf8814315ba671c2d442594f1"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xd11ab6b6, "2132191cbe847e2560423e4545c969f21f8ff825"),
    ]),
    game("ibarao", "Ibara (Japan, 2005/03/22 MASTER VER..)", "2005", "Cave (AMI license)", Some("ibara"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "ibarao_u4", 0x8e6c155d, "38ac2107dc7824836e2b4e04c7180d5ae43c9b79"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x55840976, "4982bdce84f9603adfed7a618f18bc80359ab81e"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0xee5e585d, "7eeba4ee693060e927f8c46b16e39227c6a62392"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xf0aa3cb6, "f9d137cd879e718811b2d21a0af2a9c6b7dca2f9"),
    ]),
    game("mmmbanc", "Medal Mahjong Moukari Bancho (Japan, 2007/06/05 MASTER VER.)", "2007", "Cave (AMI license)", None, false, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "u4", 0x5589d8c6, "43fbdb0effe2bc0e7135698757b6ee50200aecde"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x2e38965a, "2b58d1cd1a3dbc261d4a46805d2ea015fe22c444"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x4caaa1bf, "9b92c13eac05601da4d9bb3eb727c156974e9f0c"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0x8e3a51ba, "e34cf9acb13c3d8ca6cd1306b060b1d429872abd"),
    ]),
    game("mmpork", "Muchi Muchi Pork! (Japan, 2007/ 4/17 MASTER VER.)", "2007", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "u4", 0xd06cfa42, "5707feb4b3e5265daf5926f38c38612b24106f1f"),
        chip("nand", 0x0, 0x8400000, Linear, "u2", 0x1ee961b8, "81a2eba704ac1cf7fc44fa7c6a3f50e3570c104f"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x4a4b36df, "5db5ce6fa47e5ca3263d4bd19315890c6d29df66"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xce83d07b, "a5947467c8f5b7c4b0ad8e32df2ee29b787e355f"),
    ]),
    game("mushisam", "Mushihime-Sama (Japan, 2004/10/12.MASTER VER.)", "2004", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "mushisam_u4", 0x15321b30, "d2cd714ff2299eeab6f9a7c219dfb559c8f98b45"),
        chip("nand", 0x0, 0x8400000, Linear, "mushisam_u2", 0x4f0a842a, "33f3550ec676a7088b6348cd72c16cc6594afb84"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x138e2050, "9e86489a4e65af5efb5495adf6d4b3e01d5b2816"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe3d05c9f, "130c3d62317da1729c85bd178bd51500edd73ada"),
    ]),
    game("mushisama", "Mushihime-Sama (Japan, 2004/10/12 MASTER VER.)", "2004", "Cave (AMI license)", Some("mushisam"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "mushisama_u4", 0x0b5b30b2, "35fd1bb1561c30b311b4325bc8f4628f2fccd20b"),
        chip("nand", 0x0, 0x8400000, Linear, "mushisam_u2", 0x4f0a842a, "33f3550ec676a7088b6348cd72c16cc6594afb84"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x138e2050, "9e86489a4e65af5efb5495adf6d4b3e01d5b2816"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe3d05c9f, "130c3d62317da1729c85bd178bd51500edd73ada"),
    ]),
    game("mushisamb", "Mushihime-Sama (Japan, 2004/10/12 MASTER VER)", "2004", "Cave (AMI license)", Some("mushisam"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "mushisamb_u4", 0x9f1c7f51, "f82ae72ec03687904ca7516887080be92365a5f3"),
        chip("nand", 0x0, 0x8400000, Linear, "mushisam_u2", 0x4f0a842a, "33f3550ec676a7088b6348cd72c16cc6594afb84"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x138e2050, "9e86489a4e65af5efb5495adf6d4b3e01d5b2816"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe3d05c9f, "130c3d62317da1729c85bd178bd51500edd73ada"),
    ]),
    game("mushitam", "Puzzle! Mushihime-Tama (Japan, 2005/09/09.MASTER VER)", "2005", "Cave (AMI license)", None, false, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "mushitam_u4", 0xc49eb6b1, "c40ee5de89e3f1cb49ac19687657dd2b42a88d81"),
        chip("nand", 0x0, 0x8400000, Linear, "mushitam_u2", 0x8ba498ab, "459c0b4ab831bbe019bdd5b0ac56955948b9e3a6"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x701a912a, "85c198946fb693d99928ea2595c84ba4d9dc8157"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0x6feeb9a1, "992711c80e660c32f97b343c2ce8184fddd7364e"),
    ]),
    game("mushitama", "Puzzle! Mushihime-Tama (Japan, 2005/09/09 MASTER VER)", "2005", "Cave (AMI license)", Some("mushitam"), false, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "mushitama_u4", 0x4a23e6c8, "d44c287bb88e6d413a8d35d75bc1b4928ad52cdf"),
        chip("nand", 0x0, 0x8400000, Linear, "mushitam_u2", 0x8ba498ab, "459c0b4ab831bbe019bdd5b0ac56955948b9e3a6"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x701a912a, "85c198946fb693d99928ea2595c84ba4d9dc8157"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0x6feeb9a1, "992711c80e660c32f97b343c2ce8184fddd7364e"),
    ]),
    game("pinkswts", "Pink Sweets: Ibara Sorekara (Japan, 2006/04/06 MASTER VER....)", "2006", "Cave (AMI license)", None, true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "pinkswts_u4", 0x5d812c9e, "db821ec3892fd150513749d64a8b60bf147f3275"),
        chip("nand", 0x0, 0x8400000, Linear, "pinkswts_u2", 0xa2fa5363, "5be327534840871592df523ac82ee1927bd79d67"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x4b82d250, "ee98dbc3f791efb6d58f3945bcb2044667ae7978"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe93f0627, "6f5ec0ade87f7fc42a58a8f125557a4d1f3f187d"),
    ]),
    game("pinkswtsa", "Pink Sweets: Ibara Sorekara (Japan, 2006/04/06 MASTER VER...)", "2006", "Cave (AMI license)", Some("pinkswts"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "pnkswtsa_u4", 0xee3339b2, "995988d370731a7074b49ce8752525dadf06a954"),
        chip("nand", 0x0, 0x8400000, Linear, "pnkswtsa_u2", 0x829a862e, "8c0ee2a0eb33b68869252fd68aed74820a904287"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x4b82d250, "ee98dbc3f791efb6d58f3945bcb2044667ae7978"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe93f0627, "6f5ec0ade87f7fc42a58a8f125557a4d1f3f187d"),
    ]),
    game("pinkswtsb", "Pink Sweets: Ibara Sorekara (Japan, 2006/04/06 MASTER VER.)", "2006", "Cave (AMI license)", Some("pinkswts"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "pnkswtsb_u4", 0x68bcc009, "2fef544b93c61161a37365f868b431d8262e4b21"),
        chip("nand", 0x0, 0x8400000, Linear, "pnkswtsx_u2", 0x91e4deb2, "893cb10d6f805df7cb4a1bb709a3ea6de147b7e9"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x4b82d250, "ee98dbc3f791efb6d58f3945bcb2044667ae7978"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe93f0627, "6f5ec0ade87f7fc42a58a8f125557a4d1f3f187d"),
    ]),
    game("pinkswtssc", "Pink Sweets: Suicide Club (2017/10/31 SUICIDECLUB VER., bootleg)", "2017", "bootleg (Four Horsemen)", Some("pinkswts"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "suicideclub.u4", 0x5e03662f, "b974204b8dcd55fc1b7775f7c1806150919caff3"),
        chip("nand", 0x0, 0x8400000, Linear, "suicideclub.u2", 0x32324608, "cec1416c943520cb3f91eb295e2ba864a0db7d45"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x4b82d250, "ee98dbc3f791efb6d58f3945bcb2044667ae7978"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe93f0627, "6f5ec0ade87f7fc42a58a8f125557a4d1f3f187d"),
    ]),
    game("pinkswtsx", "Pink Sweets: Ibara Sorekara (Japan, 2006/xx/xx MASTER VER.)", "2006", "Cave (AMI license)", Some("pinkswts"), true, &[
        chip("maincpu", 0x0, 0x200000, Load16WordSwap, "pnkswtsx_u4", 0x8fe05bf0, "5cd45ac0e74690787c83d3fb383a65ed7cd47104"),
        chip("nand", 0x0, 0x8400000, Linear, "pnkswtsx_u2", 0x91e4deb2, "893cb10d6f805df7cb4a1bb709a3ea6de147b7e9"),
        chip("ymz770", 0x0, 0x400000, Load16WordSwap, "u23", 0x4b82d250, "ee98dbc3f791efb6d58f3945bcb2044667ae7978"),
        chip("ymz770", 0x400000, 0x400000, Load16WordSwap, "u24", 0xe93f0627, "6f5ec0ade87f7fc42a58a8f125557a4d1f3f187d"),
    ]),
];
