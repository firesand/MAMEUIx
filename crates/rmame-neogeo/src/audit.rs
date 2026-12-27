//! MVS cartridge inventory only. Sizes, raw region offsets, CRC-32 and
//! SHA-1 come from MAME 0.289 -listxml. Each audit selects the European
//! BIOS used by the ordinary MVS catalog. Offsets are descriptive only.
//! Pass these entries to RomSetLoader::audit, never to a machine loader.
//! They intentionally contain no cartridge mapping or execution logic.

use rmame_core::{MachineMetadata, PlatformKind, RomEntry, RomLoadMode};

const fn chip(
    name: &'static str,
    region: &'static str,
    offset: usize,
    size: usize,
    crc32: u32,
    sha1: &'static str,
) -> RomEntry {
    RomEntry {
        name,
        region,
        offset,
        size,
        crc32,
        sha1: Some(sha1),
        mode: RomLoadMode::Linear,
        optional: false,
    }
}

const fn cartridge(
    short_name: &'static str,
    description: &'static str,
    year: &'static str,
    manufacturer: &'static str,
    clone_of: Option<&'static str>,
    roms: &'static [RomEntry],
) -> MachineMetadata {
    MachineMetadata {
        short_name,
        description,
        year,
        manufacturer,
        platform: PlatformKind::NeoGeo,
        clone_of,
        rom_of: Some("neogeo"),
        screen_width: 320,
        screen_height: 224,
        refresh_hz: 6_000_000.0 / (384.0 * 264.0),
        is_bios: false,
        is_synthetic_demo: false,
        roms,
    }
}

#[rustfmt::skip]
const SYSTEM: [RomEntry;4] = [
    chip("000-lo.lo", "zoomy", 0x0000000, 0x020000, 0x5a86cff2, "5992277debadeb64d1c1c64b0a92d9293eaf7e4a"),
    chip("sfix.sfix", "fixedbios", 0x0000000, 0x020000, 0xc2ea0cfd, "fd4a618cdcdbf849374f0a50dd8efe9dbab706c3"),
    chip("sm1.sm1", "audiobios", 0x0000000, 0x020000, 0x94416d67, "42f9d7ddd6c0931fd64226a60dc73602b2819dcf"),
    chip("sp-s2.sp1", "mainbios", 0x0000000, 0x020000, 0x9036d879, "4f5ed7105b7128794654ce82b51723e16e389543"),
];

#[rustfmt::skip]
const SET_BANGBEAD: [RomEntry; 10] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("259-p1.p1", "maincpu", 0x0100000, 0x200000, 0x88a37f8b, "566db84850fad5e8fe822e8bba910a33e083b550"),
    chip("259-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x85668ee9, "7d3f51710cf90c097cd3faaeeef10ceb85cbb3e8"),
    chip("259-v1.v1", "adpcma", 0x0000000, 0x400000, 0x088eb8ab, "608306e35501dd7d382d9f96b28e7550aa896a03"),
    chip("259-v2.v2", "adpcma", 0x0400000, 0x100000, 0x97528fe9, "8f5eddbb3a9a225492479d1a44801f3916c8e791"),
    chip("259-c1.c1", "sprites", 0x0000000, 0x800000, 0x1f537f74, "b8ef691e92191c20a5ed4f20a75cca3c7383bca6"),
    chip("259-c2.c2", "sprites", 0x0000001, 0x800000, 0x0efd98ff, "d350315d3c7f26d638458e5ccf2126069a4c7a5b"),
];

#[rustfmt::skip]
const SET_CT2K3SA: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("5003-p1sa.bin", "maincpu", 0x0000000, 0x100000, 0x013a509d, "c61c9b777e6e062b5f4ad87cdb78e9ca05e9bfb9"),
    chip("5003-p2.bin", "maincpu", 0x0100000, 0x400000, 0xadc1c22b, "271e0629989257a0d21d280c05df53df259414b1"),
    chip("5003-s1sa.bin", "fixed", 0x0000000, 0x020000, 0x4e1f7eae, "3302ad290804272447ccd2e8edd3ce968f043db1"),
    chip("5003-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x1a8c274b, "5f6f9c533f4a296a18c741ce59a69cf6f5c836b9"),
    chip("262-v1-08-e0.v1", "adpcma", 0x0000000, 0x400000, 0x83d49ecf, "2f2c116e45397652e77fcf5d951fa5f71b639572"),
    chip("262-v2-08-e0.v2", "adpcma", 0x0400000, 0x400000, 0x003f1843, "bdd58837ad542548bd4053c262f558af88e3b989"),
    chip("262-v3-08-e0.v3", "adpcma", 0x0800000, 0x400000, 0x2ae38dbe, "4e82b7dd3b899d61907620517a5a27bdaba0725d"),
    chip("262-v4-08-e0.v4", "adpcma", 0x0c00000, 0x400000, 0x26ec4dd9, "8bd68d95a2d913be41a51f51e48dbe3bff5924fb"),
    chip("5003-c1.bin", "sprites", 0x0000000, 0x800000, 0x68f54b67, "e2869709b11ea2846799fe431211c83e928e103e"),
    chip("5003-c2.bin", "sprites", 0x0000001, 0x800000, 0x2f8849d5, "7ef74981aa056f5acab4ddabffd3e98b4cb970be"),
    chip("5003-c3.bin", "sprites", 0x1000000, 0x800000, 0xac4aff71, "c983f642e68deaa40fee3e208f2dd55f3bacbdc1"),
    chip("5003-c4.bin", "sprites", 0x1000001, 0x800000, 0xafef5d66, "39fe785563fbea54bba88de60dcc62e2458bd74a"),
    chip("5003-c5.bin", "sprites", 0x2000000, 0x800000, 0xc7c1ae50, "f54f5be7513a5ce2f01ab107a2b26f6a9ee1f2a9"),
    chip("5003-c6.bin", "sprites", 0x2000001, 0x800000, 0x613197f9, "6d1fefa1be81b79e251e55a1352544c0298e4674"),
    chip("5003-c7.bin", "sprites", 0x3000000, 0x800000, 0x64ddfe0f, "361f3f4618009bf6419961266eb9ab5002bef53c"),
    chip("5003-c8.bin", "sprites", 0x3000001, 0x800000, 0x917a1439, "6f28d1d7c6edee1283f25e632c69204dbebe40af"),
];

#[rustfmt::skip]
const SET_CT2K3SP: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("5003-p1sp.bin", "maincpu", 0x0000000, 0x100000, 0xab5c4de0, "ca9a6bfd4c32d791ecabb34ccbf2cbf0e84f97d5"),
    chip("5003-p2.bin", "maincpu", 0x0100000, 0x400000, 0xadc1c22b, "271e0629989257a0d21d280c05df53df259414b1"),
    chip("5003-s1sp.bin", "fixed", 0x0000000, 0x040000, 0x6c355ab4, "71ac2bcd3dbda8402baecc56dabc2297b148a900"),
    chip("5003-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x1a8c274b, "5f6f9c533f4a296a18c741ce59a69cf6f5c836b9"),
    chip("262-v1-08-e0.v1", "adpcma", 0x0000000, 0x400000, 0x83d49ecf, "2f2c116e45397652e77fcf5d951fa5f71b639572"),
    chip("262-v2-08-e0.v2", "adpcma", 0x0400000, 0x400000, 0x003f1843, "bdd58837ad542548bd4053c262f558af88e3b989"),
    chip("262-v3-08-e0.v3", "adpcma", 0x0800000, 0x400000, 0x2ae38dbe, "4e82b7dd3b899d61907620517a5a27bdaba0725d"),
    chip("262-v4-08-e0.v4", "adpcma", 0x0c00000, 0x400000, 0x26ec4dd9, "8bd68d95a2d913be41a51f51e48dbe3bff5924fb"),
    chip("5003-c1.bin", "sprites", 0x0000000, 0x800000, 0x68f54b67, "e2869709b11ea2846799fe431211c83e928e103e"),
    chip("5003-c2.bin", "sprites", 0x0000001, 0x800000, 0x2f8849d5, "7ef74981aa056f5acab4ddabffd3e98b4cb970be"),
    chip("5003-c3.bin", "sprites", 0x1000000, 0x800000, 0xac4aff71, "c983f642e68deaa40fee3e208f2dd55f3bacbdc1"),
    chip("5003-c4.bin", "sprites", 0x1000001, 0x800000, 0xafef5d66, "39fe785563fbea54bba88de60dcc62e2458bd74a"),
    chip("5003-c5.bin", "sprites", 0x2000000, 0x800000, 0xc7c1ae50, "f54f5be7513a5ce2f01ab107a2b26f6a9ee1f2a9"),
    chip("5003-c6.bin", "sprites", 0x2000001, 0x800000, 0x613197f9, "6d1fefa1be81b79e251e55a1352544c0298e4674"),
    chip("5003-c7.bin", "sprites", 0x3000000, 0x800000, 0x64ddfe0f, "361f3f4618009bf6419961266eb9ab5002bef53c"),
    chip("5003-c8.bin", "sprites", 0x3000001, 0x800000, 0x917a1439, "6f28d1d7c6edee1283f25e632c69204dbebe40af"),
];

#[rustfmt::skip]
const SET_CTHD2003: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("5003-p1.bin", "maincpu", 0x0000000, 0x100000, 0xbb7602c1, "abf329a40f34c88f7325b255e3bc090db1edaca4"),
    chip("5003-p2.bin", "maincpu", 0x0100000, 0x400000, 0xadc1c22b, "271e0629989257a0d21d280c05df53df259414b1"),
    chip("5003-s1.bin", "fixed", 0x0000000, 0x020000, 0x5ba29aab, "e7ea67268a10243693bff722e6fd2276ca540acf"),
    chip("5003-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x1a8c274b, "5f6f9c533f4a296a18c741ce59a69cf6f5c836b9"),
    chip("262-v1-08-e0.v1", "adpcma", 0x0000000, 0x400000, 0x83d49ecf, "2f2c116e45397652e77fcf5d951fa5f71b639572"),
    chip("262-v2-08-e0.v2", "adpcma", 0x0400000, 0x400000, 0x003f1843, "bdd58837ad542548bd4053c262f558af88e3b989"),
    chip("262-v3-08-e0.v3", "adpcma", 0x0800000, 0x400000, 0x2ae38dbe, "4e82b7dd3b899d61907620517a5a27bdaba0725d"),
    chip("262-v4-08-e0.v4", "adpcma", 0x0c00000, 0x400000, 0x26ec4dd9, "8bd68d95a2d913be41a51f51e48dbe3bff5924fb"),
    chip("5003-c1.bin", "sprites", 0x0000000, 0x800000, 0x68f54b67, "e2869709b11ea2846799fe431211c83e928e103e"),
    chip("5003-c2.bin", "sprites", 0x0000001, 0x800000, 0x2f8849d5, "7ef74981aa056f5acab4ddabffd3e98b4cb970be"),
    chip("5003-c3.bin", "sprites", 0x1000000, 0x800000, 0xac4aff71, "c983f642e68deaa40fee3e208f2dd55f3bacbdc1"),
    chip("5003-c4.bin", "sprites", 0x1000001, 0x800000, 0xafef5d66, "39fe785563fbea54bba88de60dcc62e2458bd74a"),
    chip("5003-c5.bin", "sprites", 0x2000000, 0x800000, 0xc7c1ae50, "f54f5be7513a5ce2f01ab107a2b26f6a9ee1f2a9"),
    chip("5003-c6.bin", "sprites", 0x2000001, 0x800000, 0x613197f9, "6d1fefa1be81b79e251e55a1352544c0298e4674"),
    chip("5003-c7.bin", "sprites", 0x3000000, 0x800000, 0x64ddfe0f, "361f3f4618009bf6419961266eb9ab5002bef53c"),
    chip("5003-c8.bin", "sprites", 0x3000001, 0x800000, 0x917a1439, "6f28d1d7c6edee1283f25e632c69204dbebe40af"),
];

#[rustfmt::skip]
const SET_FATFURY2: [RomEntry; 13] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("047-p1.p1", "maincpu", 0x0000000, 0x100000, 0xecfdbb69, "59e2f137c6eaf043df4ddae865a9159a10265c60"),
    chip("047-s1.s1", "fixed", 0x0000000, 0x020000, 0xd7dbbf39, "29253e596f475ebd41a6e3bb53952e3a0ccd2eed"),
    chip("047-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x820b0ba7, "5708248d89446e49184eaadb52f7c61b2b6c13c5"),
    chip("047-v1.v1", "adpcma", 0x0000000, 0x200000, 0xd9d00784, "f6a91eada8c23aa4518c4b82eeebca69f79d845c"),
    chip("047-v2.v2", "adpcma", 0x0200000, 0x200000, 0x2c9a4b33, "d4a1c0951c02c8919b3ec32ed96933634ff9e54c"),
    chip("047-c1.c1", "sprites", 0x0000000, 0x200000, 0xf72a939e, "67fc398ec28061adca0d3be82bbe7297015800da"),
    chip("047-c2.c2", "sprites", 0x0000001, 0x200000, 0x05119a0d, "c2f100b73eb04f65b6ba6089d49aceb51b470ec6"),
    chip("047-c3.c3", "sprites", 0x0200000, 0x200000, 0x01e00738, "79654f24d777dd5eb68bafc3b8cb9db71d5822e2"),
    chip("047-c4.c4", "sprites", 0x0200001, 0x200000, 0x9fe27432, "89d22d77ba8bc6d1f6c974195c34ad61b9010de7"),
];

#[rustfmt::skip]
const SET_GANRYU: [RomEntry; 9] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("252-p1.p1", "maincpu", 0x0100000, 0x200000, 0x4b8ac4fb, "93d90271bff281862b03beba3809cf95a47a1e44"),
    chip("252-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x30cc4099, "46453b7aac41855a92724a785372f8daf931d8d4"),
    chip("252-v1.v1", "adpcma", 0x0000000, 0x400000, 0xe5946733, "d5904a50465af03d6ff33399a98f3259721ca0b2"),
    chip("252-c1.c1", "sprites", 0x0000000, 0x800000, 0x50ee7882, "ace0f95407c246d0456341cf2ad8a7668b81df8a"),
    chip("252-c2.c2", "sprites", 0x0000001, 0x800000, 0x62585474, "b35461598087aa82886af0030c61b26cc064af5f"),
];

#[rustfmt::skip]
const SET_GAROU: [RomEntry; 22] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("kf.neo-sma", "maincpu", 0x00c0000, 0x040000, 0x98bc93dc, "01fe3d18b50f770e131e8d8eeff4c630ba8c9551"),
    chip("253-ep1.p1", "maincpu", 0x0100000, 0x200000, 0xea3171a4, "bbda40f652baa0dc5fc6a006c001a1bdb0df43f6"),
    chip("253-ep2.p2", "maincpu", 0x0300000, 0x200000, 0x382f704b, "0ace9c84a8b8a0524fd9a503e7d872de1bf1bd52"),
    chip("253-ep3.p3", "maincpu", 0x0500000, 0x200000, 0xe395bfdd, "6b50f5ac15bf66b7e4e9bff57594fd3d7530c831"),
    chip("253-ep4.p4", "maincpu", 0x0700000, 0x200000, 0xda92c08e, "5556f983ebcebc33160e90a6a6cf589d54c8cedc"),
    chip("253-m1.m1", "audiocpu", 0x0000000, 0x040000, 0x36a806be, "90fb44dc0c3fb57946a0f35716056abb84a0f191"),
    chip("253-v1.v1", "adpcma", 0x0000000, 0x400000, 0x263e388c, "11f05feee170370c4bfc5053af79246a6e3de5dc"),
    chip("253-v2.v2", "adpcma", 0x0400000, 0x400000, 0x2c6bc7be, "c9c61054ce1a47bf1bf77a31117726b499df24a4"),
    chip("253-v3.v3", "adpcma", 0x0800000, 0x400000, 0x0425b27d, "986863c98fc3445487242dcf2ea75b075e7f33ee"),
    chip("253-v4.v4", "adpcma", 0x0c00000, 0x400000, 0xa54be8a9, "d7123e79b43e8adfaa5ecadbfcbeb6be890ec311"),
    chip("253-c1.c1", "sprites", 0x0000000, 0x800000, 0x0603e046, "5ef4557ce90ba65d36129de97be1fdc049c4a3d0"),
    chip("253-c2.c2", "sprites", 0x0000001, 0x800000, 0x0917d2a4, "d4ed3a13ae22f880fb399671c1752f1a0283f316"),
    chip("253-c3.c3", "sprites", 0x1000000, 0x800000, 0x6737c92d, "678f0c9cc1267bd131546981b9989bfb7289d8ba"),
    chip("253-c4.c4", "sprites", 0x1000001, 0x800000, 0x5ba92ec6, "aae36b050a3a0321026a96eba06dd184c0e2acca"),
    chip("253-c5.c5", "sprites", 0x2000000, 0x800000, 0x3eab5557, "47c433015aa81a0b0a1d3ee51382c4948b80c023"),
    chip("253-c6.c6", "sprites", 0x2000001, 0x800000, 0x308d098b, "b052f1fa9fbc69606004c250e2505360eaa24949"),
    chip("253-c7.c7", "sprites", 0x3000000, 0x800000, 0xc0e995ae, "8675ca787d28246174c313167f82557f021366fc"),
    chip("253-c8.c8", "sprites", 0x3000001, 0x800000, 0x21a11303, "fd61221ad257c185ef5c1f9694bd6b840b591af3"),
];

#[rustfmt::skip]
const SET_GAROUBL: [RomEntry; 16] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("garou-p1.bin", "maincpu", 0x0000000, 0x100000, 0xfd446d59, "e37484673a935b2af76c84cd26977c751c0f8cff"),
    chip("garou-p2.bin", "maincpu", 0x0100000, 0x400000, 0x3fb10a84, "4e4a4f4cd7f0ad2520c938c64c8910e6f8805eaf"),
    chip("garou-s1.bin", "fixed", 0x0000000, 0x020000, 0xdf720e33, "58d05002d4851682bd626241fa7b70f78f6f3bc8"),
    chip("garou-m1.bin", "audiocpu", 0x0000000, 0x080000, 0x7c51d002, "01ffba6cbc8da07804f7b21d8c71c39d64a1a4e2"),
    chip("garou-v1.bin", "adpcma", 0x0000000, 0x400000, 0x98d736e4, "3edda9a1d45b0e38a85156d24fc8ff2f0011239b"),
    chip("garou-v2.bin", "adpcma", 0x0400000, 0x400000, 0xeb43c03f, "83c9c168b154e60a64f1033004b2d33e218bbb8b"),
    chip("garou-v3.bin", "adpcma", 0x0800000, 0x400000, 0x10a0f814, "e86def80d6fb2a38ebc9f3338d22f28c15ce85da"),
    chip("garou-v4.bin", "adpcma", 0x0c00000, 0x400000, 0x8918fdd3, "60ea2104a0f993341124728d8fde0e8e937c55ef"),
    chip("garou-c1.bin", "sprites", 0x0000000, 0x1000000, 0xe2ac83fa, "186f88a85d80efbb0371bd42cca152b6b59817fb"),
    chip("garou-c2.bin", "sprites", 0x0000001, 0x1000000, 0x7c344b24, "f8af62a917e0ce2bf8ae4f17736fdd84d55d0788"),
    chip("garou-c3.bin", "sprites", 0x2000000, 0x1000000, 0xd3aec5a6, "c1a584909a8a1519f676aa49351742b87c18276d"),
    chip("garou-c4.bin", "sprites", 0x2000001, 0x1000000, 0xe02a242d, "8a73826d14880303a7bea2a903e842c733178aca"),
];

#[rustfmt::skip]
const SET_GAROUH: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("ke.neo-sma", "maincpu", 0x00c0000, 0x040000, 0x96c72233, "29e19effd40fdf7e5144332396857f4ad0eff13e"),
    chip("253-p1.p1", "maincpu", 0x0100000, 0x400000, 0x18ae5d7e, "bdb58ec9137d8653979b47132f2d10e1cc6aaa24"),
    chip("253-p2.p2", "maincpu", 0x0500000, 0x400000, 0xafffa779, "ac017986f02277fbcd656b8c02492a3f4216a90e"),
    chip("253-m1.m1", "audiocpu", 0x0000000, 0x040000, 0x36a806be, "90fb44dc0c3fb57946a0f35716056abb84a0f191"),
    chip("253-v1.v1", "adpcma", 0x0000000, 0x400000, 0x263e388c, "11f05feee170370c4bfc5053af79246a6e3de5dc"),
    chip("253-v2.v2", "adpcma", 0x0400000, 0x400000, 0x2c6bc7be, "c9c61054ce1a47bf1bf77a31117726b499df24a4"),
    chip("253-v3.v3", "adpcma", 0x0800000, 0x400000, 0x0425b27d, "986863c98fc3445487242dcf2ea75b075e7f33ee"),
    chip("253-v4.v4", "adpcma", 0x0c00000, 0x400000, 0xa54be8a9, "d7123e79b43e8adfaa5ecadbfcbeb6be890ec311"),
    chip("253-c1.c1", "sprites", 0x0000000, 0x800000, 0x0603e046, "5ef4557ce90ba65d36129de97be1fdc049c4a3d0"),
    chip("253-c2.c2", "sprites", 0x0000001, 0x800000, 0x0917d2a4, "d4ed3a13ae22f880fb399671c1752f1a0283f316"),
    chip("253-c3.c3", "sprites", 0x1000000, 0x800000, 0x6737c92d, "678f0c9cc1267bd131546981b9989bfb7289d8ba"),
    chip("253-c4.c4", "sprites", 0x1000001, 0x800000, 0x5ba92ec6, "aae36b050a3a0321026a96eba06dd184c0e2acca"),
    chip("253-c5.c5", "sprites", 0x2000000, 0x800000, 0x3eab5557, "47c433015aa81a0b0a1d3ee51382c4948b80c023"),
    chip("253-c6.c6", "sprites", 0x2000001, 0x800000, 0x308d098b, "b052f1fa9fbc69606004c250e2505360eaa24949"),
    chip("253-c7.c7", "sprites", 0x3000000, 0x800000, 0xc0e995ae, "8675ca787d28246174c313167f82557f021366fc"),
    chip("253-c8.c8", "sprites", 0x3000001, 0x800000, 0x21a11303, "fd61221ad257c185ef5c1f9694bd6b840b591af3"),
];

#[rustfmt::skip]
const SET_GAROUHA: [RomEntry; 22] = {
    let mut inventory = SET_GAROU;
    inventory[4] = chip("neo-sma", "maincpu", 0x00c0000, 0x040000, 0x9aa450e6, "ba9c6fe10ef97255b004fcbf05065826d219a968");
    inventory
};

#[rustfmt::skip]
const SET_JOCKEYGP: [RomEntry; 9] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("008-epr.p1", "maincpu", 0x0000000, 0x100000, 0x2fb7f388, "e3c9b03944b4c10cf5081caaf9c8be1f08c06493"),
    chip("008-mg1.m1", "audiocrypt", 0x0000000, 0x080000, 0xd163c690, "1dfd04d20c5985037f07cd01000d0b04f3a8f4f4"),
    chip("008-v1.v1", "adpcma", 0x0000000, 0x200000, 0x443eadba, "3def3c22f0e276bc4c2fc7ff70ce473c08b0d2df"),
    chip("008-c1.c1", "sprites", 0x0000000, 0x800000, 0xa9acbf18, "d55122c70cbe78c2679598dc07863e1d1d1a31df"),
    chip("008-c2.c2", "sprites", 0x0000001, 0x800000, 0x6289eef9, "a2ede77bb2468a2e1486d74745a22a5451026039"),
];

#[rustfmt::skip]
const SET_JOCKEYGPA: [RomEntry; 9] = {
    let mut inventory = SET_JOCKEYGP;
    inventory[4] = chip("008-epr_a.p1", "maincpu", 0x0000000, 0x100000, 0xb8f35532, "b46c96677f1bfe324b678112e9c614a20c550d51");
    inventory
};

#[rustfmt::skip]
const SET_KF10THEP: [RomEntry; 27] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("5008-p1.bin", "maincpu", 0x0000000, 0x200000, 0xbf5469ba, "f05236d8fffab5836c0d27becdeeb80def32ee49"),
    chip("5008-p2.bin", "maincpu", 0x0200000, 0x400000, 0xa649ec38, "5c63ed5e5c848940f587c966da4908d04cf1293c"),
    chip("5008-p3.bin", "maincpu", 0x0600000, 0x200000, 0xe629e13c, "6ebe080ce01c51064cb2f4d89315ba98a45ae727"),
    chip("5008-s1.bin", "fixed", 0x0000000, 0x020000, 0x92410064, "1fb800b46341858207d3b6961a760289fbec7faa"),
    chip("5008-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x5a47d9ad, "0197737934653acc6c97221660d789e9914f3578"),
    chip("kf10-v1.bin", "adpcma", 0x0000000, 0x800000, 0x0fc9a58d, "9d79ef00e2c2abd9f29af5521c2fbe5798bf336f"),
    chip("kf10-v2.bin", "adpcma", 0x0800000, 0x800000, 0xb8c475a4, "10caf9c69927a223445d2c4b147864c02ce520a8"),
    chip("kf10-c1a.bin", "sprites", 0x0000000, 0x400000, 0x3bbc0364, "e8aa7ff82f151ce1db56f259377b64cceef85af0"),
    chip("kf10-c2a.bin", "sprites", 0x0000001, 0x400000, 0x91230075, "d9098e05a7ba6008661147b6bf8bc2f494b8b72b"),
    chip("kf10-c1b.bin", "sprites", 0x0800000, 0x400000, 0xb5abfc28, "eabf60992bb3485c95330065294071ec155bfe7c"),
    chip("kf10-c2b.bin", "sprites", 0x0800001, 0x400000, 0x6cc4c6e1, "be824a944e745ee18efdc45c81fd496a4d624b9c"),
    chip("kf10-c3a.bin", "sprites", 0x1000000, 0x400000, 0x5b3d4a16, "93ac1cd7739100f8c32732644f81f2a19837b131"),
    chip("kf10-c4a.bin", "sprites", 0x1000001, 0x400000, 0xc6f3419b, "340c17a73aeb7bf8a6209f8459e6f00000075b50"),
    chip("kf10-c3b.bin", "sprites", 0x1800000, 0x400000, 0x9d2bba19, "5ebbd0af3f83a60e33c8ccb743e3d5f5a96f1273"),
    chip("kf10-c4b.bin", "sprites", 0x1800001, 0x400000, 0x5a4050cb, "8fd2291f349efa1ed5cd37ad4e273b60fe831a77"),
    chip("kf10-c5a.bin", "sprites", 0x2000000, 0x400000, 0xa289d1e1, "50c7d7ebde6e118a01036cc3e40827fcd9f0d3fd"),
    chip("kf10-c6a.bin", "sprites", 0x2000001, 0x400000, 0xe6494b5d, "18e064b9867ae0b0794065f8dbefd486620419db"),
    chip("kf10-c5b.bin", "sprites", 0x2800000, 0x400000, 0x404fff02, "56d1b32c87ea4885e49264e8b21846e465a20e1f"),
    chip("kf10-c6b.bin", "sprites", 0x2800001, 0x400000, 0xf2ccfc9e, "69db7fac7023785ab94ea711a72dbc2826cfe1a3"),
    chip("kf10-c7a.bin", "sprites", 0x3000000, 0x400000, 0xbe79c5a8, "ded3c5eb3571647f50533eb682c2675372ace3fb"),
    chip("kf10-c8a.bin", "sprites", 0x3000001, 0x400000, 0xa5952ca4, "76dbb3cb45ce5a4beffa1ed29491204fc6617e42"),
    chip("5008-c7b.bin", "sprites", 0x3800000, 0x400000, 0x33604ef0, "57deec23c81d5d673ce5992cef1f2567f1a2148e"),
    chip("5008-c8b.bin", "sprites", 0x3800001, 0x400000, 0x51f6a8f8, "9ef1cdbdd125a2b430346c22b59f36902312905f"),
];

#[rustfmt::skip]
const SET_KF2K2MP: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("kf02m-p1.bin", "maincpu", 0x0000000, 0x400000, 0xff7c6ec0, "704c14d671dcb4cfed44d9f978a289cb7dd9d065"),
    chip("kf02m-p2.bin", "maincpu", 0x0400000, 0x400000, 0x91584716, "90da863037cf775957fa154cd42536e221df5740"),
    chip("kf02m-s1.bin", "fixed", 0x0000000, 0x020000, 0x348d6f2c, "586da8a936ebbb71af324339a4b60ec91dfa0990"),
    chip("265-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x85aaa632, "744fba4ca3bc3a5873838af886efb97a8a316104"),
    chip("265-v1.v1", "adpcma", 0x0000000, 0x800000, 0x15e8f3f5, "7c9e6426b9fa6db0158baa17a6485ffce057d889"),
    chip("265-v2.v2", "adpcma", 0x0800000, 0x800000, 0xda41d6f9, "a43021f1e58947dcbe3c8ca5283b20b649f0409d"),
    chip("265-c1.c1", "sprites", 0x0000000, 0x800000, 0x2b65a656, "9c46d8cf5b1ef322db442ac6a9b9406ab49206c5"),
    chip("265-c2.c2", "sprites", 0x0000001, 0x800000, 0xadf18983, "150cd4a5e51e9df88688469d2ea7675c2cf3658a"),
    chip("265-c3.c3", "sprites", 0x1000000, 0x800000, 0x875e9fd7, "28f52d56192d48bbc5dc3c97abf456bd34a58cbd"),
    chip("265-c4.c4", "sprites", 0x1000001, 0x800000, 0x2da13947, "f8d79ec2c236aa3d3648a4f715676899602122c1"),
    chip("265-c5.c5", "sprites", 0x2000000, 0x800000, 0x61bd165d, "b3424db84bc683d858fb635bc42728f9cdd89caf"),
    chip("265-c6.c6", "sprites", 0x2000001, 0x800000, 0x03fdd1eb, "6155c7e802062f4eafa27e414c4e73ee59b868bf"),
    chip("265-c7.c7", "sprites", 0x3000000, 0x800000, 0x1a2749d8, "af7d9ec1d576209826fa568f676bbff92f6d6ddd"),
    chip("265-c8.c8", "sprites", 0x3000001, 0x800000, 0xab0bb549, "d23afb60b7f831f7d4a98ad3c4a00ee19877a1ce"),
];

#[rustfmt::skip]
const SET_KF2K2MP2: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("k2k2m2p1.bin", "maincpu", 0x0000000, 0x200000, 0x1016806c, "a583b45e9c0d6f67b95c52e44444aabe88f68d97"),
    chip("k2k2m2p2.bin", "maincpu", 0x0200000, 0x400000, 0x432fdf53, "d7e542cd84d948162c60768e40ee4ed33d8e7913"),
    chip("k2k2m2s1.bin", "fixed", 0x0000000, 0x020000, 0x446e74c5, "efc2afb26578bad9eb21659c70eb0f827d6d1ef6"),
    chip("265-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x85aaa632, "744fba4ca3bc3a5873838af886efb97a8a316104"),
    chip("265-v1.v1", "adpcma", 0x0000000, 0x800000, 0x15e8f3f5, "7c9e6426b9fa6db0158baa17a6485ffce057d889"),
    chip("265-v2.v2", "adpcma", 0x0800000, 0x800000, 0xda41d6f9, "a43021f1e58947dcbe3c8ca5283b20b649f0409d"),
    chip("265-c1.c1", "sprites", 0x0000000, 0x800000, 0x2b65a656, "9c46d8cf5b1ef322db442ac6a9b9406ab49206c5"),
    chip("265-c2.c2", "sprites", 0x0000001, 0x800000, 0xadf18983, "150cd4a5e51e9df88688469d2ea7675c2cf3658a"),
    chip("265-c3.c3", "sprites", 0x1000000, 0x800000, 0x875e9fd7, "28f52d56192d48bbc5dc3c97abf456bd34a58cbd"),
    chip("265-c4.c4", "sprites", 0x1000001, 0x800000, 0x2da13947, "f8d79ec2c236aa3d3648a4f715676899602122c1"),
    chip("265-c5.c5", "sprites", 0x2000000, 0x800000, 0x61bd165d, "b3424db84bc683d858fb635bc42728f9cdd89caf"),
    chip("265-c6.c6", "sprites", 0x2000001, 0x800000, 0x03fdd1eb, "6155c7e802062f4eafa27e414c4e73ee59b868bf"),
    chip("265-c7.c7", "sprites", 0x3000000, 0x800000, 0x1a2749d8, "af7d9ec1d576209826fa568f676bbff92f6d6ddd"),
    chip("265-c8.c8", "sprites", 0x3000001, 0x800000, 0xab0bb549, "d23afb60b7f831f7d4a98ad3c4a00ee19877a1ce"),
];

#[rustfmt::skip]
const SET_KF2K2PLA: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("2k2-p1pa.bin", "maincpu", 0x0000000, 0x100000, 0x6a3a02f3, "c9973b64e9a87fa38dde233ee3e9a73ba085b013"),
    chip("265-p2.sp2", "maincpu", 0x0100000, 0x400000, 0x327266b8, "98f445cc0a94f8744d74bca71cb420277622b034"),
    chip("2k2-s1pa.bin", "fixed", 0x0000000, 0x020000, 0x1a3ed064, "9749bb55c750e6b65d651998c2649c5fb68db68e"),
    chip("265-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x85aaa632, "744fba4ca3bc3a5873838af886efb97a8a316104"),
    chip("265-v1.v1", "adpcma", 0x0000000, 0x800000, 0x15e8f3f5, "7c9e6426b9fa6db0158baa17a6485ffce057d889"),
    chip("265-v2.v2", "adpcma", 0x0800000, 0x800000, 0xda41d6f9, "a43021f1e58947dcbe3c8ca5283b20b649f0409d"),
    chip("265-c1.c1", "sprites", 0x0000000, 0x800000, 0x2b65a656, "9c46d8cf5b1ef322db442ac6a9b9406ab49206c5"),
    chip("265-c2.c2", "sprites", 0x0000001, 0x800000, 0xadf18983, "150cd4a5e51e9df88688469d2ea7675c2cf3658a"),
    chip("265-c3.c3", "sprites", 0x1000000, 0x800000, 0x875e9fd7, "28f52d56192d48bbc5dc3c97abf456bd34a58cbd"),
    chip("265-c4.c4", "sprites", 0x1000001, 0x800000, 0x2da13947, "f8d79ec2c236aa3d3648a4f715676899602122c1"),
    chip("265-c5.c5", "sprites", 0x2000000, 0x800000, 0x61bd165d, "b3424db84bc683d858fb635bc42728f9cdd89caf"),
    chip("265-c6.c6", "sprites", 0x2000001, 0x800000, 0x03fdd1eb, "6155c7e802062f4eafa27e414c4e73ee59b868bf"),
    chip("265-c7.c7", "sprites", 0x3000000, 0x800000, 0x1a2749d8, "af7d9ec1d576209826fa568f676bbff92f6d6ddd"),
    chip("265-c8.c8", "sprites", 0x3000001, 0x800000, 0xab0bb549, "d23afb60b7f831f7d4a98ad3c4a00ee19877a1ce"),
];

#[rustfmt::skip]
const SET_KF2K2PLS: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("2k2-p1p.bin", "maincpu", 0x0000000, 0x100000, 0x3ab03781, "86946c19f1c4d9ab5cde86688d698bf63118a39d"),
    chip("265-p2.sp2", "maincpu", 0x0100000, 0x400000, 0x327266b8, "98f445cc0a94f8744d74bca71cb420277622b034"),
    chip("2k2-s1p.bin", "fixed", 0x0000000, 0x020000, 0x595e0006, "ff086bdaa6f40e9ad963e1100a27f44618d684ed"),
    chip("265-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x85aaa632, "744fba4ca3bc3a5873838af886efb97a8a316104"),
    chip("265-v1.v1", "adpcma", 0x0000000, 0x800000, 0x15e8f3f5, "7c9e6426b9fa6db0158baa17a6485ffce057d889"),
    chip("265-v2.v2", "adpcma", 0x0800000, 0x800000, 0xda41d6f9, "a43021f1e58947dcbe3c8ca5283b20b649f0409d"),
    chip("265-c1.c1", "sprites", 0x0000000, 0x800000, 0x2b65a656, "9c46d8cf5b1ef322db442ac6a9b9406ab49206c5"),
    chip("265-c2.c2", "sprites", 0x0000001, 0x800000, 0xadf18983, "150cd4a5e51e9df88688469d2ea7675c2cf3658a"),
    chip("265-c3.c3", "sprites", 0x1000000, 0x800000, 0x875e9fd7, "28f52d56192d48bbc5dc3c97abf456bd34a58cbd"),
    chip("265-c4.c4", "sprites", 0x1000001, 0x800000, 0x2da13947, "f8d79ec2c236aa3d3648a4f715676899602122c1"),
    chip("265-c5.c5", "sprites", 0x2000000, 0x800000, 0x61bd165d, "b3424db84bc683d858fb635bc42728f9cdd89caf"),
    chip("265-c6.c6", "sprites", 0x2000001, 0x800000, 0x03fdd1eb, "6155c7e802062f4eafa27e414c4e73ee59b868bf"),
    chip("265-c7.c7", "sprites", 0x3000000, 0x800000, 0x1a2749d8, "af7d9ec1d576209826fa568f676bbff92f6d6ddd"),
    chip("265-c8.c8", "sprites", 0x3000001, 0x800000, 0xab0bb549, "d23afb60b7f831f7d4a98ad3c4a00ee19877a1ce"),
];

#[rustfmt::skip]
const SET_KF2K3BL: [RomEntry; 18] = {
    let mut inventory = SET_KOF2003;
    inventory[4] = chip("2k3-p1.bin", "maincpu", 0x0100000, 0x400000, 0x92ed6ee3, "5e7e21eb40dfcc453ba73808760d5ddedd49c58a");
    inventory[5] = chip("2k3-p2.bin", "maincpu", 0x0500000, 0x400000, 0x5d3d8bb3, "7f2341f14ca12ff5721eb038b3496228a1f34b60");
    inventory[6] = chip("2k3-s1.bin", "fixed", 0x0000000, 0x020000, 0x482c48a5, "27e2f5295a9a838e112be28dafc111893a388a16");
    inventory[7] = chip("2k3-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x3a4969ff, "2fc107a023a82053a8df63025829bcf12cee9610");
    inventory
};

#[rustfmt::skip]
const SET_KF2K3BLA: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("2k3-p1bl.bin", "maincpu", 0x0000000, 0x100000, 0x4ea414dd, "c242c9709c20a8cde3ad562adbe640a5dd5abcf1"),
    chip("2k3-p3bl.bin", "maincpu", 0x0100000, 0x400000, 0x370acbff, "e72544de1c5e2e4f7478fc003caba9e33a306c19"),
    chip("2k3-p2bl.bin", "maincpu", 0x0500000, 0x200000, 0x9c04fc52, "f41b53c79e4209373ec68276fa5941c91424bb15"),
    chip("2k3-s1.bin", "fixed", 0x0000000, 0x020000, 0x482c48a5, "27e2f5295a9a838e112be28dafc111893a388a16"),
    chip("2k3-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x3a4969ff, "2fc107a023a82053a8df63025829bcf12cee9610"),
    chip("271-v1c.v1", "adpcma", 0x0000000, 0x800000, 0xffa3f8c7, "7cf4a933973ca23b7f87c81151d8659e6ec4bd20"),
    chip("271-v2c.v2", "adpcma", 0x0800000, 0x800000, 0x5382c7d1, "1bf999705eda80ba1e7b0d6bdd010d9bfb18bd76"),
    chip("271-c1c.c1", "sprites", 0x0000000, 0x800000, 0xb1dc25d0, "50adc3c60d5b4b3abd10a49db2267306c6dbd772"),
    chip("271-c2c.c2", "sprites", 0x0000001, 0x800000, 0xd5362437, "66db36522dc09106388c707252df9fe1c88b4856"),
    chip("271-c3c.c3", "sprites", 0x1000000, 0x800000, 0x0a1fbeab, "9fe30d36ba98d00fda010832ff2f27783dd577c1"),
    chip("271-c4c.c4", "sprites", 0x1000001, 0x800000, 0x87b19a0c, "b72a8e7d9124ce859b5149bb4381ba481c161ea5"),
    chip("271-c5c.c5", "sprites", 0x2000000, 0x800000, 0x704ea371, "e75b80422f0d72eac826f8ffadf79efeccaab124"),
    chip("271-c6c.c6", "sprites", 0x2000001, 0x800000, 0x20a1164c, "c9843b37612a16fc95f6851793b1cfb5d49d811d"),
    chip("271-c7c.c7", "sprites", 0x3000000, 0x800000, 0x189aba7f, "7152195a57ad36b28290810fe87ed8c206262ba9"),
    chip("271-c8c.c8", "sprites", 0x3000001, 0x800000, 0x20ec4fdc, "deb5f7ec5a090e419b9d1a6a74877bee081198e2"),
];

#[rustfmt::skip]
const SET_KF2K3PL: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("2k3-p1pl.bin", "maincpu", 0x0000000, 0x100000, 0x07b84112, "0b085a928a39ff9c0745a58bfa4ce6106b5f474a"),
    chip("2k3-p3bl.bin", "maincpu", 0x0100000, 0x400000, 0x370acbff, "e72544de1c5e2e4f7478fc003caba9e33a306c19"),
    chip("2k3-p2bl.bin", "maincpu", 0x0500000, 0x200000, 0x9c04fc52, "f41b53c79e4209373ec68276fa5941c91424bb15"),
    chip("2k3-s1pl.bin", "fixed", 0x0000000, 0x020000, 0xad548a36, "7483dbe2d74a1bd1b4dc501e99e48a683416d08e"),
    chip("2k3-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x3a4969ff, "2fc107a023a82053a8df63025829bcf12cee9610"),
    chip("271-v1c.v1", "adpcma", 0x0000000, 0x800000, 0xffa3f8c7, "7cf4a933973ca23b7f87c81151d8659e6ec4bd20"),
    chip("271-v2c.v2", "adpcma", 0x0800000, 0x800000, 0x5382c7d1, "1bf999705eda80ba1e7b0d6bdd010d9bfb18bd76"),
    chip("271-c1c.c1", "sprites", 0x0000000, 0x800000, 0xb1dc25d0, "50adc3c60d5b4b3abd10a49db2267306c6dbd772"),
    chip("271-c2c.c2", "sprites", 0x0000001, 0x800000, 0xd5362437, "66db36522dc09106388c707252df9fe1c88b4856"),
    chip("271-c3c.c3", "sprites", 0x1000000, 0x800000, 0x0a1fbeab, "9fe30d36ba98d00fda010832ff2f27783dd577c1"),
    chip("271-c4c.c4", "sprites", 0x1000001, 0x800000, 0x87b19a0c, "b72a8e7d9124ce859b5149bb4381ba481c161ea5"),
    chip("271-c5c.c5", "sprites", 0x2000000, 0x800000, 0x704ea371, "e75b80422f0d72eac826f8ffadf79efeccaab124"),
    chip("271-c6c.c6", "sprites", 0x2000001, 0x800000, 0x20a1164c, "c9843b37612a16fc95f6851793b1cfb5d49d811d"),
    chip("271-c7c.c7", "sprites", 0x3000000, 0x800000, 0x189aba7f, "7152195a57ad36b28290810fe87ed8c206262ba9"),
    chip("271-c8c.c8", "sprites", 0x3000001, 0x800000, 0x20ec4fdc, "deb5f7ec5a090e419b9d1a6a74877bee081198e2"),
];

#[rustfmt::skip]
const SET_KF2K3UPL: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("2k3-p1up.bin", "maincpu", 0x0000000, 0x800000, 0x87294c01, "21420415a6b2ba1b43ecc1934270dc085d6bd7d9"),
    chip("2k3-s1up.bin", "fixed", 0x0000000, 0x020000, 0xe5708c0c, "5649446d3b0b1bd138b5a8b40b96a6d0f892f4d8"),
    chip("2k3-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x3a4969ff, "2fc107a023a82053a8df63025829bcf12cee9610"),
    chip("271-v1c.v1", "adpcma", 0x0000000, 0x800000, 0xffa3f8c7, "7cf4a933973ca23b7f87c81151d8659e6ec4bd20"),
    chip("271-v2c.v2", "adpcma", 0x0800000, 0x800000, 0x5382c7d1, "1bf999705eda80ba1e7b0d6bdd010d9bfb18bd76"),
    chip("271-c1c.c1", "sprites", 0x0000000, 0x800000, 0xb1dc25d0, "50adc3c60d5b4b3abd10a49db2267306c6dbd772"),
    chip("271-c2c.c2", "sprites", 0x0000001, 0x800000, 0xd5362437, "66db36522dc09106388c707252df9fe1c88b4856"),
    chip("271-c3c.c3", "sprites", 0x1000000, 0x800000, 0x0a1fbeab, "9fe30d36ba98d00fda010832ff2f27783dd577c1"),
    chip("271-c4c.c4", "sprites", 0x1000001, 0x800000, 0x87b19a0c, "b72a8e7d9124ce859b5149bb4381ba481c161ea5"),
    chip("271-c5c.c5", "sprites", 0x2000000, 0x800000, 0x704ea371, "e75b80422f0d72eac826f8ffadf79efeccaab124"),
    chip("271-c6c.c6", "sprites", 0x2000001, 0x800000, 0x20a1164c, "c9843b37612a16fc95f6851793b1cfb5d49d811d"),
    chip("271-c7c.c7", "sprites", 0x3000000, 0x800000, 0x189aba7f, "7152195a57ad36b28290810fe87ed8c206262ba9"),
    chip("271-c8c.c8", "sprites", 0x3000001, 0x800000, 0x20ec4fdc, "deb5f7ec5a090e419b9d1a6a74877bee081198e2"),
];

#[rustfmt::skip]
const SET_KF2K5UNI: [RomEntry; 26] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("5006-p2a.bin", "maincpu", 0x0000000, 0x400000, 0xced883a2, "f93db4d74ce0a73a3e9631966fee37be22470c89"),
    chip("5006-p1.bin", "maincpu", 0x0400000, 0x400000, 0x72c39c46, "4ba0657de20319c0bc30c7c3bba7d7331d0ce9a7"),
    chip("5006-s1.bin", "fixed", 0x0000000, 0x020000, 0x91f8c544, "9d16cafb9ca4bc54f31f7fd82b1be06ec8b11c79"),
    chip("5006-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x9050bfe7, "765bf3d954f775231b7ef2504bb844cd0b29e3f7"),
    chip("kf10-v1.bin", "adpcma", 0x0000000, 0x800000, 0x0fc9a58d, "9d79ef00e2c2abd9f29af5521c2fbe5798bf336f"),
    chip("kf10-v2.bin", "adpcma", 0x0800000, 0x800000, 0xb8c475a4, "10caf9c69927a223445d2c4b147864c02ce520a8"),
    chip("kf10-c1a.bin", "sprites", 0x0000000, 0x400000, 0x3bbc0364, "e8aa7ff82f151ce1db56f259377b64cceef85af0"),
    chip("kf10-c2a.bin", "sprites", 0x0000001, 0x400000, 0x91230075, "d9098e05a7ba6008661147b6bf8bc2f494b8b72b"),
    chip("kf10-c1b.bin", "sprites", 0x0800000, 0x400000, 0xb5abfc28, "eabf60992bb3485c95330065294071ec155bfe7c"),
    chip("kf10-c2b.bin", "sprites", 0x0800001, 0x400000, 0x6cc4c6e1, "be824a944e745ee18efdc45c81fd496a4d624b9c"),
    chip("kf10-c3a.bin", "sprites", 0x1000000, 0x400000, 0x5b3d4a16, "93ac1cd7739100f8c32732644f81f2a19837b131"),
    chip("kf10-c4a.bin", "sprites", 0x1000001, 0x400000, 0xc6f3419b, "340c17a73aeb7bf8a6209f8459e6f00000075b50"),
    chip("kf10-c3b.bin", "sprites", 0x1800000, 0x400000, 0x9d2bba19, "5ebbd0af3f83a60e33c8ccb743e3d5f5a96f1273"),
    chip("kf10-c4b.bin", "sprites", 0x1800001, 0x400000, 0x5a4050cb, "8fd2291f349efa1ed5cd37ad4e273b60fe831a77"),
    chip("kf10-c5a.bin", "sprites", 0x2000000, 0x400000, 0xa289d1e1, "50c7d7ebde6e118a01036cc3e40827fcd9f0d3fd"),
    chip("kf10-c6a.bin", "sprites", 0x2000001, 0x400000, 0xe6494b5d, "18e064b9867ae0b0794065f8dbefd486620419db"),
    chip("kf10-c5b.bin", "sprites", 0x2800000, 0x400000, 0x404fff02, "56d1b32c87ea4885e49264e8b21846e465a20e1f"),
    chip("kf10-c6b.bin", "sprites", 0x2800001, 0x400000, 0xf2ccfc9e, "69db7fac7023785ab94ea711a72dbc2826cfe1a3"),
    chip("kf10-c7a.bin", "sprites", 0x3000000, 0x400000, 0xbe79c5a8, "ded3c5eb3571647f50533eb682c2675372ace3fb"),
    chip("kf10-c8a.bin", "sprites", 0x3000001, 0x400000, 0xa5952ca4, "76dbb3cb45ce5a4beffa1ed29491204fc6617e42"),
    chip("kf10-c7b.bin", "sprites", 0x3800000, 0x400000, 0x3fdb3542, "7d2050752a2064cd6729f483a0da93808e2c6033"),
    chip("kf10-c8b.bin", "sprites", 0x3800001, 0x400000, 0x661b7a52, "0ae2ad2389134892f156337332b77adade3ddad1"),
];

#[rustfmt::skip]
const SET_KOF10TH: [RomEntry; 24] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("kf10-p1.bin", "maincpu", 0x0000000, 0x800000, 0xb1fd0c43, "5f842a8a27be2d957fd4140d6431ae47154997bb"),
    chip("kf10-m1.bin", "audiocpu", 0x0000000, 0x020000, 0xf6fab859, "0184aa1394b9f9946d610278b53b846020dd88dc"),
    chip("kf10-v1.bin", "adpcma", 0x0000000, 0x800000, 0x0fc9a58d, "9d79ef00e2c2abd9f29af5521c2fbe5798bf336f"),
    chip("kf10-v2.bin", "adpcma", 0x0800000, 0x800000, 0xb8c475a4, "10caf9c69927a223445d2c4b147864c02ce520a8"),
    chip("kf10-c1a.bin", "sprites", 0x0000000, 0x400000, 0x3bbc0364, "e8aa7ff82f151ce1db56f259377b64cceef85af0"),
    chip("kf10-c2a.bin", "sprites", 0x0000001, 0x400000, 0x91230075, "d9098e05a7ba6008661147b6bf8bc2f494b8b72b"),
    chip("kf10-c1b.bin", "sprites", 0x0800000, 0x400000, 0xb5abfc28, "eabf60992bb3485c95330065294071ec155bfe7c"),
    chip("kf10-c2b.bin", "sprites", 0x0800001, 0x400000, 0x6cc4c6e1, "be824a944e745ee18efdc45c81fd496a4d624b9c"),
    chip("kf10-c3a.bin", "sprites", 0x1000000, 0x400000, 0x5b3d4a16, "93ac1cd7739100f8c32732644f81f2a19837b131"),
    chip("kf10-c4a.bin", "sprites", 0x1000001, 0x400000, 0xc6f3419b, "340c17a73aeb7bf8a6209f8459e6f00000075b50"),
    chip("kf10-c3b.bin", "sprites", 0x1800000, 0x400000, 0x9d2bba19, "5ebbd0af3f83a60e33c8ccb743e3d5f5a96f1273"),
    chip("kf10-c4b.bin", "sprites", 0x1800001, 0x400000, 0x5a4050cb, "8fd2291f349efa1ed5cd37ad4e273b60fe831a77"),
    chip("kf10-c5a.bin", "sprites", 0x2000000, 0x400000, 0xa289d1e1, "50c7d7ebde6e118a01036cc3e40827fcd9f0d3fd"),
    chip("kf10-c6a.bin", "sprites", 0x2000001, 0x400000, 0xe6494b5d, "18e064b9867ae0b0794065f8dbefd486620419db"),
    chip("kf10-c5b.bin", "sprites", 0x2800000, 0x400000, 0x404fff02, "56d1b32c87ea4885e49264e8b21846e465a20e1f"),
    chip("kf10-c6b.bin", "sprites", 0x2800001, 0x400000, 0xf2ccfc9e, "69db7fac7023785ab94ea711a72dbc2826cfe1a3"),
    chip("kf10-c7a.bin", "sprites", 0x3000000, 0x400000, 0xbe79c5a8, "ded3c5eb3571647f50533eb682c2675372ace3fb"),
    chip("kf10-c8a.bin", "sprites", 0x3000001, 0x400000, 0xa5952ca4, "76dbb3cb45ce5a4beffa1ed29491204fc6617e42"),
    chip("kf10-c7b.bin", "sprites", 0x3800000, 0x400000, 0x3fdb3542, "7d2050752a2064cd6729f483a0da93808e2c6033"),
    chip("kf10-c8b.bin", "sprites", 0x3800001, 0x400000, 0x661b7a52, "0ae2ad2389134892f156337332b77adade3ddad1"),
];

#[rustfmt::skip]
const SET_KOF2000: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("neo-sma", "maincpu", 0x00c0000, 0x040000, 0x71c6e6bb, "1bd29ded4c6b29780db8e8b772c452189699ca89"),
    chip("257-p1.p1", "maincpu", 0x0100000, 0x400000, 0x60947b4c, "5faa0a7ac7734d6c8e276589bd12dd574264647d"),
    chip("257-p2.p2", "maincpu", 0x0500000, 0x400000, 0x1b7ec415, "f19fa44e9ee5b5a6eb4a051349d6bc4acc3bbbdb"),
    chip("257-m1.m1", "audiocrypt", 0x0000000, 0x040000, 0x4b749113, "2af2361146edd0ce3966614d90165a5c1afb8de4"),
    chip("257-v1.v1", "adpcma", 0x0000000, 0x400000, 0x17cde847, "4bcc0205b70dc6d9216b29025450c9c5b08cb65d"),
    chip("257-v2.v2", "adpcma", 0x0400000, 0x400000, 0x1afb20ff, "57dfd2de058139345ff2b744a225790baaecd5a2"),
    chip("257-v3.v3", "adpcma", 0x0800000, 0x400000, 0x4605036a, "51b228a0600d38a6ec37aec4822879ec3b0ee106"),
    chip("257-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x764bbd6b, "df23c09ca6cf7d0ae5e11ff16e30c159725106b3"),
    chip("257-c1.c1", "sprites", 0x0000000, 0x800000, 0xcef1cdfa, "6135080f3a6b4712b76cc217edcc58e72b55c2b9"),
    chip("257-c2.c2", "sprites", 0x0000001, 0x800000, 0xf7bf0003, "9f7b19a2100cf7d12867e742f440dd5277b4f895"),
    chip("257-c3.c3", "sprites", 0x1000000, 0x800000, 0x101e6560, "8073ae1139e215d1167f8d32c14079a46ce3ee1c"),
    chip("257-c4.c4", "sprites", 0x1000001, 0x800000, 0xbd2fc1b1, "da0006761923ad49b404a08d7a151193ee307a69"),
    chip("257-c5.c5", "sprites", 0x2000000, 0x800000, 0x89775412, "b221b30224bc4239f1b3c2d2fd1cd4fa84e3523c"),
    chip("257-c6.c6", "sprites", 0x2000001, 0x800000, 0xfa7200d5, "6f2b0d38af34e280d56a58955400e5c679906871"),
    chip("257-c7.c7", "sprites", 0x3000000, 0x800000, 0x7da11fe4, "065336cf166807acb6c8569d59d3bf37a19b0a42"),
    chip("257-c8.c8", "sprites", 0x3000001, 0x800000, 0xb1afa60b, "b916184f5cfe4121752270f4f65abf35d8eb0519"),
];

#[rustfmt::skip]
const SET_KOF2000N: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("257-pg1.p1", "maincpu", 0x0000000, 0x100000, 0x5f809dbe, "2bc233dcff5622de86d01e3b74b840c7caf12982"),
    chip("257-pg2.sp2", "maincpu", 0x0100000, 0x400000, 0x693c2c5e, "dc9121b7369ef46596343cac055a00aec81704d4"),
    chip("257-m1.m1", "audiocrypt", 0x0000000, 0x040000, 0x4b749113, "2af2361146edd0ce3966614d90165a5c1afb8de4"),
    chip("257-v1.v1", "adpcma", 0x0000000, 0x400000, 0x17cde847, "4bcc0205b70dc6d9216b29025450c9c5b08cb65d"),
    chip("257-v2.v2", "adpcma", 0x0400000, 0x400000, 0x1afb20ff, "57dfd2de058139345ff2b744a225790baaecd5a2"),
    chip("257-v3.v3", "adpcma", 0x0800000, 0x400000, 0x4605036a, "51b228a0600d38a6ec37aec4822879ec3b0ee106"),
    chip("257-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x764bbd6b, "df23c09ca6cf7d0ae5e11ff16e30c159725106b3"),
    chip("257-c1.c1", "sprites", 0x0000000, 0x800000, 0xcef1cdfa, "6135080f3a6b4712b76cc217edcc58e72b55c2b9"),
    chip("257-c2.c2", "sprites", 0x0000001, 0x800000, 0xf7bf0003, "9f7b19a2100cf7d12867e742f440dd5277b4f895"),
    chip("257-c3.c3", "sprites", 0x1000000, 0x800000, 0x101e6560, "8073ae1139e215d1167f8d32c14079a46ce3ee1c"),
    chip("257-c4.c4", "sprites", 0x1000001, 0x800000, 0xbd2fc1b1, "da0006761923ad49b404a08d7a151193ee307a69"),
    chip("257-c5.c5", "sprites", 0x2000000, 0x800000, 0x89775412, "b221b30224bc4239f1b3c2d2fd1cd4fa84e3523c"),
    chip("257-c6.c6", "sprites", 0x2000001, 0x800000, 0xfa7200d5, "6f2b0d38af34e280d56a58955400e5c679906871"),
    chip("257-c7.c7", "sprites", 0x3000000, 0x800000, 0x7da11fe4, "065336cf166807acb6c8569d59d3bf37a19b0a42"),
    chip("257-c8.c8", "sprites", 0x3000001, 0x800000, 0xb1afa60b, "b916184f5cfe4121752270f4f65abf35d8eb0519"),
];

#[rustfmt::skip]
const SET_KOF2001: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("262-p1-08-e0.p1", "maincpu", 0x0000000, 0x100000, 0x9381750d, "dcfecd69e563ff52fe07d23c5372d0f748b07819"),
    chip("262-p2-08-e0.sp2", "maincpu", 0x0100000, 0x400000, 0x8e0d8329, "10dcc1baf0aaf1fc84c4d856bca6bcff85aed2bc"),
    chip("265-262-m1.m1", "audiocrypt", 0x0000000, 0x040000, 0xa7f8119f, "71805b39b8b09c32425cf39f9de59b2f755976c2"),
    chip("262-v1-08-e0.v1", "adpcma", 0x0000000, 0x400000, 0x83d49ecf, "2f2c116e45397652e77fcf5d951fa5f71b639572"),
    chip("262-v2-08-e0.v2", "adpcma", 0x0400000, 0x400000, 0x003f1843, "bdd58837ad542548bd4053c262f558af88e3b989"),
    chip("262-v3-08-e0.v3", "adpcma", 0x0800000, 0x400000, 0x2ae38dbe, "4e82b7dd3b899d61907620517a5a27bdaba0725d"),
    chip("262-v4-08-e0.v4", "adpcma", 0x0c00000, 0x400000, 0x26ec4dd9, "8bd68d95a2d913be41a51f51e48dbe3bff5924fb"),
    chip("262-c1-08-e0.c1", "sprites", 0x0000000, 0x800000, 0x99cc785a, "374f0674871d0196fa274aa6c5956d7b3848d5da"),
    chip("262-c2-08-e0.c2", "sprites", 0x0000001, 0x800000, 0x50368cbf, "5d9e206e98e0b0c7735b72ea46b45058fdec2352"),
    chip("262-c3-08-e0.c3", "sprites", 0x1000000, 0x800000, 0xfb14ff87, "445a8db2fc69eff54a252700f2d3a89244c58e75"),
    chip("262-c4-08-e0.c4", "sprites", 0x1000001, 0x800000, 0x4397faf8, "6752b394f6647502a649a3e62bd3442f936b733e"),
    chip("262-c5-08-e0.c5", "sprites", 0x2000000, 0x800000, 0x91f24be4, "88190c41f7d4a0f4b1982149fc9acfc640af498d"),
    chip("262-c6-08-e0.c6", "sprites", 0x2000001, 0x800000, 0xa31e4403, "5cd1a14703aa58810e2377dfb7353c61e9dc9c1f"),
    chip("262-c7-08-e0.c7", "sprites", 0x3000000, 0x800000, 0x54d9d1ec, "80c3a8ec39130dd5d3da561f287709da6b8abcf4"),
    chip("262-c8-08-e0.c8", "sprites", 0x3000001, 0x800000, 0x59289a6b, "ddfce7c85b2a144975db5bb14b4b51aaf881880e"),
];

#[rustfmt::skip]
const SET_KOF2001H: [RomEntry; 19] = {
    let mut inventory = SET_KOF2001;
    inventory[4] = chip("262-pg1.p1", "maincpu", 0x0000000, 0x100000, 0x2af7e741, "e41282d73ed6d521da056f1a16573bb61bfa3826");
    inventory[5] = chip("262-pg2.sp2", "maincpu", 0x0100000, 0x400000, 0x91eea062, "82bae42bbeedb9f3aa0c7c0b0a7a69be499cf98f");
    inventory
};

#[rustfmt::skip]
const SET_KOF2002: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("265-p1.p1", "maincpu", 0x0000000, 0x100000, 0x9ede7323, "ad9d45498777fda9fa58e75781f48e09aee705a6"),
    chip("265-p2.sp2", "maincpu", 0x0100000, 0x400000, 0x327266b8, "98f445cc0a94f8744d74bca71cb420277622b034"),
    chip("265-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x85aaa632, "744fba4ca3bc3a5873838af886efb97a8a316104"),
    chip("265-v1.v1", "adpcma", 0x0000000, 0x800000, 0x15e8f3f5, "7c9e6426b9fa6db0158baa17a6485ffce057d889"),
    chip("265-v2.v2", "adpcma", 0x0800000, 0x800000, 0xda41d6f9, "a43021f1e58947dcbe3c8ca5283b20b649f0409d"),
    chip("265-c1.c1", "sprites", 0x0000000, 0x800000, 0x2b65a656, "9c46d8cf5b1ef322db442ac6a9b9406ab49206c5"),
    chip("265-c2.c2", "sprites", 0x0000001, 0x800000, 0xadf18983, "150cd4a5e51e9df88688469d2ea7675c2cf3658a"),
    chip("265-c3.c3", "sprites", 0x1000000, 0x800000, 0x875e9fd7, "28f52d56192d48bbc5dc3c97abf456bd34a58cbd"),
    chip("265-c4.c4", "sprites", 0x1000001, 0x800000, 0x2da13947, "f8d79ec2c236aa3d3648a4f715676899602122c1"),
    chip("265-c5.c5", "sprites", 0x2000000, 0x800000, 0x61bd165d, "b3424db84bc683d858fb635bc42728f9cdd89caf"),
    chip("265-c6.c6", "sprites", 0x2000001, 0x800000, 0x03fdd1eb, "6155c7e802062f4eafa27e414c4e73ee59b868bf"),
    chip("265-c7.c7", "sprites", 0x3000000, 0x800000, 0x1a2749d8, "af7d9ec1d576209826fa568f676bbff92f6d6ddd"),
    chip("265-c8.c8", "sprites", 0x3000001, 0x800000, 0xab0bb549, "d23afb60b7f831f7d4a98ad3c4a00ee19877a1ce"),
];

#[rustfmt::skip]
const SET_KOF2002B: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("265-p1.p1", "maincpu", 0x0000000, 0x100000, 0x9ede7323, "ad9d45498777fda9fa58e75781f48e09aee705a6"),
    chip("2k2-p2.bin", "maincpu", 0x0100000, 0x400000, 0x6dbee4df, "9a9646c81b233b44213c624b898c19f83e9a07f8"),
    chip("2k2-s1.bin", "fixed", 0x0000000, 0x020000, 0x2255f5bf, "8a82b3e9717df30b580b9d0bac0b403f8102a002"),
    chip("265-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x85aaa632, "744fba4ca3bc3a5873838af886efb97a8a316104"),
    chip("265-v1.v1", "adpcma", 0x0000000, 0x800000, 0x15e8f3f5, "7c9e6426b9fa6db0158baa17a6485ffce057d889"),
    chip("265-v2.v2", "adpcma", 0x0800000, 0x800000, 0xda41d6f9, "a43021f1e58947dcbe3c8ca5283b20b649f0409d"),
    chip("2k2-c1.bin", "sprites", 0x0000000, 0x800000, 0xf25d3d66, "eb1da3e171c126d91e851ce141840709a2f62f8a"),
    chip("2k2-c2.bin", "sprites", 0x0000001, 0x800000, 0xe3e66f1d, "af93e9e134816353d6187a53959c6e418b83ad8d"),
    chip("2k2-c3.bin", "sprites", 0x1000000, 0x800000, 0x8732fa30, "81c482b375c04bcfbbc69e3e2a2e9ab567c9bb78"),
    chip("2k2-c4.bin", "sprites", 0x1000001, 0x800000, 0x0989fd40, "355d6b2c528319e41ce89952c5cf5bcc47cd6de0"),
    chip("2k2-c5.bin", "sprites", 0x2000000, 0x800000, 0x60635cd2, "0cf2c54e003edfcdbed64e0570e6b800e7ed3c1b"),
    chip("2k2-c6.bin", "sprites", 0x2000001, 0x800000, 0xbd736824, "d897fc8248ace145fef57d8aa393eaebc4a1ccc4"),
    chip("2k2-c7.bin", "sprites", 0x3000000, 0x800000, 0x2da8d8cf, "ab8aa88b8e1baba88e5fc01d0f3cb55503b6c81a"),
    chip("2k2-c8.bin", "sprites", 0x3000001, 0x800000, 0x2048404a, "d6d0f049ffc196334825328e0472b04e04bf6695"),
];

#[rustfmt::skip]
const SET_KOF2003: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("271-p1c.p1", "maincpu", 0x0000000, 0x400000, 0x530ecc14, "812cf7e9902af3f5e9e330b7c05c2171b139ad2b"),
    chip("271-p2c.p2", "maincpu", 0x0000002, 0x400000, 0xfd568da9, "46364906a1e81dc251117e91a1a7b43af1373ada"),
    chip("271-p3c.p3", "maincpu", 0x0800000, 0x100000, 0xaec5b4a9, "74087f785590eda5898ce146029818f86ced42b6"),
    chip("271-m1c.m1", "audiocrypt", 0x0000000, 0x080000, 0xf5515629, "7516bf1b0207a3c8d41dc30c478f8d8b1f71304b"),
    chip("271-v1c.v1", "adpcma", 0x0000000, 0x800000, 0xffa3f8c7, "7cf4a933973ca23b7f87c81151d8659e6ec4bd20"),
    chip("271-v2c.v2", "adpcma", 0x0800000, 0x800000, 0x5382c7d1, "1bf999705eda80ba1e7b0d6bdd010d9bfb18bd76"),
    chip("271-c1c.c1", "sprites", 0x0000000, 0x800000, 0xb1dc25d0, "50adc3c60d5b4b3abd10a49db2267306c6dbd772"),
    chip("271-c2c.c2", "sprites", 0x0000001, 0x800000, 0xd5362437, "66db36522dc09106388c707252df9fe1c88b4856"),
    chip("271-c3c.c3", "sprites", 0x1000000, 0x800000, 0x0a1fbeab, "9fe30d36ba98d00fda010832ff2f27783dd577c1"),
    chip("271-c4c.c4", "sprites", 0x1000001, 0x800000, 0x87b19a0c, "b72a8e7d9124ce859b5149bb4381ba481c161ea5"),
    chip("271-c5c.c5", "sprites", 0x2000000, 0x800000, 0x704ea371, "e75b80422f0d72eac826f8ffadf79efeccaab124"),
    chip("271-c6c.c6", "sprites", 0x2000001, 0x800000, 0x20a1164c, "c9843b37612a16fc95f6851793b1cfb5d49d811d"),
    chip("271-c7c.c7", "sprites", 0x3000000, 0x800000, 0x189aba7f, "7152195a57ad36b28290810fe87ed8c206262ba9"),
    chip("271-c8c.c8", "sprites", 0x3000001, 0x800000, 0x20ec4fdc, "deb5f7ec5a090e419b9d1a6a74877bee081198e2"),
];

#[rustfmt::skip]
const SET_KOF2003H: [RomEntry; 18] = {
    let mut inventory = SET_KOF2003;
    inventory[4] = chip("271-p1k.p1", "maincpu", 0x0000000, 0x400000, 0xd0d0ae3e, "538d054ac50c91694fbbfefcce548b063713e14e");
    inventory[5] = chip("271-p2k.p2", "maincpu", 0x0000002, 0x400000, 0xfb3f79d9, "f253d10e732d6e23ae82d74ac9269d21f69ddb4d");
    inventory[6] = chip("271-p3k.p3", "maincpu", 0x0800000, 0x100000, 0x232702ad, "6045046027dac1cbd4cbd14b5c1ece522bc6197f");
    inventory[7] = chip("271-m1k.m1", "audiocrypt", 0x0000000, 0x080000, 0x48d9affe, "68f01560b91bbada39001ce01bdeeed5c9bb29f2");
    inventory[10] = chip("271-c1k.c1", "sprites", 0x0000000, 0x800000, 0xefb9dd24, "1c6fe10fdbfc3306c3b7321c731f28ffdbfb15b8");
    inventory[11] = chip("271-c2k.c2", "sprites", 0x0000001, 0x800000, 0x3fb90447, "04d196de7c54c77bc75eba56d3060d46efc2d406");
    inventory[12] = chip("271-c3k.c3", "sprites", 0x1000000, 0x800000, 0x27950f28, "924f4de61c86b9efde6f1104b986886f1117055d");
    inventory[13] = chip("271-c4k.c4", "sprites", 0x1000001, 0x800000, 0x735177f8, "c95da1bc256995a7f44c9cc3312879ab6cbc15d6");
    inventory[14] = chip("271-c5k.c5", "sprites", 0x2000000, 0x800000, 0xa51b7c0f, "53dcf692b35b8d32abe5962ac799b8d641f04710");
    inventory[15] = chip("271-c6k.c6", "sprites", 0x2000001, 0x800000, 0xd5cae4e0, "248cd9eaac7a04d6b5d80c7534de90b057d566d7");
    inventory[16] = chip("271-c7k.c7", "sprites", 0x3000000, 0x800000, 0xe65ae2d0, "39744e10697d7ac539ecfcfa597e75597f321955");
    inventory[17] = chip("271-c8k.c8", "sprites", 0x3000001, 0x800000, 0x312f528c, "b4ad75f54f730ada6cb00112b74022250f055725");
    inventory
};

#[rustfmt::skip]
const SET_KOF2K4SE: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("k2k4s-p2.bin", "maincpu", 0x0000000, 0x080000, 0x21a84084, "973e8a0bffa0e1f055803f663f81a8e03701802d"),
    chip("k2k4s-p3.bin", "maincpu", 0x0080000, 0x080000, 0xfebb484e, "4b1838795b84f22d578ad043641df0a7bf7d9774"),
    chip("k2k4s-p1.bin", "maincpu", 0x0100000, 0x400000, 0xe6c50566, "cc6a3489a3bfeb4dcc65b6ddae0030f7e66fbabe"),
    chip("k2k4s-s1.bin", "fixed", 0x0000000, 0x020000, 0xa3c9b2d8, "1472d2cbd7bb73e84824ecf773924007e6117e77"),
    chip("k2k4s-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x5a47d9ad, "0197737934653acc6c97221660d789e9914f3578"),
    chip("k2k4s-v2.bin", "adpcma", 0x0000000, 0x800000, 0xe4ddfb3f, "eb8220ab01c16cf9244b7f3f9912bec0db561b85"),
    chip("k2k4s-v1.bin", "adpcma", 0x0800000, 0x800000, 0xb887d287, "f593a5722df6f6fac023d189a739a117e976bb2f"),
    chip("k2k4s-c4.bin", "sprites", 0x0000000, 0x800000, 0x7a050288, "55a20c5b01e11a859f096af3f8e09986025d288f"),
    chip("k2k4s-c8.bin", "sprites", 0x0000001, 0x800000, 0xe924afcf, "651e974f7339d2cdcfa58c5398013197a0525b77"),
    chip("k2k4s-c3.bin", "sprites", 0x1000000, 0x800000, 0x959fad0b, "63ab83ddc5f688dc8165a7ff8d262df3fcd942a2"),
    chip("k2k4s-c7.bin", "sprites", 0x1000001, 0x800000, 0xefe6a468, "2a414285e48aa948b5b0d4a9333bab083b5fb853"),
    chip("k2k4s-c2.bin", "sprites", 0x2000000, 0x800000, 0x74bba7c6, "e01adc7a4633bc0951b9b4f09abc07d728e9a2d9"),
    chip("k2k4s-c6.bin", "sprites", 0x2000001, 0x800000, 0xe20d2216, "5d28eea7b581e780b78f391a8179f1678ee0d9a5"),
    chip("k2k4s-c1.bin", "sprites", 0x3000000, 0x800000, 0xfa705b2b, "f314c66876589601806352484dd8e45bc41be692"),
    chip("k2k4s-c5.bin", "sprites", 0x3000001, 0x800000, 0x2c912ff9, "b624a625ea3e221808b7ea43fb0b1a51d8c1853e"),
];

#[rustfmt::skip]
const SET_KOF97ORO: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("orochi-p1.bin", "maincpu", 0x0000000, 0x100000, 0x6dcb2946, "3ccb3fdf3d32a75c7fcfefff5db1f3c75054731f"),
    chip("orochi-p21.bin", "maincpu", 0x0200000, 0x200000, 0x6e1c4d8c, "f514638a599a8a582c5f4df72f6a957bab776b7e"),
    chip("orochi-p29.bin", "maincpu", 0x0400000, 0x200000, 0x4c7c0221, "fdd05927743cb12210b74768155bb3f59bff01b5"),
    chip("orochi-s1.bin", "fixed", 0x0000000, 0x020000, 0x4ee2149a, "180a1a90021031eac1a643b769d9cdeda56518f5"),
    chip("orochi-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x45348747, "ed77cbae2b208d1177a9f5f6e8cd57070e90b65b"),
    chip("orochi-v1.bin", "adpcma", 0x0000000, 0x400000, 0x22a2b5b5, "ebdbc977332e6d93e266755000b43857e0082965"),
    chip("orochi-v2.bin", "adpcma", 0x0400000, 0x400000, 0x2304e744, "98d283e2bcc9291a53f52afd35ef76dfb0828432"),
    chip("orochi-v3.bin", "adpcma", 0x0800000, 0x400000, 0x759eb954, "54e77c4e9e6b89458e59824e478ddc33a9c72655"),
    // MAME marks orochi-c1.bin and orochi-c2.bin as BAD_DUMP.
    chip("orochi-c1.bin", "sprites", 0x0000000, 0x1000000, 0xf13e841c, "e24b3fb5f7e1c1f4752cad382c264f5f93e737a0"),
    chip("orochi-c2.bin", "sprites", 0x0000001, 0x1000000, 0x2db1f6d3, "13d957c04bd69f0db140e4633c39db4a9e44eab8"),
    chip("orochi-c51.bin", "sprites", 0x2000000, 0x200000, 0xa90340cb, "97eaa89f0e860e2c591ca3a995fd910d8116347d"),
    chip("orochi-c61.bin", "sprites", 0x2000001, 0x200000, 0x188e351a, "ab724250bc07ace0873fc825b798ace934260988"),
    chip("orochi-c52.bin", "sprites", 0x2400000, 0x200000, 0xd4eec50a, "0930cce5346fbbd5c1524f9148d0577cbe634420"),
    chip("orochi-c62.bin", "sprites", 0x2400001, 0x200000, 0x031b1ad5, "d47b3452953b553348be0a55473b863ce2872f6e"),
];

#[rustfmt::skip]
const SET_KOF98A: [RomEntry; 21] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("242-p1.p1", "maincpu", 0x0000000, 0x200000, 0x8893df89, "0452828785110601c65f667209fc2d2926cd3751"),
    chip("242-ep1.ep1", "maincpu", 0x0200000, 0x200000, 0x3f74a000, "e887e0ac232683bd28703e08c4055fd0ea36402c"),
    chip("242-ep2.ep2", "maincpu", 0x0400000, 0x200000, 0x6e474841, "0ce401277f9c53435ea00b930efe361c8d25a7d9"),
    chip("242-s1.s1", "fixed", 0x0000000, 0x020000, 0x7f7b4805, "80ee6e5d0ece9c34ebca54b043a7cb33f9ff6b92"),
    chip("242-m1.m1", "audiocpu", 0x0000000, 0x040000, 0x4ef7016b, "4182235e963bd70d398a79abeb54ab4d62887c48"),
    chip("242-v1.v1", "adpcma", 0x0000000, 0x400000, 0xb9ea8051, "49606f64eb249263b3341b4f50cc1763c390b2af"),
    chip("242-v2.v2", "adpcma", 0x0400000, 0x400000, 0xcc11106e, "d3108bc05c9bf041d4236b2fa0c66b013aa8db1b"),
    chip("242-v3.v3", "adpcma", 0x0800000, 0x400000, 0x044ea4e1, "062a2f2e52098d73bc31c9ad66f5db8080395ce8"),
    chip("242-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x7985ea30, "54ed5f0324de6164ea81943ebccb3e8d298368ec"),
    chip("242-c1.c1", "sprites", 0x0000000, 0x800000, 0xe564ecd6, "78f22787a204f26bae9b2b1c945ddbc27143352f"),
    chip("242-c2.c2", "sprites", 0x0000001, 0x800000, 0xbd959b60, "2c97c59e77c9a3fe7d664e741d37944f3d56c10b"),
    chip("242-c3.c3", "sprites", 0x1000000, 0x800000, 0x22127b4f, "bd0d00f889d9da7c6ac48f287d9ed8c605ae22cf"),
    chip("242-c4.c4", "sprites", 0x1000001, 0x800000, 0x0b4fa044, "fa13c3764fae6b035a626601bc43629f1ebaaffd"),
    chip("242-c5.c5", "sprites", 0x2000000, 0x800000, 0x9d10bed3, "4d44addc7c808649bfb03ec45fb9529da413adff"),
    chip("242-c6.c6", "sprites", 0x2000001, 0x800000, 0xda07b6a2, "9c3f0da7cde1ffa8feca89efc88f07096e502acf"),
    chip("242-c7.c7", "sprites", 0x3000000, 0x800000, 0xf6d7a38a, "dd295d974dd4a7e5cb26a3ef3febcd03f28d522b"),
    chip("242-c8.c8", "sprites", 0x3000001, 0x800000, 0xc823e045, "886fbf64bcb58bc4eabb1fc9262f6ac9901a0f28"),
];

#[rustfmt::skip]
const SET_KOF98K: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("242-p1.p1", "maincpu", 0x0000000, 0x200000, 0x8893df89, "0452828785110601c65f667209fc2d2926cd3751"),
    chip("242-p2.sp2", "maincpu", 0x0200000, 0x400000, 0x980aba4c, "5e735929ec6c3ca5b2efae3c7de47bcbb8ade2c5"),
    chip("242-s1.s1", "fixed", 0x0000000, 0x020000, 0x7f7b4805, "80ee6e5d0ece9c34ebca54b043a7cb33f9ff6b92"),
    chip("242-m1k.m1", "audiocpu", 0x0000000, 0x040000, 0xce12da0c, "e7c01dae2852d543d1a58d55735239f6a5aa05a5"),
    chip("242-v1.v1", "adpcma", 0x0000000, 0x400000, 0xb9ea8051, "49606f64eb249263b3341b4f50cc1763c390b2af"),
    chip("242-v2.v2", "adpcma", 0x0400000, 0x400000, 0xcc11106e, "d3108bc05c9bf041d4236b2fa0c66b013aa8db1b"),
    chip("242-v3.v3", "adpcma", 0x0800000, 0x400000, 0x044ea4e1, "062a2f2e52098d73bc31c9ad66f5db8080395ce8"),
    chip("242-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x7985ea30, "54ed5f0324de6164ea81943ebccb3e8d298368ec"),
    chip("242-c1.c1", "sprites", 0x0000000, 0x800000, 0xe564ecd6, "78f22787a204f26bae9b2b1c945ddbc27143352f"),
    chip("242-c2.c2", "sprites", 0x0000001, 0x800000, 0xbd959b60, "2c97c59e77c9a3fe7d664e741d37944f3d56c10b"),
    chip("242-c3.c3", "sprites", 0x1000000, 0x800000, 0x22127b4f, "bd0d00f889d9da7c6ac48f287d9ed8c605ae22cf"),
    chip("242-c4.c4", "sprites", 0x1000001, 0x800000, 0x0b4fa044, "fa13c3764fae6b035a626601bc43629f1ebaaffd"),
    chip("242-c5.c5", "sprites", 0x2000000, 0x800000, 0x9d10bed3, "4d44addc7c808649bfb03ec45fb9529da413adff"),
    chip("242-c6.c6", "sprites", 0x2000001, 0x800000, 0xda07b6a2, "9c3f0da7cde1ffa8feca89efc88f07096e502acf"),
    chip("242-c7.c7", "sprites", 0x3000000, 0x800000, 0xf6d7a38a, "dd295d974dd4a7e5cb26a3ef3febcd03f28d522b"),
    chip("242-c8.c8", "sprites", 0x3000001, 0x800000, 0xc823e045, "886fbf64bcb58bc4eabb1fc9262f6ac9901a0f28"),
];

#[rustfmt::skip]
const SET_KOF98KA: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("242-p1.p1", "maincpu", 0x0000000, 0x200000, 0x8893df89, "0452828785110601c65f667209fc2d2926cd3751"),
    chip("242-p2.sp2", "maincpu", 0x0200000, 0x400000, 0x980aba4c, "5e735929ec6c3ca5b2efae3c7de47bcbb8ade2c5"),
    chip("242-s1.s1", "fixed", 0x0000000, 0x020000, 0x7f7b4805, "80ee6e5d0ece9c34ebca54b043a7cb33f9ff6b92"),
    chip("242-mg1k.m1", "audiocpu", 0x0000000, 0x040000, 0xce9fb07c, "631d995f1291dd803fb069f3b25e7b9ed30d8649"),
    chip("242-v1.v1", "adpcma", 0x0000000, 0x400000, 0xb9ea8051, "49606f64eb249263b3341b4f50cc1763c390b2af"),
    chip("242-v2.v2", "adpcma", 0x0400000, 0x400000, 0xcc11106e, "d3108bc05c9bf041d4236b2fa0c66b013aa8db1b"),
    chip("242-v3.v3", "adpcma", 0x0800000, 0x400000, 0x044ea4e1, "062a2f2e52098d73bc31c9ad66f5db8080395ce8"),
    chip("242-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x7985ea30, "54ed5f0324de6164ea81943ebccb3e8d298368ec"),
    chip("242-c1.c1", "sprites", 0x0000000, 0x800000, 0xe564ecd6, "78f22787a204f26bae9b2b1c945ddbc27143352f"),
    chip("242-c2.c2", "sprites", 0x0000001, 0x800000, 0xbd959b60, "2c97c59e77c9a3fe7d664e741d37944f3d56c10b"),
    chip("242-c3.c3", "sprites", 0x1000000, 0x800000, 0x22127b4f, "bd0d00f889d9da7c6ac48f287d9ed8c605ae22cf"),
    chip("242-c4.c4", "sprites", 0x1000001, 0x800000, 0x0b4fa044, "fa13c3764fae6b035a626601bc43629f1ebaaffd"),
    chip("242-c5.c5", "sprites", 0x2000000, 0x800000, 0x9d10bed3, "4d44addc7c808649bfb03ec45fb9529da413adff"),
    chip("242-c6.c6", "sprites", 0x2000001, 0x800000, 0xda07b6a2, "9c3f0da7cde1ffa8feca89efc88f07096e502acf"),
    chip("242-c7.c7", "sprites", 0x3000000, 0x800000, 0xf6d7a38a, "dd295d974dd4a7e5cb26a3ef3febcd03f28d522b"),
    chip("242-c8.c8", "sprites", 0x3000001, 0x800000, 0xc823e045, "886fbf64bcb58bc4eabb1fc9262f6ac9901a0f28"),
];

#[rustfmt::skip]
const SET_KOF99: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("ka.neo-sma", "maincpu", 0x00c0000, 0x040000, 0x7766d09e, "4e0a49d1ad669a62676cb30f527c6590cde80194"),
    chip("251-p1.p1", "maincpu", 0x0100000, 0x400000, 0x006e4532, "47791ab4044ad55988b1d3412d95b65b91a163c8"),
    chip("251-p2.p2", "maincpu", 0x0500000, 0x400000, 0x90175f15, "aa9e75810438a8b45808a8bf32cb04d91b5c0b3a"),
    chip("251-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x5e74539c, "6f49a9343cbd026b2c6720ff3fa2e5b1f85e80da"),
    chip("251-v1.v1", "adpcma", 0x0000000, 0x400000, 0xef2eecc8, "8ed13b9db92dba3124bc5ba66e3e275885ece24a"),
    chip("251-v2.v2", "adpcma", 0x0400000, 0x400000, 0x73e211ca, "0e60fa64cab6255d9721e2b4bc22e3de64c874c5"),
    chip("251-v3.v3", "adpcma", 0x0800000, 0x400000, 0x821901da, "c6d4975bfaa19a62ed59126cadf2578c0a5c257f"),
    chip("251-v4.v4", "adpcma", 0x0c00000, 0x200000, 0xb49e6178, "dde6f76e958841e8c99b693e13ced9aa9ef316dc"),
    chip("251-c1.c1", "sprites", 0x0000000, 0x800000, 0x0f9e93fe, "c7d77f0833c6f526f632e4f2dce59e302f6b9a15"),
    chip("251-c2.c2", "sprites", 0x0000001, 0x800000, 0xe71e2ea3, "39c7a326fddbcca3b29c68cdc96aad4d62295c0f"),
    chip("251-c3.c3", "sprites", 0x1000000, 0x800000, 0x238755d2, "01125b5c7a28e350f091280b041954fd1ac7c98f"),
    chip("251-c4.c4", "sprites", 0x1000001, 0x800000, 0x438c8b22, "ffbc643f5b27dd00f2f95d4ef4c5f29ee814722b"),
    chip("251-c5.c5", "sprites", 0x2000000, 0x800000, 0x0b0abd0a, "d5ad324fe523bdc6f09209d236cc4932524a48f1"),
    chip("251-c6.c6", "sprites", 0x2000001, 0x800000, 0x65bbf281, "79ae174667a23dabcfe865b6cd6133c86098452e"),
    chip("251-c7.c7", "sprites", 0x3000000, 0x800000, 0xff65f62e, "7cd335fede05b56e15db90ce407c1183a78da4e9"),
    chip("251-c8.c8", "sprites", 0x3000001, 0x800000, 0x8d921c68, "42acf1d27d52a8e3b6262eb7df50693c0b135565"),
];

#[rustfmt::skip]
const SET_KOF99E: [RomEntry; 22] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("ka.neo-sma", "maincpu", 0x00c0000, 0x040000, 0x7766d09e, "4e0a49d1ad669a62676cb30f527c6590cde80194"),
    chip("251-ep1.p1", "maincpu", 0x0100000, 0x200000, 0x1e8d692d, "eea1aa8c0a17f089ac14831889c36535e559072c"),
    chip("251-ep2.p2", "maincpu", 0x0300000, 0x200000, 0xd6206e5a, "0e1100d03c40c6d5cfa899d009e319ae73fce6b8"),
    chip("251-ep3.p3", "maincpu", 0x0500000, 0x200000, 0xd58c3ef8, "f927d90d55b49944f448d6286e0cb913cc70ade1"),
    chip("251-ep4.p4", "maincpu", 0x0700000, 0x200000, 0x52de02ae, "f16924ff8eef92da7716236a6a055e22e090a02b"),
    chip("251-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x5e74539c, "6f49a9343cbd026b2c6720ff3fa2e5b1f85e80da"),
    chip("251-v1.v1", "adpcma", 0x0000000, 0x400000, 0xef2eecc8, "8ed13b9db92dba3124bc5ba66e3e275885ece24a"),
    chip("251-v2.v2", "adpcma", 0x0400000, 0x400000, 0x73e211ca, "0e60fa64cab6255d9721e2b4bc22e3de64c874c5"),
    chip("251-v3.v3", "adpcma", 0x0800000, 0x400000, 0x821901da, "c6d4975bfaa19a62ed59126cadf2578c0a5c257f"),
    chip("251-v4.v4", "adpcma", 0x0c00000, 0x200000, 0xb49e6178, "dde6f76e958841e8c99b693e13ced9aa9ef316dc"),
    chip("251-c1.c1", "sprites", 0x0000000, 0x800000, 0x0f9e93fe, "c7d77f0833c6f526f632e4f2dce59e302f6b9a15"),
    chip("251-c2.c2", "sprites", 0x0000001, 0x800000, 0xe71e2ea3, "39c7a326fddbcca3b29c68cdc96aad4d62295c0f"),
    chip("251-c3.c3", "sprites", 0x1000000, 0x800000, 0x238755d2, "01125b5c7a28e350f091280b041954fd1ac7c98f"),
    chip("251-c4.c4", "sprites", 0x1000001, 0x800000, 0x438c8b22, "ffbc643f5b27dd00f2f95d4ef4c5f29ee814722b"),
    chip("251-c5.c5", "sprites", 0x2000000, 0x800000, 0x0b0abd0a, "d5ad324fe523bdc6f09209d236cc4932524a48f1"),
    chip("251-c6.c6", "sprites", 0x2000001, 0x800000, 0x65bbf281, "79ae174667a23dabcfe865b6cd6133c86098452e"),
    chip("251-c7.c7", "sprites", 0x3000000, 0x800000, 0xff65f62e, "7cd335fede05b56e15db90ce407c1183a78da4e9"),
    chip("251-c8.c8", "sprites", 0x3000001, 0x800000, 0x8d921c68, "42acf1d27d52a8e3b6262eb7df50693c0b135565"),
];

#[rustfmt::skip]
const SET_KOF99H: [RomEntry; 20] = {
    let mut inventory = SET_KOF99;
    inventory[4] = chip("kc.neo-sma", "maincpu", 0x00c0000, 0x040000, 0x6c9d0647, "2a0ce62ca6c18007e8fbe1b60475c7874ab79389");
    inventory[6] = chip("251-pg2.p2", "maincpu", 0x0500000, 0x400000, 0xd9057f51, "8d365b4dd40351495df99d6c765df1434b0b0548");
    inventory
};

#[rustfmt::skip]
const SET_KOF99K: [RomEntry; 20] = {
    let mut inventory = SET_KOF99;
    inventory[4] = chip("kb.neo-sma", "maincpu", 0x00c0000, 0x040000, 0x9fccc688, "1a24d0fe7cabe7b346f538e099f1357bbf77bc89");
    inventory[5] = chip("151-pg1k.p1", "maincpu", 0x0100000, 0x400000, 0xef259292, "e02f2d0c71eac74424507e4845991fbc12821045");
    inventory[6] = chip("151-pg2k.p2", "maincpu", 0x0500000, 0x400000, 0xf3898ec2, "c7fd230fbb97a9b171aeae8ff1a5cd39ba7fa9eb");
    inventory
};

#[rustfmt::skip]
const SET_KOF99KA: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("152-p1.p1", "maincpu", 0x0000000, 0x100000, 0xf2c7ddfa, "d592eecc53d442c55c2f26a6a721fdf2924d2a5b"),
    chip("152-p2.sp2", "maincpu", 0x0100000, 0x400000, 0x274ef47a, "98654b68cc85c19d4a90b46f3110f551fa2e5357"),
    chip("251-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x5e74539c, "6f49a9343cbd026b2c6720ff3fa2e5b1f85e80da"),
    chip("251-v1.v1", "adpcma", 0x0000000, 0x400000, 0xef2eecc8, "8ed13b9db92dba3124bc5ba66e3e275885ece24a"),
    chip("251-v2.v2", "adpcma", 0x0400000, 0x400000, 0x73e211ca, "0e60fa64cab6255d9721e2b4bc22e3de64c874c5"),
    chip("251-v3.v3", "adpcma", 0x0800000, 0x400000, 0x821901da, "c6d4975bfaa19a62ed59126cadf2578c0a5c257f"),
    chip("251-v4.v4", "adpcma", 0x0c00000, 0x200000, 0xb49e6178, "dde6f76e958841e8c99b693e13ced9aa9ef316dc"),
    chip("251-c1.c1", "sprites", 0x0000000, 0x800000, 0x0f9e93fe, "c7d77f0833c6f526f632e4f2dce59e302f6b9a15"),
    chip("251-c2.c2", "sprites", 0x0000001, 0x800000, 0xe71e2ea3, "39c7a326fddbcca3b29c68cdc96aad4d62295c0f"),
    chip("251-c3.c3", "sprites", 0x1000000, 0x800000, 0x238755d2, "01125b5c7a28e350f091280b041954fd1ac7c98f"),
    chip("251-c4.c4", "sprites", 0x1000001, 0x800000, 0x438c8b22, "ffbc643f5b27dd00f2f95d4ef4c5f29ee814722b"),
    chip("251-c5.c5", "sprites", 0x2000000, 0x800000, 0x0b0abd0a, "d5ad324fe523bdc6f09209d236cc4932524a48f1"),
    chip("251-c6.c6", "sprites", 0x2000001, 0x800000, 0x65bbf281, "79ae174667a23dabcfe865b6cd6133c86098452e"),
    chip("251-c7.c7", "sprites", 0x3000000, 0x800000, 0xff65f62e, "7cd335fede05b56e15db90ce407c1183a78da4e9"),
    chip("251-c8.c8", "sprites", 0x3000001, 0x800000, 0x8d921c68, "42acf1d27d52a8e3b6262eb7df50693c0b135565"),
];

#[rustfmt::skip]
const SET_KOG: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("5232-p1.bin", "maincpu", 0x0000000, 0x200000, 0xd2413ec6, "c0bf409d1e714cba5fdc6f79e4c2aec805316634"),
    chip("232-p2.sp2", "maincpu", 0x0200000, 0x400000, 0x158b23f6, "9744620a70513490aaf9c5eda33e5ec31222be19"),
    chip("5232-s1.bin", "fixed", 0x0000000, 0x020000, 0x0bef69da, "80918586e694dce35c4dba796eb18abf6a070ebb"),
    chip("232-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x45348747, "ed77cbae2b208d1177a9f5f6e8cd57070e90b65b"),
    chip("232-v1.v1", "adpcma", 0x0000000, 0x400000, 0x22a2b5b5, "ebdbc977332e6d93e266755000b43857e0082965"),
    chip("232-v2.v2", "adpcma", 0x0400000, 0x400000, 0x2304e744, "98d283e2bcc9291a53f52afd35ef76dfb0828432"),
    chip("232-v3.v3", "adpcma", 0x0800000, 0x400000, 0x759eb954, "54e77c4e9e6b89458e59824e478ddc33a9c72655"),
    chip("5232-c1a.bin", "sprites", 0x0000000, 0x800000, 0x4eab9b0a, "a6f6b755215a3f41474e0a76b5463303a522c2d3"),
    chip("5232-c2a.bin", "sprites", 0x0000001, 0x800000, 0x697f8fd0, "5784464c2357ccef8e6e79b6298843fc3d13b39c"),
    chip("5232-c1b.bin", "sprites", 0x1000000, 0x800000, 0x1143fdf3, "9dc5fe9a3b7599380db62095880e2d6f237a41bd"),
    chip("5232-c2b.bin", "sprites", 0x1000001, 0x800000, 0xea82cf8f, "3d9ab64b69cecd6b3950839ac2c6d151ad66dcf8"),
    chip("5232-c3.bin", "sprites", 0x2000000, 0x400000, 0xabd1be07, "857eb68bbee4538770bbfa77aaa540d61ab0abcd"),
    chip("5232-c4.bin", "sprites", 0x2000001, 0x400000, 0xd2bd967b, "c494e0a98e127d37ca360a28accc167fa50fb626"),
];

#[rustfmt::skip]
const SET_LANS2004: [RomEntry; 18] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("lnsq-p1.bin", "maincpu", 0x0000000, 0x200000, 0xb40a879a, "379f3d44b0bae430b32157fd5f4018d77b243c58"),
    chip("lnsq-p21.bin", "maincpu", 0x0200000, 0x200000, 0xecdb2d42, "0d930cd369dfbcab7778b144355e5f70874aa324"),
    chip("lnsq-p22.bin", "maincpu", 0x0400000, 0x200000, 0xfac5e2e7, "5cce7226c137da80c969df00e1cda41ef9c5082c"),
    chip("lnsq-s1.bin", "fixed", 0x0000000, 0x020000, 0x39e82897, "24a8c94dd7e70ecde8f90ea17f75b6b5d065704f"),
    chip("246-m1.bin", "audiocpu", 0x0000000, 0x020000, 0xd0604ad1, "fae3cd52a177eadd5f5775ace957cc0f8301e65d"),
    chip("lnsq-v1.bin", "adpcma", 0x0000000, 0x400000, 0x4408ebc3, "e3f4d8a7e243a8cf48e97d91bbfec7829c0d9404"),
    chip("lnsq-v2.bin", "adpcma", 0x0400000, 0x400000, 0x3d953975, "6a4ab02ab3d4416a65343cf16815007cb273f19b"),
    chip("lnsq-v3.bin", "adpcma", 0x0800000, 0x200000, 0x437d1d8e, "95e015c21707b53ed7223eaa19f6cdcfb4d94f0c"),
    chip("lnsq-c1.bin", "sprites", 0x0000000, 0x800000, 0xb83de59f, "8cc060f9a57ab7d4238543b0bce5f5cd1d271d4f"),
    chip("lnsq-c2.bin", "sprites", 0x0000001, 0x800000, 0xe08969fd, "c192639d023cdad64a8f53dbcda02aa8cfb4168e"),
    chip("lnsq-c3.bin", "sprites", 0x1000000, 0x800000, 0x013f2cda, "6261111ce69dc23fbf97241131e5a6a49355d18c"),
    chip("lnsq-c4.bin", "sprites", 0x1000001, 0x800000, 0xd8c3a758, "d19ca3be06f9fb0cb1933b1eb3da318524c3145d"),
    chip("lnsq-c5.bin", "sprites", 0x2000000, 0x800000, 0x75500b82, "06d2afe94ea3eb3c4e523f593b8e709dd7c284a3"),
    chip("lnsq-c6.bin", "sprites", 0x2000001, 0x800000, 0x670ac13b, "f448a144caae51b69ea19e1f43940db135d1164a"),
];

#[rustfmt::skip]
const SET_MATRIM: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("266-p1.p1", "maincpu", 0x0000000, 0x100000, 0x5d4c2dc7, "8d723b0d28ec344eef26009b361a2b97d300dd51"),
    chip("266-p2.sp2", "maincpu", 0x0100000, 0x400000, 0xa14b1906, "1daa14d73512f760ef569b06f9facb279437d1db"),
    chip("266-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x456c3e6c, "5a07d0186198a18d2dda1331093cf29b0b9b2984"),
    chip("266-v1.v1", "adpcma", 0x0000000, 0x800000, 0xa4f83690, "200d683d8c30ebc6d0ed331aa5bbba39b4e07160"),
    chip("266-v2.v2", "adpcma", 0x0800000, 0x800000, 0xd0f69eda, "9d7e98976ad433ed8a35d7afffa38130444ba7db"),
    chip("266-c1.c1", "sprites", 0x0000000, 0x800000, 0x505f4e30, "f22b6f76fc0cad963555dc89d072967c8dc8b79a"),
    chip("266-c2.c2", "sprites", 0x0000001, 0x800000, 0x3cb57482, "dab15bc24391f9a5173de76af48b612fb9636ccf"),
    chip("266-c3.c3", "sprites", 0x1000000, 0x800000, 0xf1cc6ad0, "66c1cccc0332ffd2d3064f06330c41f95ca09ced"),
    chip("266-c4.c4", "sprites", 0x1000001, 0x800000, 0x45b806b7, "c2bb866fded53d62fad0fc88d89d5e7d4cb1894f"),
    chip("266-c5.c5", "sprites", 0x2000000, 0x800000, 0x9a15dd6b, "194a6973a7a9e3847efe1bdbaeaeb16e74aff2dd"),
    chip("266-c6.c6", "sprites", 0x2000001, 0x800000, 0x281cb939, "bdb7766cfde581ccfaee2be7fe48445f360a2301"),
    chip("266-c7.c7", "sprites", 0x3000000, 0x800000, 0x4b71f780, "d5611a6f6b730db58613b48f2b0174661ccfb7bb"),
    chip("266-c8.c8", "sprites", 0x3000001, 0x800000, 0x29873d33, "dc77f129ed49b8d40d0d4241feef3f6c2f19a987"),
];

#[rustfmt::skip]
const SET_MATRIMBL: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("266-p1.p1", "maincpu", 0x0000000, 0x100000, 0x5d4c2dc7, "8d723b0d28ec344eef26009b361a2b97d300dd51"),
    chip("266-p2.sp2", "maincpu", 0x0100000, 0x400000, 0xa14b1906, "1daa14d73512f760ef569b06f9facb279437d1db"),
    chip("mart-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x3ea96ab1, "e5053c4312f658faed2a34e38325a22ef792d384"),
    chip("mart-v1.bin", "adpcma", 0x0000000, 0x400000, 0x352b0a07, "19f7cc12f3f6d0fda9c7449816c4c32367447897"),
    chip("mart-v2.bin", "adpcma", 0x0400000, 0x400000, 0x1e9bd59e, "0f754e780d0ebb815a92a45ad55f85f6d0181b70"),
    chip("mart-v3.bin", "adpcma", 0x0800000, 0x400000, 0xe8362fcc, "42d558fd80cabe22a1c09a1fa75741afbcf46b7c"),
    chip("mart-v4.bin", "adpcma", 0x0c00000, 0x400000, 0xc8c79b19, "9c7a5e694d68f37a27209e1400b60b6241a04cc7"),
    chip("mart-c1.bin", "sprites", 0x0000000, 0x800000, 0xa5595656, "d86281607f22e4f2001047eaeeda99cd673c508c"),
    chip("mart-c2.bin", "sprites", 0x0000001, 0x800000, 0xc5f7c300, "9ff5ffb750bd2e925667d84389192f92183e8677"),
    chip("mart-c3.bin", "sprites", 0x1000000, 0x800000, 0x574efd7d, "6cac303db705fe2800701ee51de9e9fca04e6e66"),
    chip("mart-c4.bin", "sprites", 0x1000001, 0x800000, 0x109d54d9, "22cb748b3b14317b90d9d9951297ada2bfc3a3f1"),
    chip("mart-c5.bin", "sprites", 0x2000000, 0x800000, 0x15c9e882, "1c9f1ccaed4fdd9d8f5cc9b6fcaca3c4e328e59e"),
    chip("mart-c6.bin", "sprites", 0x2000001, 0x800000, 0x77497b97, "c6481bea5a36f8210971fdcb4bfbe7ed93c769de"),
    chip("mart-c7.bin", "sprites", 0x3000000, 0x800000, 0xab481bb6, "6b2d97c5505eeb28e300b075f37f0d69ef44463a"),
    chip("mart-c8.bin", "sprites", 0x3000001, 0x800000, 0x906cf267, "b0f2cf8887794d715f208751ddd1ed26b2c3ffdf"),
];

#[rustfmt::skip]
const SET_MS4PLUS: [RomEntry; 16] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("ms4-p1p.bin", "maincpu", 0x0000000, 0x100000, 0x806a6e04, "df503772d607271ea51285154c9fd68e18b143ce"),
    chip("263-p2.sp2", "maincpu", 0x0100000, 0x400000, 0xfdb7aed8, "dbeaec38f44e58ffedba99e70fa1439c2bf0dfa3"),
    chip("ms4-s1p.bin", "fixed", 0x0000000, 0x020000, 0x07ff87ce, "96ddb439de2a26bf9869015d7fb19129d40f3fd9"),
    chip("263-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x46ac8228, "5aeea221050c98e4bb0f16489ce772bf1c80f787"),
    chip("263-v1.v1", "adpcma", 0x0000000, 0x800000, 0x01e9b9cd, "0b045c2999449f7dab5ae8a42e957d5b6650431e"),
    chip("263-v2.v2", "adpcma", 0x0800000, 0x800000, 0x4ab2bf81, "77ccfa48f7e3daddef5fe5229a0093eb2f803742"),
    chip("263-c1.c1", "sprites", 0x0000000, 0x800000, 0x84865f8a, "34467ada896eb7c7ca58658bf2a932936d8b632c"),
    chip("263-c2.c2", "sprites", 0x0000001, 0x800000, 0x81df97f2, "2b74493b8ec8fd49216a627aeb3db493f76124e3"),
    chip("263-c3.c3", "sprites", 0x1000000, 0x800000, 0x1a343323, "bbbb5232bba538c277ce2ee02e2956ca2243b787"),
    chip("263-c4.c4", "sprites", 0x1000001, 0x800000, 0x942cfb44, "d9b46c71726383c4581fb042e63897e5a3c92d1b"),
    chip("263-c5.c5", "sprites", 0x2000000, 0x800000, 0xa748854f, "2611bbedf9b5d8e82c6b2c99b88f842c46434d41"),
    chip("263-c6.c6", "sprites", 0x2000001, 0x800000, 0x5c8ba116, "6034db09c8706d4ddbcefc053efbc47a0953eb92"),
];

#[rustfmt::skip]
const SET_MS5PLUS: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("ms5-p1p.bin", "maincpu", 0x0000000, 0x100000, 0x106b276f, "0e840df95f3813145e5043573483c7610d2d3e68"),
    chip("ms5-p2p.bin", "maincpu", 0x0100000, 0x200000, 0xd6a458e8, "c0a8bdae06d62859fb6734766ccc190eb2a809a4"),
    chip("ms5-p3p.bin", "maincpu", 0x0300000, 0x200000, 0x439ec031, "f0ad8f9be7d26bc504593c1321bd23c286a221f0"),
    chip("ms5-s1p.bin", "fixed", 0x0000000, 0x020000, 0x21e04432, "10057a2aa487087f7143d1d69fdad978a6bef0f7"),
    chip("268-m1.m1", "audiocrypt", 0x0000000, 0x080000, 0x4a5a6e0e, "df0f660f2465e1db7be5adfcaf5e88ad61a74a42"),
    chip("268-v1c.v1", "adpcma", 0x0000000, 0x800000, 0xae31d60c, "c42285cf4e52fea74247860813e826df5aa7600a"),
    chip("268-v2c.v2", "adpcma", 0x0800000, 0x800000, 0xc40613ed, "af889570304e2867d7dfea1e94e388c06249fb67"),
    chip("268-c1c.c1", "sprites", 0x0000000, 0x800000, 0xab7c389a, "025a188de589500bf7637fa8e7a37ab24bf4312e"),
    chip("268-c2c.c2", "sprites", 0x0000001, 0x800000, 0x3560881b, "493d218c92290b4770024d6ee2917c4022753b07"),
    chip("268-c3c.c3", "sprites", 0x1000000, 0x800000, 0x3af955ea, "cf36b6ae9b0d12744b17cb7a928399214de894be"),
    chip("268-c4c.c4", "sprites", 0x1000001, 0x800000, 0xc329c373, "5073d4079958a0ef5426885af2c9e3178f37d5e0"),
    chip("268-c5c.c5", "sprites", 0x2000000, 0x800000, 0x959c8177, "889bda7c65d71172e7d89194d1269561888fe789"),
    chip("268-c6c.c6", "sprites", 0x2000001, 0x800000, 0x010a831b, "aec140661e3ae35d264df416478ba15188544d91"),
    chip("268-c7c.c7", "sprites", 0x3000000, 0x800000, 0x6d72a969, "968dd9a4d1209b770b9b85ea6532fa24d262a262"),
    chip("268-c8c.c8", "sprites", 0x3000001, 0x800000, 0x551d720e, "ebf69e334fcaba0fda6fd432fd0970283a365d12"),
];

#[rustfmt::skip]
const SET_MSLUG3: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("green.neo-sma", "maincpu", 0x00c0000, 0x040000, 0x9cd55736, "d6efb2b313127c2911d47d9324626b3f1e7c6ccb"),
    chip("256-pg1.p1", "maincpu", 0x0100000, 0x400000, 0xb07edfd5, "dcbd9e500bfae98d754e55cdbbbbf9401013f8ee"),
    chip("256-pg2.p2", "maincpu", 0x0500000, 0x400000, 0x6097c26b, "248ec29d21216f29dc6f5f3f0e1ad1601b3501b6"),
    chip("256-m1.m1", "audiocpu", 0x0000000, 0x080000, 0xeaeec116, "54419dbb21edc8c4b37eaac2e7ad9496d2de037a"),
    chip("256-v1.v1", "adpcma", 0x0000000, 0x400000, 0xf2690241, "fd56babc1934d10e0d27c32f032f9edda7ca8ce9"),
    chip("256-v2.v2", "adpcma", 0x0400000, 0x400000, 0x7e2a10bd, "0d587fb9f64cba0315ce2d8a03e2b8fe34936dff"),
    chip("256-v3.v3", "adpcma", 0x0800000, 0x400000, 0x0eaec17c, "c3ed613cc6993edd6fc0d62a90bcd85de8e21915"),
    chip("256-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x9b4b22d4, "9764fbf8453e52f80aa97a46fb9cf5937ef15a31"),
    chip("256-c1.c1", "sprites", 0x0000000, 0x800000, 0x5a79c34e, "b8aa51fa50935cae62ab3d125b723ab888691e60"),
    chip("256-c2.c2", "sprites", 0x0000001, 0x800000, 0x944c362c, "3843ab300f956280475469caee70135658f67089"),
    chip("256-c3.c3", "sprites", 0x1000000, 0x800000, 0x6e69d36f, "94e8cf42e999114b4bd8b30e0aa2f365578c4c9a"),
    chip("256-c4.c4", "sprites", 0x1000001, 0x800000, 0xb755b4eb, "804700a0966a48f130c434ede3f970792ea74fa5"),
    chip("256-c5.c5", "sprites", 0x2000000, 0x800000, 0x7aacab47, "312c1c9846175fe1a3cad51d5ae230cf674fc93d"),
    chip("256-c6.c6", "sprites", 0x2000001, 0x800000, 0xc698fd5d, "16818883b06849ba2f8d61bdd5e21aaf99bd8408"),
    chip("256-c7.c7", "sprites", 0x3000000, 0x800000, 0xcfceddd2, "7def666adf8bd1703f40c61f182fc040b6362dc9"),
    chip("256-c8.c8", "sprites", 0x3000001, 0x800000, 0x4d9be34c, "a737bdfa2b815aea7067e7af2636e83a9409c414"),
];

#[rustfmt::skip]
const SET_MSLUG3A: [RomEntry; 20] = {
    let mut inventory = SET_MSLUG3;
    inventory[4] = chip("white.neo-sma", "maincpu", 0x00c0000, 0x040000, 0xc60d29b2, "1647260ccbda833b35005608ef1fdc82fba02f04");
    inventory[5] = chip("256.p1", "maincpu", 0x0100000, 0x400000, 0xa1177628, "4c4c379d9fc3a83265b7f32fbfce9d16b7d0f0fd");
    inventory[6] = chip("256.p2", "maincpu", 0x0500000, 0x400000, 0x9b659826, "d6bd03cf61879217922c18db4d3bd77095c0fe19");
    inventory
};

#[rustfmt::skip]
const SET_MSLUG3B6: [RomEntry; 20] = {
    let mut inventory = SET_MSLUG3;
    inventory[4] = chip("299-p1.bin", "maincpu", 0x0000000, 0x200000, 0x5f2fe228, "747775a2dfc0da87ad2ddd4f57ce5b2522f23fa5");
    inventory[5] = chip("299-p2.bin", "maincpu", 0x0100000, 0x400000, 0x193fa835, "fb1f26db7998b0bb6b1c8b92500c1596ec5dfc71");
    inventory[6] = chip("299-s1.bin", "fixed", 0x0000000, 0x020000, 0x6f8b9635, "86b0c8c0ccac913c6192ed6a96c35d4e1a5e8061");
    inventory
};

#[rustfmt::skip]
const SET_MSLUG3H: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("256-ph1.p1", "maincpu", 0x0000000, 0x100000, 0x9c42ca85, "7a8f77a89867b889295ae9b9dfd4ba28f02d234d"),
    chip("256-ph2.sp2", "maincpu", 0x0100000, 0x400000, 0x1f3d8ce8, "08b05a8abfb86ec09a5e758d6273acf1489961f9"),
    chip("256-m1.m1", "audiocpu", 0x0000000, 0x080000, 0xeaeec116, "54419dbb21edc8c4b37eaac2e7ad9496d2de037a"),
    chip("256-v1.v1", "adpcma", 0x0000000, 0x400000, 0xf2690241, "fd56babc1934d10e0d27c32f032f9edda7ca8ce9"),
    chip("256-v2.v2", "adpcma", 0x0400000, 0x400000, 0x7e2a10bd, "0d587fb9f64cba0315ce2d8a03e2b8fe34936dff"),
    chip("256-v3.v3", "adpcma", 0x0800000, 0x400000, 0x0eaec17c, "c3ed613cc6993edd6fc0d62a90bcd85de8e21915"),
    chip("256-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x9b4b22d4, "9764fbf8453e52f80aa97a46fb9cf5937ef15a31"),
    chip("256-c1.c1", "sprites", 0x0000000, 0x800000, 0x5a79c34e, "b8aa51fa50935cae62ab3d125b723ab888691e60"),
    chip("256-c2.c2", "sprites", 0x0000001, 0x800000, 0x944c362c, "3843ab300f956280475469caee70135658f67089"),
    chip("256-c3.c3", "sprites", 0x1000000, 0x800000, 0x6e69d36f, "94e8cf42e999114b4bd8b30e0aa2f365578c4c9a"),
    chip("256-c4.c4", "sprites", 0x1000001, 0x800000, 0xb755b4eb, "804700a0966a48f130c434ede3f970792ea74fa5"),
    chip("256-c5.c5", "sprites", 0x2000000, 0x800000, 0x7aacab47, "312c1c9846175fe1a3cad51d5ae230cf674fc93d"),
    chip("256-c6.c6", "sprites", 0x2000001, 0x800000, 0xc698fd5d, "16818883b06849ba2f8d61bdd5e21aaf99bd8408"),
    chip("256-c7.c7", "sprites", 0x3000000, 0x800000, 0xcfceddd2, "7def666adf8bd1703f40c61f182fc040b6362dc9"),
    chip("256-c8.c8", "sprites", 0x3000001, 0x800000, 0x4d9be34c, "a737bdfa2b815aea7067e7af2636e83a9409c414"),
];

#[rustfmt::skip]
const SET_MSLUG4: [RomEntry; 15] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("263-p1.p1", "maincpu", 0x0000000, 0x100000, 0x27e4def3, "a08785e8145981bb6b5332a3b2df7eb321253cca"),
    chip("263-p2.sp2", "maincpu", 0x0100000, 0x400000, 0xfdb7aed8, "dbeaec38f44e58ffedba99e70fa1439c2bf0dfa3"),
    chip("263-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x46ac8228, "5aeea221050c98e4bb0f16489ce772bf1c80f787"),
    chip("263-v1.v1", "adpcma", 0x0000000, 0x800000, 0x01e9b9cd, "0b045c2999449f7dab5ae8a42e957d5b6650431e"),
    chip("263-v2.v2", "adpcma", 0x0800000, 0x800000, 0x4ab2bf81, "77ccfa48f7e3daddef5fe5229a0093eb2f803742"),
    chip("263-c1.c1", "sprites", 0x0000000, 0x800000, 0x84865f8a, "34467ada896eb7c7ca58658bf2a932936d8b632c"),
    chip("263-c2.c2", "sprites", 0x0000001, 0x800000, 0x81df97f2, "2b74493b8ec8fd49216a627aeb3db493f76124e3"),
    chip("263-c3.c3", "sprites", 0x1000000, 0x800000, 0x1a343323, "bbbb5232bba538c277ce2ee02e2956ca2243b787"),
    chip("263-c4.c4", "sprites", 0x1000001, 0x800000, 0x942cfb44, "d9b46c71726383c4581fb042e63897e5a3c92d1b"),
    chip("263-c5.c5", "sprites", 0x2000000, 0x800000, 0xa748854f, "2611bbedf9b5d8e82c6b2c99b88f842c46434d41"),
    chip("263-c6.c6", "sprites", 0x2000001, 0x800000, 0x5c8ba116, "6034db09c8706d4ddbcefc053efbc47a0953eb92"),
];

#[rustfmt::skip]
const SET_MSLUG4H: [RomEntry; 15] = {
    let mut inventory = SET_MSLUG4;
    inventory[4] = chip("263-ph1.p1", "maincpu", 0x0000000, 0x100000, 0xc67f5c8d, "12af74964843f103520d9f0825069ea2f67eeb2f");
    inventory[5] = chip("263-ph2.sp2", "maincpu", 0x0100000, 0x400000, 0xbc3ec89e, "2cb0626bc4fa57e1d25f208e04532b570d87b3fb");
    inventory
};

#[rustfmt::skip]
const SET_MSLUG5: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("268-p1cr.p1", "maincpu", 0x0000000, 0x400000, 0xd0466792, "880819933d997fab398f91061e9dbccb959ae8a1"),
    chip("268-p2cr.p2", "maincpu", 0x0000002, 0x400000, 0xfbf6b61e, "9ec743d5988b5e3183f37f8edf45c72a8c0c893e"),
    chip("268-m1.m1", "audiocrypt", 0x0000000, 0x080000, 0x4a5a6e0e, "df0f660f2465e1db7be5adfcaf5e88ad61a74a42"),
    chip("268-v1c.v1", "adpcma", 0x0000000, 0x800000, 0xae31d60c, "c42285cf4e52fea74247860813e826df5aa7600a"),
    chip("268-v2c.v2", "adpcma", 0x0800000, 0x800000, 0xc40613ed, "af889570304e2867d7dfea1e94e388c06249fb67"),
    chip("268-c1c.c1", "sprites", 0x0000000, 0x800000, 0xab7c389a, "025a188de589500bf7637fa8e7a37ab24bf4312e"),
    chip("268-c2c.c2", "sprites", 0x0000001, 0x800000, 0x3560881b, "493d218c92290b4770024d6ee2917c4022753b07"),
    chip("268-c3c.c3", "sprites", 0x1000000, 0x800000, 0x3af955ea, "cf36b6ae9b0d12744b17cb7a928399214de894be"),
    chip("268-c4c.c4", "sprites", 0x1000001, 0x800000, 0xc329c373, "5073d4079958a0ef5426885af2c9e3178f37d5e0"),
    chip("268-c5c.c5", "sprites", 0x2000000, 0x800000, 0x959c8177, "889bda7c65d71172e7d89194d1269561888fe789"),
    chip("268-c6c.c6", "sprites", 0x2000001, 0x800000, 0x010a831b, "aec140661e3ae35d264df416478ba15188544d91"),
    chip("268-c7c.c7", "sprites", 0x3000000, 0x800000, 0x6d72a969, "968dd9a4d1209b770b9b85ea6532fa24d262a262"),
    chip("268-c8c.c8", "sprites", 0x3000001, 0x800000, 0x551d720e, "ebf69e334fcaba0fda6fd432fd0970283a365d12"),
];

#[rustfmt::skip]
const SET_MSLUG5B: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("ms5b-p1.bin", "maincpu", 0x0000000, 0x100000, 0x1376f43c, "7ca4a8b11c7effda2603d04e793cf664e7aa39bf"),
    chip("ms5b-p2.bin", "maincpu", 0x0100000, 0x400000, 0x4becfba0, "fd3708f6c8fa26133b29b4b033148dff54dc1e7d"),
    chip("ms5b-s1.bin", "fixed", 0x0000000, 0x020000, 0x3a427c9f, "6c6050640adb7148d42d35e3017cc171e53ae957"),
    chip("ms5b-m1.bin", "audiocpu", 0x0000000, 0x020000, 0xbf1601bc, "5e285c98c65acefd77e893247482af0d09f3e1e4"),
    chip("ms5b-v1.bin", "adpcma", 0x0000000, 0x400000, 0xe3f9fd75, "8772d0936c45623763b92c55816d0e56dd8d2ef2"),
    chip("ms5b-v2.bin", "adpcma", 0x0400000, 0x400000, 0xa53618f6, "002e37f3d45aa6153593c7939902e1a022de14c7"),
    chip("ms5b-v3.bin", "adpcma", 0x0800000, 0x400000, 0x14f000ee, "b30df60964cc8480b78a4bc2d323cad59e44a0ae"),
    chip("ms5b-v4.bin", "adpcma", 0x0c00000, 0x400000, 0x0ccee813, "4bc034f7f37da956b4116a2dea8a856b96e43c18"),
    chip("ms5b-c1.bin", "sprites", 0x0000000, 0x800000, 0x4b0e5998, "458486d579db118ec4ba4f9fce9d62fedfef949b"),
    chip("ms5b-c2.bin", "sprites", 0x0000001, 0x800000, 0x022fc30b, "7178900acbb377c3de95338c8fae56e308327cab"),
    chip("ms5b-c3.bin", "sprites", 0x1000000, 0x800000, 0xead86d28, "e1db4f839972748f49dddfe3bd4b0cf2e0ddf074"),
    chip("ms5b-c4.bin", "sprites", 0x1000001, 0x800000, 0x0be6be35, "34e20e55423cefd2b98c15061f86198b64727173"),
    chip("ms5b-c5.bin", "sprites", 0x2000000, 0x200000, 0x2a23e569, "576370a24a8ef5ca0f8e7afa4ccdb0cb3ad9bdaa"),
    chip("ms5b-c6.bin", "sprites", 0x2000001, 0x200000, 0x6eb6bc9e, "4e54d904b0ce34cca429b3c86ab8bf972c66336e"),
    chip("ms5b-c7.bin", "sprites", 0x3000000, 0x800000, 0x57f4e53f, "813d98175288045c0750d45afe03c74973d70cee"),
    chip("ms5b-c8.bin", "sprites", 0x3000001, 0x800000, 0x9d59ff7c, "ff90dc79598de0880df17624c76df81c92f267ce"),
];

#[rustfmt::skip]
const SET_MSLUG5H: [RomEntry; 17] = {
    let mut inventory = SET_MSLUG5;
    inventory[4] = chip("268-p1c.p1", "maincpu", 0x0000000, 0x400000, 0x3636690a, "e0da714b4bdc6efffe1250ded02ebddb3ab6d7b3");
    inventory[5] = chip("268-p2c.p2", "maincpu", 0x0000002, 0x400000, 0x8dfc47a2, "27d618cfbd0107a4d2a836797e967b39d2eb4851");
    inventory
};

#[rustfmt::skip]
const SET_MSLUGX: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("250-p1.p1", "maincpu", 0x0000000, 0x100000, 0x81f1f60b, "4c19f2e9824e606178ac1c9d4b0516fbaa625035"),
    chip("250-p2.ep1", "maincpu", 0x0100000, 0x400000, 0x1fda2e12, "18aaa7a3ba8da99f78c430e9be69ccde04bc04d9"),
    chip("250-s1.s1", "fixed", 0x0000000, 0x020000, 0xfb6f441d, "2cc392ecde5d5afb28ddbaa1030552b48571dcfb"),
    chip("250-m1.m1", "audiocpu", 0x0000000, 0x020000, 0xfd42a842, "55769bad4860f64ef53a333e0da9e073db483d6a"),
    chip("250-v1.v1", "adpcma", 0x0000000, 0x400000, 0xc79ede73, "ebfcc67204ff9677cf7972fd5b6b7faabf07280c"),
    chip("250-v2.v2", "adpcma", 0x0400000, 0x400000, 0xea9aabe1, "526c42ca9a388f7435569400e2f132e2724c71ff"),
    chip("250-v3.v3", "adpcma", 0x0800000, 0x200000, 0x2ca65102, "45979d1edb1fc774a415d9386f98d7cb252a2043"),
    chip("250-c1.c1", "sprites", 0x0000000, 0x800000, 0x09a52c6f, "c3e8a8ccdac0f8bddc4c3413277626532405fae2"),
    chip("250-c2.c2", "sprites", 0x0000001, 0x800000, 0x31679821, "554f600a3aa09c16c13c625299b087a79d0d15c5"),
    chip("250-c3.c3", "sprites", 0x1000000, 0x800000, 0xfd602019, "c56646c62387bc1439d46610258c755beb8d7dd8"),
    chip("250-c4.c4", "sprites", 0x1000001, 0x800000, 0x31354513, "31be8ea2498001f68ce4b06b8b90acbf2dcab6af"),
    chip("250-c5.c5", "sprites", 0x2000000, 0x800000, 0xa4b56124, "d41069856df990a1a99d39fb263c8303389d5475"),
    chip("250-c6.c6", "sprites", 0x2000001, 0x800000, 0x83e3e69d, "39be66287696829d243fb71b3fb8b7dc2bc3298f"),
];

#[rustfmt::skip]
const SET_NITD: [RomEntry; 9] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("260-p1.p1", "maincpu", 0x0000000, 0x080000, 0x61361082, "441f3f41c1aa752c0e0a9a0b1d92711d9e636b85"),
    chip("260-m1.m1", "audiocpu", 0x0000000, 0x080000, 0x6407c5e5, "d273e154cc905b63205a17a1a6d419cac3485a92"),
    chip("260-v1.v1", "adpcma", 0x0000000, 0x400000, 0x24b0480c, "d769e621be52a5cd2e2568891b5f95a48268e1e0"),
    chip("260-c1.c1", "sprites", 0x0000000, 0x800000, 0x147b0c7f, "a647c3a2f6d146ff47521c1d39f58830601f5781"),
    chip("260-c2.c2", "sprites", 0x0000001, 0x800000, 0xd2b04b0d, "ce4322e6cfacb627fe997efe81018861e21d3c27"),
];

#[rustfmt::skip]
const SET_PNYAA: [RomEntry; 9] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("pn202.p1", "maincpu", 0x0000000, 0x100000, 0xbf34e71c, "cfa7a2c7c41601a758414faf34e59583d7537363"),
    chip("m1.m1", "audiocrypt", 0x0000000, 0x080000, 0xc7853ccd, "1b7a4c5093cf0fe3861ce44fd1d3b30c71ad0abe"),
    chip("267-v1.v1", "adpcma", 0x0000000, 0x400000, 0xe2e8e917, "7f412d55aebff3d38a225a88c632916295ab0584"),
    chip("267-c1.c1", "sprites", 0x0000000, 0x800000, 0x5eebee65, "7eb3eefdeb24e19831d0f51d4ea07a0292c25ab6"),
    chip("267-c2.c2", "sprites", 0x0000001, 0x800000, 0x2b67187b, "149c3efd3c444fd0d35a97fa2268102bf76be3ed"),
];

#[rustfmt::skip]
const SET_PNYAAA: [RomEntry; 9] = {
    let mut inventory = SET_PNYAA;
    inventory[4] = chip("267-p1.p1", "maincpu", 0x0000000, 0x100000, 0x112fe2c0, "01420e051f0bdbd4f68ce306a3738161b96f8ba8");
    inventory[5] = chip("267-m1.m1", "audiocrypt", 0x0000000, 0x080000, 0xc7853ccd, "1b7a4c5093cf0fe3861ce44fd1d3b30c71ad0abe");
    inventory
};

#[rustfmt::skip]
const SET_PREISLE2: [RomEntry; 15] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("255-p1.p1", "maincpu", 0x0000000, 0x100000, 0xdfa3c0f3, "793c6a46f3a794536dc0327a3f3fad20e25ab661"),
    chip("255-p2.sp2", "maincpu", 0x0100000, 0x400000, 0x42050b80, "0981a8295d43b264c2b95e5d7568bdda4e64c976"),
    chip("255-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x8efd4014, "5b73809b6e4e49264d281ef3e5004ac8a9de296d"),
    chip("255-v1.v1", "adpcma", 0x0000000, 0x400000, 0x5a14543d, "7146ac748f846c7e2d5b0bdcf953892e39b648fe"),
    chip("255-v2.v2", "adpcma", 0x0400000, 0x200000, 0x6610d91a, "b2c6786920dc1712e88c3cc26d2c6c3ac2615bf4"),
    chip("255-c1.c1", "sprites", 0x0000000, 0x800000, 0xea06000b, "1539b12e461fa48301190eb8171bbffff9d984b7"),
    chip("255-c2.c2", "sprites", 0x0000001, 0x800000, 0x04e67d79, "aadb6ee750da2c14c6eededa2218db95e051a32c"),
    chip("255-c3.c3", "sprites", 0x1000000, 0x800000, 0x60e31e08, "bd5b81ad9d04cdc4e0df31ac40eca305f98277eb"),
    chip("255-c4.c4", "sprites", 0x1000001, 0x800000, 0x40371d69, "90011ccc5672ff1b90737cf50c963e71b6217ce3"),
    chip("255-c5.c5", "sprites", 0x2000000, 0x800000, 0x0b2e6adf, "15c7d9aa8b1ad9a071e6fd0ef0de8a057c23b02e"),
    chip("255-c6.c6", "sprites", 0x2000001, 0x800000, 0xb001bdd3, "394ba8004644844ee97a120cfda48aeac685af8a"),
];

#[rustfmt::skip]
const SET_ROTD: [RomEntry; 16] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("264-p1.p1", "maincpu", 0x0000000, 0x800000, 0xb8cc969d, "4f2205b4bdd32dd1522106ef4df10ac0eb1b852d"),
    chip("264-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x4dbd7b43, "6b63756b0d2d30bbf13fbd219833c81fd060ef96"),
    chip("264-v1.v1", "adpcma", 0x0000000, 0x800000, 0xfa005812, "73723126dab5a640ac11955ed6da1bf7a91394f5"),
    chip("264-v2.v2", "adpcma", 0x0800000, 0x800000, 0xc3dc8bf0, "a105e37262d9500a30fb8a5dac05aa4fab2562a3"),
    chip("264-c1.c1", "sprites", 0x0000000, 0x800000, 0x4f148fee, "0821463765fad8fbd0dfbbabb7807337d0333719"),
    chip("264-c2.c2", "sprites", 0x0000001, 0x800000, 0x7cf5ff72, "ccb2f94bce943576d224cb326806942426d25584"),
    chip("264-c3.c3", "sprites", 0x1000000, 0x800000, 0x64d84c98, "8faf153f465ce6fb7770b27a7ce63caf11dd4086"),
    chip("264-c4.c4", "sprites", 0x1000001, 0x800000, 0x2f394a95, "82347e8f2b48b0522d7d91fd3f372d5768934ab2"),
    chip("264-c5.c5", "sprites", 0x2000000, 0x800000, 0x6b99b978, "8fd0a60029b41668f9e1e3056edd3c90f62efa83"),
    chip("264-c6.c6", "sprites", 0x2000001, 0x800000, 0x847d5c7d, "a2ce03f6302edf81f2645de9ec61df1a281ddd78"),
    chip("264-c7.c7", "sprites", 0x3000000, 0x800000, 0x231d681e, "87836e64dc816f8bf1c834641535ea96baacc024"),
    chip("264-c8.c8", "sprites", 0x3000001, 0x800000, 0xc5edb5c4, "253378c8739daa5da4edb15eff7050820b2b3755"),
];

#[rustfmt::skip]
const SET_ROTDH: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("264-pk1.p1", "maincpu", 0x0000000, 0x100000, 0xff2fa719, "03009e3693648ac0d892390c3bba2ceac6c9564b"),
    chip("264-pk2.sp2", "maincpu", 0x0100000, 0x200000, 0x0df2e112, "c521783483117859a2b250190be77f6d49412ae8"),
    chip("264-m1.m1", "audiocrypt", 0x0000000, 0x020000, 0x4dbd7b43, "6b63756b0d2d30bbf13fbd219833c81fd060ef96"),
    chip("264-v1.v1", "adpcma", 0x0000000, 0x800000, 0xfa005812, "73723126dab5a640ac11955ed6da1bf7a91394f5"),
    chip("264-v2.v2", "adpcma", 0x0800000, 0x800000, 0xc3dc8bf0, "a105e37262d9500a30fb8a5dac05aa4fab2562a3"),
    chip("264-c1.c1", "sprites", 0x0000000, 0x800000, 0x4f148fee, "0821463765fad8fbd0dfbbabb7807337d0333719"),
    chip("264-c2.c2", "sprites", 0x0000001, 0x800000, 0x7cf5ff72, "ccb2f94bce943576d224cb326806942426d25584"),
    chip("264-c3.c3", "sprites", 0x1000000, 0x800000, 0x64d84c98, "8faf153f465ce6fb7770b27a7ce63caf11dd4086"),
    chip("264-c4.c4", "sprites", 0x1000001, 0x800000, 0x2f394a95, "82347e8f2b48b0522d7d91fd3f372d5768934ab2"),
    chip("264-c5.c5", "sprites", 0x2000000, 0x800000, 0x6b99b978, "8fd0a60029b41668f9e1e3056edd3c90f62efa83"),
    chip("264-c6.c6", "sprites", 0x2000001, 0x800000, 0x847d5c7d, "a2ce03f6302edf81f2645de9ec61df1a281ddd78"),
    chip("264-c7.c7", "sprites", 0x3000000, 0x800000, 0x231d681e, "87836e64dc816f8bf1c834641535ea96baacc024"),
    chip("264-c8.c8", "sprites", 0x3000001, 0x800000, 0xc5edb5c4, "253378c8739daa5da4edb15eff7050820b2b3755"),
];

#[rustfmt::skip]
const SET_S1945P: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("254-p1.p1", "maincpu", 0x0000000, 0x100000, 0xff8efcff, "dcaeaca573385c172ecc43ee6bee355359091893"),
    chip("254-p2.sp2", "maincpu", 0x0100000, 0x400000, 0xefdfd4dd, "254f3e1b546eed788f7ae919be9d1bf9702148ce"),
    chip("254-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x994b4487, "a4e645a3ababa48a8325980ff022e04a8b51b017"),
    chip("254-v1.v1", "adpcma", 0x0000000, 0x400000, 0x844f58fb, "e59544457be9f21481eac8b5a39b9cbb502f252d"),
    chip("254-v2.v2", "adpcma", 0x0400000, 0x400000, 0xd9a248f0, "dd3e0974b753e6f94d0943a002de45668a1b072b"),
    chip("254-v3.v3", "adpcma", 0x0800000, 0x400000, 0x0b0d2d33, "f8e76af42a997f36a40f66b39de00f68afe6a89c"),
    chip("254-v4.v4", "adpcma", 0x0c00000, 0x400000, 0x6d13dc91, "8433513c0b5aea61939068a25ab90efbe3e44116"),
    chip("254-c1.c1", "sprites", 0x0000000, 0x800000, 0xae6fc8ef, "544ccdaee8a4a45cdce9483e30852811d2d5f3cc"),
    chip("254-c2.c2", "sprites", 0x0000001, 0x800000, 0x436fa176, "d70141a91a360a1b1070753086f976608fec38af"),
    chip("254-c3.c3", "sprites", 0x1000000, 0x800000, 0xe53ff2dc, "31f6aaffe28146d574aa72f14f90a9d968f36bc6"),
    chip("254-c4.c4", "sprites", 0x1000001, 0x800000, 0x818672f0, "460c6738d0ee5ae440a23fc1434fab53bbb242b5"),
    chip("254-c5.c5", "sprites", 0x2000000, 0x800000, 0x4580eacd, "feb96eb5e80c9125ddd7836e0939212cd3011c34"),
    chip("254-c6.c6", "sprites", 0x2000001, 0x800000, 0xe34970fc, "6e43e15e27bc914357f977116ab1e2d98711bb21"),
    chip("254-c7.c7", "sprites", 0x3000000, 0x800000, 0xf2323239, "5b3e8dd77474203be010ec7363858d806344a320"),
    chip("254-c8.c8", "sprites", 0x3000001, 0x800000, 0x66848c7d, "24d4ed627940a4cf8129761c1da15556e52e199c"),
];

#[rustfmt::skip]
const SET_SAMSH5SP: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("272-p1.p1", "maincpu", 0x0000000, 0x400000, 0xfb7a6bba, "f68c527208d8a55ca44b0caaa8ab66b3a0ffdfe5"),
    chip("272-p2.sp2", "maincpu", 0x0400000, 0x400000, 0x63492ea6, "6ba946acb62c63ed61a42fe72b7fff3828883bcc"),
    chip("272-m1.m1", "audiocrypt", 0x0000000, 0x080000, 0xadeebf40, "8cbd63dda3fff4de38060405bf70cd9308c9e66e"),
    chip("272-v1.v1", "adpcma", 0x0000000, 0x800000, 0x76a94127, "c3affd7ff1eb02345cfb755962ec173a8ec34acd"),
    chip("272-v2.v2", "adpcma", 0x0800000, 0x800000, 0x4ba507f1, "728d139da3fe8a391fd8be4d24bb7fdd4bf9548a"),
    chip("272-c1.c1", "sprites", 0x0000000, 0x800000, 0x4f97661a, "87f1721bae5ef16bc23c06b05e64686c396413df"),
    chip("272-c2.c2", "sprites", 0x0000001, 0x800000, 0xa3afda4f, "86b475fce0bc0aa04d34e31324e8c7c7c847df19"),
    chip("272-c3.c3", "sprites", 0x1000000, 0x800000, 0x8c3c7502, "6639020a8860d2400308e110d7277cbaf6eccc2a"),
    chip("272-c4.c4", "sprites", 0x1000001, 0x800000, 0x32d5e2e2, "2b5612017152afd7433aaf99951a084ef5ad6bf0"),
    chip("272-c5.c5", "sprites", 0x2000000, 0x800000, 0x6ce085bc, "0432b04a2265c649bba1bbd934dfb425c5d80fb1"),
    chip("272-c6.c6", "sprites", 0x2000001, 0x800000, 0x05c8dc8e, "da45c222893f25495a66bdb302f9b0b1de3c8ae0"),
    chip("272-c7.c7", "sprites", 0x3000000, 0x800000, 0x1417b742, "dfe35eb4bcd022d2f2dc544ccbbb77078f08c0aa"),
    chip("272-c8.c8", "sprites", 0x3000001, 0x800000, 0xd49773cd, "cd8cf3b762d381c1f8f12919579c84a7ef7efb3f"),
];

#[rustfmt::skip]
const SET_SAMSH5SPH: [RomEntry; 17] = {
    let mut inventory = SET_SAMSH5SP;
    inventory[4] = chip("272-p1ca.p1", "maincpu", 0x0000000, 0x400000, 0xc30a08dd, "66864954017c841d7ca8490112c3aa7a71a4da70");
    inventory[5] = chip("272-p2ca.sp2", "maincpu", 0x0400000, 0x400000, 0xbd64a518, "aa259a168930f106377d680db444535411b3bce0");
    inventory
};

#[rustfmt::skip]
const SET_SAMSH5SPHO: [RomEntry; 17] = {
    let mut inventory = SET_SAMSH5SP;
    inventory[4] = chip("272-p1c.p1", "maincpu", 0x0000000, 0x400000, 0x9291794d, "66588ff9b00ffad6508b03423548984e28a3209d");
    inventory[5] = chip("272-p2c.sp2", "maincpu", 0x0400000, 0x400000, 0xfa1a7dd8, "62443dad76d6c1e18f515d7d4ef8e1295a4b7f1d");
    inventory
};

#[rustfmt::skip]
const SET_SAMSHO5: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("270-p1.p1", "maincpu", 0x0000000, 0x400000, 0x4a2a09e6, "2644de02cdab8ccc605488a7c76b8c9cd1d5bcb9"),
    chip("270-p2.sp2", "maincpu", 0x0400000, 0x400000, 0xe0c74c85, "df24a4ee76438e40c2f04a714175a7f85cacdfe0"),
    chip("270-m1.m1", "audiocrypt", 0x0000000, 0x080000, 0x49c9901a, "2623e9765a0eba58fee2de72851e9dc502344a3d"),
    chip("270-v1.v1", "adpcma", 0x0000000, 0x800000, 0x62e434eb, "1985f5e88f8e866f9683b6cea901aa28c04b80bf"),
    chip("270-v2.v2", "adpcma", 0x0800000, 0x800000, 0x180f3c9a, "6d7dc2605ead6e78704efa127e7e0dfe621e2c54"),
    chip("270-c1.c1", "sprites", 0x0000000, 0x800000, 0x14ffffac, "2ccebfdd0c7907679ae95bf6eca85b8d322441e2"),
    chip("270-c2.c2", "sprites", 0x0000001, 0x800000, 0x401f7299, "94e48cdf1682b1250f53c59f3f71d995e928d17b"),
    chip("270-c3.c3", "sprites", 0x1000000, 0x800000, 0x838f0260, "d5c8d3c6e7221d04e0b20882a847752e5ba95635"),
    chip("270-c4.c4", "sprites", 0x1000001, 0x800000, 0x041560a5, "d165e533699f15b1e079c82f97db3542b3a7dd66"),
    chip("270-c5.c5", "sprites", 0x2000000, 0x800000, 0xbd30b52d, "9f8282e684415b4045218cf764ef7d75a70e3240"),
    chip("270-c6.c6", "sprites", 0x2000001, 0x800000, 0x86a69c70, "526732cdb408cf680af9da39057bce6a4dfb5e13"),
    chip("270-c7.c7", "sprites", 0x3000000, 0x800000, 0xd28fbc3c, "a82a6ba6760fad14d9309f9147cb7d80bd6f70fc"),
    chip("270-c8.c8", "sprites", 0x3000001, 0x800000, 0x02c530a6, "7a3fafa6075506c6ef78cc4ec2cb72118ec83cb9"),
];

#[rustfmt::skip]
const SET_SAMSHO5A: [RomEntry; 17] = {
    let mut inventory = SET_SAMSHO5;
    inventory[4] = chip("p1.bin", "maincpu", 0x0000000, 0x400000, 0x7795fffe, "2e74a4dbed553a01f1cb2f3db896375de5f1d212");
    inventory[5] = chip("p2.bin", "maincpu", 0x0400000, 0x400000, 0x2b844fe9, "899fe6457db4a724bdd9c7e4a912eab50a5221d3");
    inventory
};

#[rustfmt::skip]
const SET_SAMSHO5B: [RomEntry; 16] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("ssv-p2.bin", "maincpu", 0x0000000, 0x400000, 0x5023067f, "b1d682fa7d158f19664356a919da6572e8cfeee0"),
    chip("ssv-p1.bin", "maincpu", 0x0400000, 0x400000, 0xb6cbe386, "99c2407361116c2b2c5fe72df53e05c5f99163c1"),
    chip("ssv-s1.bin", "fixed", 0x0000000, 0x020000, 0x70f667d0, "6d7ce62bb77eb215cc22d6c3c677accfd740aa83"),
    chip("ssv-m1.bin", "audiocpu", 0x0000000, 0x020000, 0x18114fb1, "016dc2f328340f3637a9bff373a20973df29f6b8"),
    chip("ssv-v1.bin", "adpcma", 0x0000000, 0x400000, 0xa3609761, "6dce1dbfd228c739b3716ae1cf08fd7f925d8650"),
    chip("ssv-v2.bin", "adpcma", 0x0400000, 0x400000, 0xcbd6ebd5, "00211be3fa32035b0947ac65920ea8acae7bfae2"),
    chip("ssv-v3.bin", "adpcma", 0x0800000, 0x400000, 0x6f1c2703, "8015df3d788cb7926ebbcda64a96964fe102ba27"),
    chip("ssv-v4.bin", "adpcma", 0x0c00000, 0x400000, 0x5020c055, "bd1e68d1b0a47b0e2b365159e210048f8b22823a"),
    chip("ssv-c1.bin", "sprites", 0x0000000, 0x1000000, 0x9c564a01, "99dc8900fd8f56ae04fff72b34ddcaa8abe4c1be"),
    chip("ssv-c2.bin", "sprites", 0x0000001, 0x1000000, 0x4b73b8da, "a8b626de74cf57bbd8c222e8e24c953c9e8680f4"),
    chip("ssv-c3.bin", "sprites", 0x2000000, 0x1000000, 0x029f9bb5, "6296c879aa0bbd22383ceeeac0326805cbc8b4ec"),
    chip("ssv-c4.bin", "sprites", 0x2000001, 0x1000000, 0x75722430, "30594c30a167e75463670249df7744755e39e75b"),
];

#[rustfmt::skip]
const SET_SAMSHO5H: [RomEntry; 17] = {
    let mut inventory = SET_SAMSHO5;
    inventory[4] = chip("270-p1c.p1", "maincpu", 0x0000000, 0x400000, 0xbf956089, "c538289069bf338b9fa7ecc5c9143763dbb776a8");
    inventory[5] = chip("270-p2c.sp2", "maincpu", 0x0400000, 0x400000, 0x943a6b1d, "12bd02fc197456da6ee86f066086094cef0f4bf9");
    inventory
};

#[rustfmt::skip]
const SET_SBP: [RomEntry; 11] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("001-003-02a.u2", "maincpu", 0x0000000, 0x080000, 0xd054d264, "d1b4bc626d000e0679def0545940fa75035921ab"),
    chip("001-003-02b.u2", "fixed", 0x0000000, 0x080000, 0x2fd04b2a, "1acb446704ab56d0a33df7c48855aa8d00fd5a3c"),
    chip("001-003-01b.u1", "audiocpu", 0x0000000, 0x080000, 0x7b1f86f7, "15b6af7f9fbd0f1f6a1ecd912200ca8d0af2da2a"),
    chip("001-003-12a.u12", "adpcma", 0x0000000, 0x400000, 0xc96723b9, "52eec88550781d45f84efbf9b905d7e7912e96fa"),
    chip("001-003-13a.u13", "adpcma", 0x0400000, 0x400000, 0x08c339a5, "badc9510ae243ef2a7877977eb36efa81b1489fe"),
    chip("001-003-03b.u3", "sprites", 0x0000000, 0x200000, 0x44791317, "9e773eb9aae5ee767213bd17348ff8a312e9cb16"),
    chip("001-003-04b.u4", "sprites", 0x0000001, 0x200000, 0xa3a1c0df, "3b1e5be673f7cbb04199a805b0e0de93dad8cb8c"),
];

#[rustfmt::skip]
const SET_SENGOKU3: [RomEntry; 14] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("261-ph1.p1", "maincpu", 0x0100000, 0x200000, 0xe0d4bc0a, "8df366097f224771ca6d1aa5c1691cd46776cd12"),
    chip("261-m1.m1", "audiocpu", 0x0000000, 0x080000, 0x7d501c39, "8e6bcc428f5ac7532d9c9be7e07ad0821461a080"),
    chip("261-v1.v1", "adpcma", 0x0000000, 0x400000, 0x64c30081, "f9ebd20cf59b72e864b7274c1bdb6d99ecaf4595"),
    chip("261-v2.v2", "adpcma", 0x0400000, 0x400000, 0x392a9c47, "7ab90a54089236ca6c3ef1af8e566a8025d38159"),
    chip("261-v3.v3", "adpcma", 0x0800000, 0x400000, 0xc1a7ebe3, "1d7bb481451f5ee0457e954bb5210300182c3c9c"),
    chip("261-v4.v4", "adpcma", 0x0c00000, 0x200000, 0x9000d085, "11157b355ab4eb6627e9f322ed875332d3d77349"),
    chip("261-c1.c1", "sprites", 0x0000000, 0x800000, 0xded84d9c, "d960523b813d4fae06d716298d4e431a5c77a0c5"),
    chip("261-c2.c2", "sprites", 0x0000001, 0x800000, 0xb8eb4348, "619d24312549932959481fa58f43f11c048e1ca5"),
    chip("261-c3.c3", "sprites", 0x1000000, 0x800000, 0x84e2034a, "38ec4ae4b86933a25c9a03799b8cade4b1346401"),
    chip("261-c4.c4", "sprites", 0x1000001, 0x800000, 0x0b45ae53, "a19fb21408ab633aee8bbf38bf43b5e26766b355"),
];

#[rustfmt::skip]
const SET_SENGOKU3A: [RomEntry; 14] = {
    let mut inventory = SET_SENGOKU3;
    inventory[4] = chip("261-pg1.p1", "maincpu", 0x0100000, 0x200000, 0x5b557201, "d01421d1dc80fe7d2a46b9f79c0f344b3c81c1e7");
    inventory
};

#[rustfmt::skip]
const SET_SSIDEKI: [RomEntry; 10] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("052-p1.p1", "maincpu", 0x0000000, 0x080000, 0x9cd97256, "1c780b711137fd79cc81b01941e84f3d59e0071f"),
    chip("052-s1.s1", "fixed", 0x0000000, 0x020000, 0x97689804, "fa8dab3b3353d7115a0368f3fc749950c0186fbc"),
    chip("052-m1.m1", "audiocpu", 0x0000000, 0x020000, 0x49f17d2d, "70971fcf71ae3a6b2e26e7ade8063941fb178ae5"),
    chip("052-v1.v1", "adpcma", 0x0000000, 0x200000, 0x22c097a5, "328c4e6db0a026f54a633cff1443a3f964a8daea"),
    chip("052-c1.c1", "sprites", 0x0000000, 0x200000, 0x53e1c002, "2125b1be379ea7933893ffb1cd65d6c4bf8b03bd"),
    chip("052-c2.c2", "sprites", 0x0000001, 0x200000, 0x776a2d1f, "bca0bac87443e9e78c623d284f6cc96cc9c9098f"),
];

#[rustfmt::skip]
const SET_SVC: [RomEntry; 17] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("269-p1.p1", "maincpu", 0x0000000, 0x400000, 0x38e2005e, "1b902905916a30969282f1399a756e32ff069097"),
    chip("269-p2.p2", "maincpu", 0x0000002, 0x400000, 0x6d13797c, "3cb71a95cea6b006b44cac0f547df88aec0007b7"),
    chip("269-m1.m1", "audiocrypt", 0x0000000, 0x080000, 0xf6819d00, "d3bbe09df502464f104e53501708ac6e2c1832c6"),
    chip("269-v1.v1", "adpcma", 0x0000000, 0x800000, 0xc659b34c, "1931e8111ef43946f68699f8707334c96f753a1e"),
    chip("269-v2.v2", "adpcma", 0x0800000, 0x800000, 0xdd903835, "e58d38950a7a8697bb22a1cc7a371ae6664ae8f9"),
    chip("269-c1r.c1", "sprites", 0x0000000, 0x800000, 0x887b4068, "227cdcf7a10a415f1e3afe7ae97acc9afc2cc8e1"),
    chip("269-c2r.c2", "sprites", 0x0000001, 0x800000, 0x4e8903e4, "31daaa4fd6c23e8f0a8428931c513d97d2eee1bd"),
    chip("269-c3r.c3", "sprites", 0x1000000, 0x800000, 0x7d9c55b0, "1f94a948b3e3c31b3ff05518ef525031a3cb2c62"),
    chip("269-c4r.c4", "sprites", 0x1000001, 0x800000, 0x8acb5bb6, "2c27d6e309646d7b84da85f78c06e4aaa74e844b"),
    chip("269-c5r.c5", "sprites", 0x2000000, 0x800000, 0x097a4157, "54d839f55d27f68c704a94ea3c63c644ffc22ca4"),
    chip("269-c6r.c6", "sprites", 0x2000001, 0x800000, 0xe19df344, "20448add53ab25dd3a8f0b681131ad3b9c68acc9"),
    chip("269-c7r.c7", "sprites", 0x3000000, 0x800000, 0xd8f0340b, "43114af7557361a8903bb8cf8553f602946a9220"),
    chip("269-c8r.c8", "sprites", 0x3000001, 0x800000, 0x2570b71b, "99266e1c2ffcf324793fb5c55325fbc7e6265ac0"),
];

#[rustfmt::skip]
const SET_SVCBOOT: [RomEntry; 19] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("svc-p1.bin", "maincpu", 0x0000000, 0x800000, 0x0348f162, "c313351d68effd92aeb80ed320e4f8c26a3bb53e"),
    chip("svc-s1.bin", "fixed", 0x0010000, 0x020000, 0x70b44df1, "52ae3f264d7b33e94e770e6b2d0cf35a64e7dda4"),
    chip("svc-m1.bin", "audiocpu", 0x0020000, 0x020000, 0x804328c3, "f931636c563b0789d4812033a77b47bf663db43f"),
    chip("svc-v2.bin", "adpcma", 0x0000000, 0x400000, 0xb5097287, "3ba3a9b5624879616382ed40337a3d9c50a0f314"),
    chip("svc-v1.bin", "adpcma", 0x0400000, 0x400000, 0xbd3a391f, "972bf09b75e99a683ee965bec93b0da8f15d72d9"),
    chip("svc-v4.bin", "adpcma", 0x0800000, 0x400000, 0x33fc0b37, "d61017d829f44c7df8795ba10c55c727d9972662"),
    chip("svc-v3.bin", "adpcma", 0x0c00000, 0x400000, 0xaa9849a0, "9539b3356a070a066a89f27c287f316e7367ce2a"),
    chip("svc-c1.bin", "sprites", 0x0000000, 0x800000, 0xa7826b89, "3bbe348ce54b80b56ef032ea532a18ef3cafeb11"),
    chip("svc-c2.bin", "sprites", 0x0000001, 0x800000, 0xed3c2089, "b5d17692f15f5a678c273589fab2e3918711135e"),
    chip("svc-c3.bin", "sprites", 0x1000000, 0x800000, 0x71ed8063, "ea1df9e2e382a8560a06d447421844cc588f43dd"),
    chip("svc-c4.bin", "sprites", 0x1000001, 0x800000, 0x250bde2d, "8c72dcfceef6d022ab4b73ab37cf3ac0c3940c17"),
    chip("svc-c5.bin", "sprites", 0x2000000, 0x800000, 0x9817c082, "1bea9c7220c2b1524896c86841d6d8fd55f5d366"),
    chip("svc-c6.bin", "sprites", 0x2000001, 0x800000, 0x2bc0307f, "8090fa82c46eb503832359093c8cc3cee3141c90"),
    chip("svc-c7.bin", "sprites", 0x3000000, 0x800000, 0x4358d7b9, "9270b58c2abc072a046bedda72f1395df26d0714"),
    chip("svc-c8.bin", "sprites", 0x3000001, 0x800000, 0x366deee5, "d477ad7a5987fd6c7ef2c1680fbb7c884654590e"),
];

#[rustfmt::skip]
const SET_SVCPLUS: [RomEntry; 21] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("svc-p1p.bin", "maincpu", 0x0000000, 0x200000, 0xa194d842, "72b7bfa34a97632b1aa003488e074d766a6c2f08"),
    chip("svc-p2p.bin", "maincpu", 0x0200000, 0x200000, 0x50c0e2b7, "97b396415ab0e692e43ddf371091e5a456712f0a"),
    chip("svc-p3p.bin", "maincpu", 0x0400000, 0x200000, 0x58cdc293, "3c4f2418ec513bcc13ed33a727de11dfb98f7525"),
    chip("svc-s1p.bin", "fixed", 0x0000000, 0x020000, 0x73344711, "04d84c4fe241b9135cd210f8ed8c725f595d11d2"),
    chip("svc-m1.bin", "audiocpu", 0x0020000, 0x020000, 0x804328c3, "f931636c563b0789d4812033a77b47bf663db43f"),
    chip("svc-v2.bin", "adpcma", 0x0000000, 0x400000, 0xb5097287, "3ba3a9b5624879616382ed40337a3d9c50a0f314"),
    chip("svc-v1.bin", "adpcma", 0x0400000, 0x400000, 0xbd3a391f, "972bf09b75e99a683ee965bec93b0da8f15d72d9"),
    chip("svc-v4.bin", "adpcma", 0x0800000, 0x400000, 0x33fc0b37, "d61017d829f44c7df8795ba10c55c727d9972662"),
    chip("svc-v3.bin", "adpcma", 0x0c00000, 0x400000, 0xaa9849a0, "9539b3356a070a066a89f27c287f316e7367ce2a"),
    chip("svc-c1.bin", "sprites", 0x0000000, 0x800000, 0xa7826b89, "3bbe348ce54b80b56ef032ea532a18ef3cafeb11"),
    chip("svc-c2.bin", "sprites", 0x0000001, 0x800000, 0xed3c2089, "b5d17692f15f5a678c273589fab2e3918711135e"),
    chip("svc-c3.bin", "sprites", 0x1000000, 0x800000, 0x71ed8063, "ea1df9e2e382a8560a06d447421844cc588f43dd"),
    chip("svc-c4.bin", "sprites", 0x1000001, 0x800000, 0x250bde2d, "8c72dcfceef6d022ab4b73ab37cf3ac0c3940c17"),
    chip("svc-c5.bin", "sprites", 0x2000000, 0x800000, 0x9817c082, "1bea9c7220c2b1524896c86841d6d8fd55f5d366"),
    chip("svc-c6.bin", "sprites", 0x2000001, 0x800000, 0x2bc0307f, "8090fa82c46eb503832359093c8cc3cee3141c90"),
    chip("svc-c7.bin", "sprites", 0x3000000, 0x800000, 0x4358d7b9, "9270b58c2abc072a046bedda72f1395df26d0714"),
    chip("svc-c8.bin", "sprites", 0x3000001, 0x800000, 0x366deee5, "d477ad7a5987fd6c7ef2c1680fbb7c884654590e"),
];

#[rustfmt::skip]
const SET_SVCPLUSA: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("svc-p1pl.bin", "maincpu", 0x0000000, 0x200000, 0x16b44144, "5eab530274b1b6f480a39a86c199da524cddfccc"),
    chip("svc-p2pl.bin", "maincpu", 0x0200000, 0x400000, 0x7231ace2, "d2f13ddd5d3ee29b4b9824e8663f7ee0241f30cf"),
    chip("svc-s1pl.bin", "fixed", 0x0010000, 0x020000, 0xca3c735e, "aebd15253c90432a2e0a4c40f37110c1e2176ee4"),
    chip("svc-m1.bin", "audiocpu", 0x0020000, 0x020000, 0x804328c3, "f931636c563b0789d4812033a77b47bf663db43f"),
    chip("svc-v2.bin", "adpcma", 0x0000000, 0x400000, 0xb5097287, "3ba3a9b5624879616382ed40337a3d9c50a0f314"),
    chip("svc-v1.bin", "adpcma", 0x0400000, 0x400000, 0xbd3a391f, "972bf09b75e99a683ee965bec93b0da8f15d72d9"),
    chip("svc-v4.bin", "adpcma", 0x0800000, 0x400000, 0x33fc0b37, "d61017d829f44c7df8795ba10c55c727d9972662"),
    chip("svc-v3.bin", "adpcma", 0x0c00000, 0x400000, 0xaa9849a0, "9539b3356a070a066a89f27c287f316e7367ce2a"),
    chip("svc-c1.bin", "sprites", 0x0000000, 0x800000, 0xa7826b89, "3bbe348ce54b80b56ef032ea532a18ef3cafeb11"),
    chip("svc-c2.bin", "sprites", 0x0000001, 0x800000, 0xed3c2089, "b5d17692f15f5a678c273589fab2e3918711135e"),
    chip("svc-c3.bin", "sprites", 0x1000000, 0x800000, 0x71ed8063, "ea1df9e2e382a8560a06d447421844cc588f43dd"),
    chip("svc-c4.bin", "sprites", 0x1000001, 0x800000, 0x250bde2d, "8c72dcfceef6d022ab4b73ab37cf3ac0c3940c17"),
    chip("svc-c5.bin", "sprites", 0x2000000, 0x800000, 0x9817c082, "1bea9c7220c2b1524896c86841d6d8fd55f5d366"),
    chip("svc-c6.bin", "sprites", 0x2000001, 0x800000, 0x2bc0307f, "8090fa82c46eb503832359093c8cc3cee3141c90"),
    chip("svc-c7.bin", "sprites", 0x3000000, 0x800000, 0x4358d7b9, "9270b58c2abc072a046bedda72f1395df26d0714"),
    chip("svc-c8.bin", "sprites", 0x3000001, 0x800000, 0x366deee5, "d477ad7a5987fd6c7ef2c1680fbb7c884654590e"),
];

#[rustfmt::skip]
const SET_SVCSPLUS: [RomEntry; 20] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("svc-p1sp.bin", "maincpu", 0x0000000, 0x400000, 0x2601902f, "202348a13c6480f7de37a3ee983823838822fc98"),
    chip("svc-p2sp.bin", "maincpu", 0x0400000, 0x400000, 0x0ca13305, "ac8fbca71b754acbcdd11802161a62ae1cf32d88"),
    chip("svc-s1sp.bin", "fixed", 0x0000000, 0x020000, 0x233d6439, "369024c7a2405c3144c14ac016c07c3dc0f44187"),
    chip("svc-m1.bin", "audiocpu", 0x0020000, 0x020000, 0x804328c3, "f931636c563b0789d4812033a77b47bf663db43f"),
    chip("svc-v2.bin", "adpcma", 0x0000000, 0x400000, 0xb5097287, "3ba3a9b5624879616382ed40337a3d9c50a0f314"),
    chip("svc-v1.bin", "adpcma", 0x0400000, 0x400000, 0xbd3a391f, "972bf09b75e99a683ee965bec93b0da8f15d72d9"),
    chip("svc-v4.bin", "adpcma", 0x0800000, 0x400000, 0x33fc0b37, "d61017d829f44c7df8795ba10c55c727d9972662"),
    chip("svc-v3.bin", "adpcma", 0x0c00000, 0x400000, 0xaa9849a0, "9539b3356a070a066a89f27c287f316e7367ce2a"),
    chip("svc-c1.bin", "sprites", 0x0000000, 0x800000, 0xa7826b89, "3bbe348ce54b80b56ef032ea532a18ef3cafeb11"),
    chip("svc-c2.bin", "sprites", 0x0000001, 0x800000, 0xed3c2089, "b5d17692f15f5a678c273589fab2e3918711135e"),
    chip("svc-c3.bin", "sprites", 0x1000000, 0x800000, 0x71ed8063, "ea1df9e2e382a8560a06d447421844cc588f43dd"),
    chip("svc-c4.bin", "sprites", 0x1000001, 0x800000, 0x250bde2d, "8c72dcfceef6d022ab4b73ab37cf3ac0c3940c17"),
    chip("svc-c5.bin", "sprites", 0x2000000, 0x800000, 0x9817c082, "1bea9c7220c2b1524896c86841d6d8fd55f5d366"),
    chip("svc-c6.bin", "sprites", 0x2000001, 0x800000, 0x2bc0307f, "8090fa82c46eb503832359093c8cc3cee3141c90"),
    chip("svc-c7.bin", "sprites", 0x3000000, 0x800000, 0x4358d7b9, "9270b58c2abc072a046bedda72f1395df26d0714"),
    chip("svc-c8.bin", "sprites", 0x3000001, 0x800000, 0x366deee5, "d477ad7a5987fd6c7ef2c1680fbb7c884654590e"),
];

#[rustfmt::skip]
const SET_ZUPAPA: [RomEntry; 9] = [
    SYSTEM[0], SYSTEM[1], SYSTEM[2], SYSTEM[3],
    chip("070-p1.p1", "maincpu", 0x0000000, 0x100000, 0x5a96203e, "49cddec9ca6cc51e5ecf8a34e447a23e1f8a15a1"),
    chip("070-epr.m1", "audiocpu", 0x0000000, 0x020000, 0x5a3b3191, "fa9a9930e18c64e598841fb344c4471d3d2c1964"),
    chip("070-v1.v1", "adpcma", 0x0000000, 0x200000, 0xd3a7e1ff, "4a4a227e10f4af58168f6c26011ea1d414253f92"),
    chip("070-c1.c1", "sprites", 0x0000000, 0x800000, 0xf8ad02d8, "9be54532332a8e963ec35ff1e518947bb11ebade"),
    chip("070-c2.c2", "sprites", 0x0000001, 0x800000, 0x70156dde, "06286bf043d50199b47df9a76ca91f39cb28cb90"),
];

/// Supplemental inventory, excluded from the runnable MVS catalog.
#[rustfmt::skip]
pub static AUDIT_ONLY: &[MachineMetadata] = &[
    cartridge("bangbead", "Bang Bead", "2000", "Visco", None, &SET_BANGBEAD),
    cartridge("ct2k3sa", "Crouching Tiger Hidden Dragon 2003 Super Plus (hack of The King of Fighters 2001, alternate)", "2003", "bootleg (Phenixsoft)", Some("kof2001"), &SET_CT2K3SA),
    cartridge("ct2k3sp", "Crouching Tiger Hidden Dragon 2003 Super Plus (hack of The King of Fighters 2001)", "2003", "bootleg (Phenixsoft)", Some("kof2001"), &SET_CT2K3SP),
    cartridge("cthd2003", "Crouching Tiger Hidden Dragon 2003 (hack of The King of Fighters 2001)", "2003", "bootleg (Phenixsoft)", Some("kof2001"), &SET_CTHD2003),
    cartridge("fatfury2", "Fatal Fury 2 / Garou Densetsu 2 - Arata-naru Tatakai (NGM-047 ~ NGH-047)", "1992", "SNK", None, &SET_FATFURY2),
    cartridge("ganryu", "Ganryu / Musashi Ganryuki", "1999", "Visco", None, &SET_GANRYU),
    cartridge("garou", "Garou - Mark of the Wolves (NGM-2530)", "1999", "SNK", None, &SET_GAROU),
    cartridge("garoubl", "Garou - Mark of the Wolves (bootleg)", "1999", "bootleg", Some("garou"), &SET_GAROUBL),
    cartridge("garouh", "Garou - Mark of the Wolves (NGM-2530 ~ NGH-2530)", "1999", "SNK", Some("garou"), &SET_GAROUH),
    cartridge("garouha", "Garou - Mark of the Wolves (NGH-2530)", "1999", "SNK", Some("garou"), &SET_GAROUHA),
    cartridge("jockeygp", "Jockey Grand Prix (set 1)", "2001", "Sun Amusement / BrezzaSoft", None, &SET_JOCKEYGP),
    cartridge("jockeygpa", "Jockey Grand Prix (set 2)", "2001", "Sun Amusement / BrezzaSoft", Some("jockeygp"), &SET_JOCKEYGPA),
    cartridge("kf10thep", "The King of Fighters 10th Anniversary Extra Plus (bootleg of The King of Fighters 2002)", "2005", "bootleg", Some("kof2002"), &SET_KF10THEP),
    cartridge("kf2k2mp", "The King of Fighters 2002 Magic Plus (bootleg)", "2002", "bootleg", Some("kof2002"), &SET_KF2K2MP),
    cartridge("kf2k2mp2", "The King of Fighters 2002 Magic Plus II (bootleg)", "2002", "bootleg", Some("kof2002"), &SET_KF2K2MP2),
    cartridge("kf2k2pla", "The King of Fighters 2002 Plus (bootleg set 2)", "2002", "bootleg", Some("kof2002"), &SET_KF2K2PLA),
    cartridge("kf2k2pls", "The King of Fighters 2002 Plus (bootleg set 1)", "2002", "bootleg", Some("kof2002"), &SET_KF2K2PLS),
    cartridge("kf2k3bl", "The King of Fighters 2003 (bootleg set 1)", "2003", "bootleg", Some("kof2003"), &SET_KF2K3BL),
    cartridge("kf2k3bla", "The King of Fighters 2003 (bootleg set 2)", "2003", "bootleg", Some("kof2003"), &SET_KF2K3BLA),
    cartridge("kf2k3pl", "The King of Fighters 2004 Plus / Hero (bootleg of The King of Fighters 2003)", "2003", "bootleg", Some("kof2003"), &SET_KF2K3PL),
    cartridge("kf2k3upl", "The King of Fighters 2004 Ultra Plus (bootleg of The King of Fighters 2003)", "2003", "bootleg", Some("kof2003"), &SET_KF2K3UPL),
    cartridge("kf2k5uni", "The King of Fighters 10th Anniversary 2005 Unique (bootleg of The King of Fighters 2002)", "2004", "bootleg", Some("kof2002"), &SET_KF2K5UNI),
    cartridge("kof10th", "The King of Fighters 10th Anniversary (bootleg of The King of Fighters 2002)", "2002", "bootleg", Some("kof2002"), &SET_KOF10TH),
    cartridge("kof2000", "The King of Fighters 2000 (NGM-2570 ~ NGH-2570)", "2000", "SNK", None, &SET_KOF2000),
    cartridge("kof2000n", "The King of Fighters 2000 (not encrypted)", "2000", "SNK", Some("kof2000"), &SET_KOF2000N),
    cartridge("kof2001", "The King of Fighters 2001 (NGM-262?)", "2001", "Eolith / SNK", None, &SET_KOF2001),
    cartridge("kof2001h", "The King of Fighters 2001 (NGH-2621)", "2001", "Eolith / SNK", Some("kof2001"), &SET_KOF2001H),
    cartridge("kof2002", "The King of Fighters 2002 (NGM-2650 ~ NGH-2650)", "2002", "Eolith / Playmore", None, &SET_KOF2002),
    cartridge("kof2002b", "The King of Fighters 2002 (bootleg)", "2002", "bootleg", Some("kof2002"), &SET_KOF2002B),
    cartridge("kof2003", "The King of Fighters 2003 (NGM-2710, Export)", "2003", "SNK Playmore", None, &SET_KOF2003),
    cartridge("kof2003h", "The King of Fighters 2003 (NGH-2710)", "2003", "SNK Playmore", Some("kof2003"), &SET_KOF2003H),
    cartridge("kof2k4se", "The King of Fighters Special Edition 2004 (bootleg of The King of Fighters 2002)", "2004", "bootleg", Some("kof2002"), &SET_KOF2K4SE),
    cartridge("kof97oro", "The King of Fighters '97 Chongchu Jianghu Plus 2003 (bootleg)", "1997", "bootleg", Some("kof97"), &SET_KOF97ORO),
    cartridge("kof98a", "The King of Fighters '98 - The Slugfest / King of Fighters '98 - Dream Match Never Ends (NGM-2420, alt board)", "1998", "SNK", Some("kof98"), &SET_KOF98A),
    cartridge("kof98k", "The King of Fighters '98 - The Slugfest / King of Fighters '98 - Dream Match Never Ends (Korean board, set 1)", "1998", "SNK", Some("kof98"), &SET_KOF98K),
    cartridge("kof98ka", "The King of Fighters '98 - The Slugfest / King of Fighters '98 - Dream Match Never Ends (Korean board, set 2)", "1998", "SNK", Some("kof98"), &SET_KOF98KA),
    cartridge("kof99", "The King of Fighters '99 - Millennium Battle (NGM-2510)", "1999", "SNK", None, &SET_KOF99),
    cartridge("kof99e", "The King of Fighters '99 - Millennium Battle (earlier)", "1999", "SNK", Some("kof99"), &SET_KOF99E),
    cartridge("kof99h", "The King of Fighters '99 - Millennium Battle (NGH-2510)", "1999", "SNK", Some("kof99"), &SET_KOF99H),
    cartridge("kof99k", "The King of Fighters '99 - Millennium Battle (Korean release)", "1999", "SNK", Some("kof99"), &SET_KOF99K),
    cartridge("kof99ka", "The King of Fighters '99 - Millennium Battle (Korean release, non-encrypted program)", "1999", "SNK", Some("kof99"), &SET_KOF99KA),
    cartridge("kog", "King of Gladiator (bootleg of The King of Fighters '97)", "1997", "bootleg", Some("kof97"), &SET_KOG),
    cartridge("lans2004", "Lansquenet 2004 (bootleg of Shock Troopers - 2nd Squad)", "1998", "bootleg", Some("shocktr2"), &SET_LANS2004),
    cartridge("matrim", "Matrimelee / Shin Gouketsuji Ichizoku Toukon (NGM-2660 ~ NGH-2660)", "2003", "Noise Factory / Atlus", None, &SET_MATRIM),
    cartridge("matrimbl", "Matrimelee / Shin Gouketsuji Ichizoku Toukon (bootleg)", "2003", "bootleg", Some("matrim"), &SET_MATRIMBL),
    cartridge("ms4plus", "Metal Slug 4 Plus (bootleg)", "2002", "bootleg", Some("mslug4"), &SET_MS4PLUS),
    cartridge("ms5plus", "Metal Slug 5 Plus (bootleg)", "2003", "bootleg", Some("mslug5"), &SET_MS5PLUS),
    cartridge("mslug3", "Metal Slug 3 (NGM-2560)", "2000", "SNK", None, &SET_MSLUG3),
    cartridge("mslug3a", "Metal Slug 3 (NGM-2560, earlier)", "2000", "SNK", Some("mslug3"), &SET_MSLUG3A),
    cartridge("mslug3b6", "Metal Slug 6 (bootleg of Metal Slug 3)", "2000", "bootleg", Some("mslug3"), &SET_MSLUG3B6),
    cartridge("mslug3h", "Metal Slug 3 (NGH-2560)", "2000", "SNK", Some("mslug3"), &SET_MSLUG3H),
    cartridge("mslug4", "Metal Slug 4 (NGM-2630)", "2002", "Mega / Noise Factory / Playmore", None, &SET_MSLUG4),
    cartridge("mslug4h", "Metal Slug 4 (NGH-2630)", "2002", "Mega / Noise Factory / Playmore", Some("mslug4"), &SET_MSLUG4H),
    cartridge("mslug5", "Metal Slug 5 (NGM-2680)", "2003", "SNK Playmore", None, &SET_MSLUG5),
    cartridge("mslug5b", "Metal Slug 5 (bootleg)", "2003", "bootleg", Some("mslug5"), &SET_MSLUG5B),
    cartridge("mslug5h", "Metal Slug 5 (NGH-2680)", "2003", "SNK Playmore", Some("mslug5"), &SET_MSLUG5H),
    cartridge("mslugx", "Metal Slug X - Super Vehicle-001 (NGM-2500 ~ NGH-2500)", "1999", "SNK", None, &SET_MSLUGX),
    cartridge("nitd", "Nightmare in the Dark", "2000", "Eleven / Gavaking", None, &SET_NITD),
    cartridge("pnyaa", "Pochi and Nyaa (Ver 2.02)", "2003", "Aiky / Taito", None, &SET_PNYAA),
    cartridge("pnyaaa", "Pochi and Nyaa (Ver 2.00)", "2003", "Aiky / Taito", Some("pnyaa"), &SET_PNYAAA),
    cartridge("preisle2", "Prehistoric Isle 2", "1999", "Yumekobo / Saurus", None, &SET_PREISLE2),
    cartridge("rotd", "Rage of the Dragons (NGM-2640?)", "2002", "Evoga / Playmore", None, &SET_ROTD),
    cartridge("rotdh", "Rage of the Dragons (NGH-2640?)", "2002", "Evoga / Playmore", Some("rotd"), &SET_ROTDH),
    cartridge("s1945p", "Strikers 1945 Plus", "1999", "Psikyo", None, &SET_S1945P),
    cartridge("samsh5sp", "Samurai Shodown V Special / Samurai Spirits Zero Special (NGM-2720)", "2004", "Yuki Enterprise / SNK Playmore", None, &SET_SAMSH5SP),
    cartridge("samsh5sph", "Samurai Shodown V Special / Samurai Spirits Zero Special (NGH-2720, 2nd release, less censored)", "2004", "Yuki Enterprise / SNK Playmore", Some("samsh5sp"), &SET_SAMSH5SPH),
    cartridge("samsh5spho", "Samurai Shodown V Special / Samurai Spirits Zero Special (NGH-2720, 1st release, censored)", "2004", "Yuki Enterprise / SNK Playmore", Some("samsh5sp"), &SET_SAMSH5SPHO),
    cartridge("samsho5", "Samurai Shodown V / Samurai Spirits Zero (NGM-2700, set 1)", "2003", "Yuki Enterprise / SNK Playmore", None, &SET_SAMSHO5),
    cartridge("samsho5a", "Samurai Shodown V / Samurai Spirits Zero (NGM-2700, set 2)", "2003", "Yuki Enterprise / SNK Playmore", Some("samsho5"), &SET_SAMSHO5A),
    cartridge("samsho5b", "Samurai Shodown V / Samurai Spirits Zero (bootleg)", "2003", "bootleg", Some("samsho5"), &SET_SAMSHO5B),
    cartridge("samsho5h", "Samurai Shodown V / Samurai Spirits Zero (NGH-2700)", "2003", "Yuki Enterprise / SNK Playmore", Some("samsho5"), &SET_SAMSHO5H),
    cartridge("sbp", "Super Bubble Pop", "2004", "Vektorlogic", None, &SET_SBP),
    cartridge("sengoku3", "Sengoku 3 / Sengoku Densho 2001 (set 1)", "2001", "Noise Factory / SNK", None, &SET_SENGOKU3),
    cartridge("sengoku3a", "Sengoku 3 / Sengoku Densho 2001 (set 2)", "2001", "Noise Factory / SNK", Some("sengoku3"), &SET_SENGOKU3A),
    cartridge("ssideki", "Super Sidekicks / Tokuten Ou", "1992", "SNK", None, &SET_SSIDEKI),
    cartridge("svc", "SNK vs. Capcom - SVC Chaos (NGM-2690 ~ NGH-2690)", "2003", "Playmore / Capcom", None, &SET_SVC),
    cartridge("svcboot", "SNK vs. Capcom - SVC Chaos (bootleg)", "2003", "bootleg", Some("svc"), &SET_SVCBOOT),
    cartridge("svcplus", "SNK vs. Capcom - SVC Chaos Plus (bootleg set 1)", "2003", "bootleg", Some("svc"), &SET_SVCPLUS),
    cartridge("svcplusa", "SNK vs. Capcom - SVC Chaos Plus (bootleg set 2)", "2003", "bootleg", Some("svc"), &SET_SVCPLUSA),
    cartridge("svcsplus", "SNK vs. Capcom - SVC Chaos Super Plus (bootleg)", "2003", "bootleg", Some("svc"), &SET_SVCSPLUS),
    cartridge("zupapa", "Zupapa!", "2001", "SNK", None, &SET_ZUPAPA),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_chip_identities_for_each_cartridge() {
        let mut names = std::collections::HashSet::new();
        for m in AUDIT_ONLY {
            assert!(names.insert(m.short_name));
            assert_eq!(m.rom_of, Some("neogeo"));
            assert!(m.roms.iter().any(|chip| chip.region == "maincpu"));
            assert!(m.roms.iter().any(|chip| chip.region == "sprites"));
            for chip in m.roms {
                let hash = chip.sha1.unwrap();
                assert!(chip.size > 0 && !chip.optional);
                assert_eq!(hash.len(), 40);
                assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
            }
        }
    }

    #[test]
    #[ignore = "requires local MVS archives in RMAME_ROMPATH"]
    fn audit_local_inventory() {
        let loader =
            rmame_core::RomSetLoader::from_rompath_str(&std::env::var("RMAME_ROMPATH").unwrap());
        for m in AUDIT_ONLY {
            let report = loader.audit(m);
            assert!(report.is_ok(), "{report:?}");
        }
    }
}
