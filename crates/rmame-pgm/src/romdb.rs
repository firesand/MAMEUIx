//! PGM motherboard BIOS and the CAVE / DoDonPachi series on PGM.
//! Chip identities, sizes and relationships follow MAME 0.289 -listxml.
//! Choose the default V2 BIOS where the board has a BIOS selector. Undumped
//! devices have no chip data to audit. A verified set does not imply execution.

use RomLoadMode::{Linear, Load16WordSwap};
use rmame_core::{MachineMetadata, PlatformKind, RomEntry, RomLoadMode};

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

#[rustfmt::skip]
const PGM: [RomEntry; 3] = [
    chip("maincpu", 0x000000, 0x020000, Load16WordSwap, "pgm_p02s.u20", 0x78c15fa2, "885a6558e022602cc6f482ac9667ba9f61e75092"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("ics", 0x000000, 0x200000, Linear, "pgm_m01s.rom", 0x45ae7159, "d3ed3ff3464557fd0df6b069b2e431528b0ebfa8"),
];

#[rustfmt::skip]
const DDP2: [RomEntry; 11] = [
    chip("maincpu", 0x000000, 0x020000, Load16WordSwap, "pgm_p02s.u20", 0x78c15fa2, "885a6558e022602cc6f482ac9667ba9f61e75092"),
    chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v102.u8", 0x5a9ea040, "51eaec46c368f7cfc5245e64896092f52b1193e0"),
    chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_world.bin", 0x3654e20b, "e00ef1d51efe66354e3eaf4750d9d819c74ddfbf"),
    chip("user1", 0x000000, 0x020000, Linear, "v100_210.u23", 0x06c3dd29, "20c9479f158467fc2037dcf162b6c6be18c91d46"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x800000, Linear, "pgm_t1300.u21", 0xe748f0cb, "5843bee3a17c33648ce904af2b98c6a90aff7393"),
    chip("igs023:sprcol", 0x000000, 0x800000, Linear, "pgm_a1300.u1", 0xfc87a405, "115c21ecc56997652e527c92654076870bc9fa51"),
    chip("igs023:sprcol", 0x800000, 0x800000, Linear, "pgm_a1301.u2", 0x0c8520da, "390317857ae5baa94a4cc042874b00a811f06a63"),
    chip("igs023:sprmask", 0x000000, 0x800000, Linear, "pgm_b1300.u7", 0xef646604, "d737ff513792962f18df88c2caa9dd71de449079"),
    chip("ics", 0x000000, 0x200000, Linear, "pgm_m01s.rom", 0x45ae7159, "d3ed3ff3464557fd0df6b069b2e431528b0ebfa8"),
    chip("ics", 0x400000, 0x400000, Linear, "pgm_m1300.u5", 0x82d4015d, "d4cdc1aec1c97cf23ff7a20ccaad822962e66ffa"),
];

#[rustfmt::skip]
const DDP2100: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v100_u8.u8", 0x0c8aa8ea, "57e33224622607a1df8daabf26ba063cf8a6d3fc");
    chips
};

#[rustfmt::skip]
const DDP2100C: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v100_u8.u8", 0x0c8aa8ea, "57e33224622607a1df8daabf26ba063cf8a6d3fc");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_china.bin", 0x8c566319, "bb001d8ada56bf446f9ab88e00936501652daf11");
    chips
};

#[rustfmt::skip]
const DDP2100HK: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v100_u8.u8", 0x0c8aa8ea, "57e33224622607a1df8daabf26ba063cf8a6d3fc");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_hong_kong.bin", 0xa7d1cace, "b9391da52c8234ca0182484f33b5242827c51c76");
    chips
};

#[rustfmt::skip]
const DDP2100J: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v100_u8.u8", 0x0c8aa8ea, "57e33224622607a1df8daabf26ba063cf8a6d3fc");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_japan.bin", 0x742d34d2, "4491c08f3cefef2933ad5a741f4bb05cc2f3e1a0");
    chips
};

#[rustfmt::skip]
const DDP2100K: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v100_u8.u8", 0x0c8aa8ea, "57e33224622607a1df8daabf26ba063cf8a6d3fc");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_korea.bin", 0xe5a81c17, "cfe4e28a44a1b3a5c1c9e303941b335dbde7dd8d");
    chips
};

#[rustfmt::skip]
const DDP2100T: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v100_u8.u8", 0x0c8aa8ea, "57e33224622607a1df8daabf26ba063cf8a6d3fc");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_taiwan.bin", 0x1dd34bdc, "4f2ee38ee37d5cc63b2a63ef51bd392e4f18d836");
    chips
};

#[rustfmt::skip]
const DDP2101: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v101_16m.u8", 0x5e5786fd, "c6fc2956b5dc6a97c0d7d808a8c58aa21fa023b9");
    chips
};

#[rustfmt::skip]
const DDP2101C: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v101_16m.u8", 0x5e5786fd, "c6fc2956b5dc6a97c0d7d808a8c58aa21fa023b9");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_china.bin", 0x8c566319, "bb001d8ada56bf446f9ab88e00936501652daf11");
    chips
};

#[rustfmt::skip]
const DDP2101HK: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v101_16m.u8", 0x5e5786fd, "c6fc2956b5dc6a97c0d7d808a8c58aa21fa023b9");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_hong_kong.bin", 0xa7d1cace, "b9391da52c8234ca0182484f33b5242827c51c76");
    chips
};

#[rustfmt::skip]
const DDP2101J: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v101_16m.u8", 0x5e5786fd, "c6fc2956b5dc6a97c0d7d808a8c58aa21fa023b9");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_japan.bin", 0x742d34d2, "4491c08f3cefef2933ad5a741f4bb05cc2f3e1a0");
    chips
};

#[rustfmt::skip]
const DDP2101K: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v101_16m.u8", 0x5e5786fd, "c6fc2956b5dc6a97c0d7d808a8c58aa21fa023b9");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_korea.bin", 0xe5a81c17, "cfe4e28a44a1b3a5c1c9e303941b335dbde7dd8d");
    chips
};

#[rustfmt::skip]
const DDP2101T: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "v101_16m.u8", 0x5e5786fd, "c6fc2956b5dc6a97c0d7d808a8c58aa21fa023b9");
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_taiwan.bin", 0x1dd34bdc, "4f2ee38ee37d5cc63b2a63ef51bd392e4f18d836");
    chips
};

#[rustfmt::skip]
const DDP2C: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_china.bin", 0x8c566319, "bb001d8ada56bf446f9ab88e00936501652daf11");
    chips
};

#[rustfmt::skip]
const DDP2HK: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_hong_kong.bin", 0xa7d1cace, "b9391da52c8234ca0182484f33b5242827c51c76");
    chips
};

#[rustfmt::skip]
const DDP2J: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_japan.bin", 0x742d34d2, "4491c08f3cefef2933ad5a741f4bb05cc2f3e1a0");
    chips
};

#[rustfmt::skip]
const DDP2K: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_korea.bin", 0xe5a81c17, "cfe4e28a44a1b3a5c1c9e303941b335dbde7dd8d");
    chips
};

#[rustfmt::skip]
const DDP2T: [RomEntry; 11] = {
    let mut chips = DDP2;
    chips[2] = chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_taiwan.bin", 0x1dd34bdc, "4f2ee38ee37d5cc63b2a63ef51bd392e4f18d836");
    chips
};

#[rustfmt::skip]
const DDP3: [RomEntry; 10] = [
    chip("maincpu", 0x000000, 0x080000, Load16WordSwap, "ddp3_bios.u37", 0xb3cc5c8f, "02d9511cf71e4a0d6ca8fd9a1ef2c79b0d001824"),
    chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "ddp3_v101_16m.u36", 0xfba2180e, "59c1a76243e587c07215c8a76649401ef0bff7c7"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x800000, Linear, "cave_t04401w064.u19", 0x3a95f19c, "fd3c47cf0b8b1e20c6bec4be68a089fc8bbf4dbe"),
    chip("igs023:sprcol", 0x000000, 0x800000, Linear, "cave_a04401w064.u7", 0xed229794, "1cf1863495a18c7c7d277a9be43ec116b00960b0"),
    chip("igs023:sprcol", 0x800000, 0x800000, Linear, "cave_a04402w064.u8", 0x752167b0, "c33c3398dd8e479c9d5bd348924958a6aecbf0fc"),
    chip("igs023:sprmask", 0x000000, 0x800000, Linear, "cave_b04401w064.u1", 0x17731c9d, "0e0aa0ec01035323985ac8e08228a0fd6edf6689"),
    chip("ics", 0x000000, 0x200000, Linear, "pgm_m01s.rom", 0x45ae7159, "d3ed3ff3464557fd0df6b069b2e431528b0ebfa8"),
    chip("ics", 0x400000, 0x400000, Linear, "cave_m04401b032.u17", 0x5a0dbd76, "06ab202f6bd5ebfb35b9d8cc7a8fb83ec8840659"),
    chip("sram", 0x000000, 0x020000, Linear, "ddp3_defaults.nv", 0x571e96c0, "348940c77ca348213331b85b9b1d3aabb96a528a"),
];

#[rustfmt::skip]
const DDPDOJ: [RomEntry; 10] = {
    let mut chips = DDP3;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "ddp3_v101.u36", 0x195b5c1e, "f18d791c034b0a3d85888a92fb5d326ee3deb04f");
    chips
};

#[rustfmt::skip]
const DDPDOJA: [RomEntry; 10] = {
    let mut chips = DDP3;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "ddp3_d_d_1_0.u36", 0x5d3f85ba, "4c24ea206140863d456179750366921442e1d2b8");
    chips
};

#[rustfmt::skip]
const DDPDOJB: [RomEntry; 10] = {
    let mut chips = DDP3;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "dd_v100.u36", 0x7da0c1e4, "aca2fe35ba0ab3628900fa2aba2d22fc4fd7046d");
    chips
};

#[rustfmt::skip]
const DDPDOJBLK: [RomEntry; 10] = {
    let mut chips = DDP3;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "ddb10_10_8_434f.u45", 0xd21561db, "66a0103bc5f17b28736b562e32807271a5afa261");
    chips[9] = chip("sram", 0x000000, 0x020000, Linear, "ddp3blk_defaults.nv", 0xc2282720, "80b7662a7577883dabd043b6500ae244379047c2");
    chips
};

#[rustfmt::skip]
const DDPDOJBLKA: [RomEntry; 10] = {
    let mut chips = DDP3;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "ddb_1dot.u45", 0x265f26cd, "91abc7fc4722f3d01d76a4c1ae14c4132e4e576c");
    chips[9] = chip("sram", 0x000000, 0x020000, Linear, "ddp3blk_defaults.nv", 0xa1651904, "5b80d3c4c764895c40953a66161d4dd84f742604");
    chips
};

#[rustfmt::skip]
const DDPDOJBLKB: [RomEntry; 10] = {
    let mut chips = DDP3;
    chips[1] = chip("maincpu", 0x100000, 0x200000, Load16WordSwap, "ddb10.u45", 0x72b35510, "9a432e5e1ebe61aafd737b6acc905653e5af0d38");
    chips[9] = chip("sram", 0x000000, 0x020000, Linear, "ddp3blk_defaults.nv", 0xa1651904, "5b80d3c4c764895c40953a66161d4dd84f742604");
    chips
};

#[rustfmt::skip]
const DDPDOJBLKBL: [RomEntry; 10] = [
    chip("maincpu", 0x000000, 0x020000, Load16WordSwap, "pgm_p02s.u20", 0x78c15fa2, "885a6558e022602cc6f482ac9667ba9f61e75092"),
    chip("maincpu", 0x100000, 0x400000, Load16WordSwap, "ddp_doj_u1.bin", 0xeb4ab06a, "187c37e5319395e36a1cf3626b53e08df615cc0c"),
    chip("prot", 0x000000, 0x004000, Linear, "kovsh_v100_china.asic", 0x0f09a5c1, "621b38c05f33277608d58b49822aebc930ae4870"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x800000, Linear, "t04401w064.u19", 0x3a95f19c, "fd3c47cf0b8b1e20c6bec4be68a089fc8bbf4dbe"),
    chip("igs023:sprcol", 0x000000, 0x800000, Linear, "a04401w064.u7", 0xed229794, "1cf1863495a18c7c7d277a9be43ec116b00960b0"),
    chip("igs023:sprcol", 0x800000, 0x800000, Linear, "a04402w064.u8", 0x752167b0, "c33c3398dd8e479c9d5bd348924958a6aecbf0fc"),
    chip("igs023:sprmask", 0x000000, 0x800000, Linear, "b04401w064_corrupt.u1", 0x8cbff066, "eef1cd566bc70ebf45f047e56026803d5c1dac43"),
    chip("ics", 0x000000, 0x200000, Linear, "pgm_m01s.rom", 0x45ae7159, "d3ed3ff3464557fd0df6b069b2e431528b0ebfa8"),
    chip("ics", 0x400000, 0x400000, Linear, "m04401b032.u17", 0x5a0dbd76, "06ab202f6bd5ebfb35b9d8cc7a8fb83ec8840659"),
];

#[rustfmt::skip]
const DDPDOJP: [RomEntry; 14] = [
    chip("maincpu", 0x000000, 0x020000, Load16WordSwap, "pgmbios.u20.27c210", 0x1d2a7c15, "025a9f2bb64887699bf7ccab0f2ccfc55c3ad75c"),
    chip("maincpu", 0x100000, 0x400000, Load16WordSwap, "ca008.cod_prom.u13.27c322", 0x2ba7fa3b, "c4c5425a2455cb95555d94bbf8afc83cf0b140e8"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x400000, Linear, "fnt_cg.0_cgrom0.u8.27c322", 0x1805e198, "23db96eddfb47dfef9dcfab52ae2582ad3c0fc90"),
    chip("igs023", 0x580000, 0x400000, Linear, "fnt_cg.1_cgrom1.u10.27c322", 0xf06ce99c, "24482e2bb2485855e300b6b3e07962d4f0a6ab83"),
    chip("igs023:sprcol", 0x000000, 0x400000, Linear, "sp_cg.0_imcs0.u11.27c322", 0xc66bdd8e, "dde26821a3ef8ad5c3c29e11c55f8f6953c085dd"),
    chip("igs023:sprcol", 0x400000, 0x400000, Linear, "sp_cg.1_imcs1.u13.27c322", 0xd30eac89, "78b18ff71136df0ffadb87fc53b60943dd62bcdd"),
    chip("igs023:sprcol", 0x800000, 0x400000, Linear, "sp_cg.2_imcs2.u15.27c322", 0xf31b010e, "1987e9cd2abcf57be990853fbd305474e58da5b8"),
    chip("igs023:sprcol", 0xc00000, 0x400000, Linear, "sp_cg.3_imcs3.u17.27c322", 0x01ec23f5, "ff22642f914b0f8911a221df1e9073bdc9434660"),
    chip("igs023:sprmask", 0x000000, 0x400000, Linear, "sp_mp.0_bitcs0.u5.27c322", 0xe30494a4, "12d216252a916be4fd8d77b89497cee9b04861e5"),
    chip("igs023:sprmask", 0x400000, 0x400000, Linear, "sp_mp.1_bitcs1.u6.27c322", 0x0239daec, "506c4d8a4bfa988d81565c47f742f1b06175915e"),
    chip("ics", 0x000000, 0x200000, Linear, "pgm_m01s.rom", 0x45ae7159, "d3ed3ff3464557fd0df6b069b2e431528b0ebfa8"),
    chip("ics", 0x400000, 0x400000, Linear, "sndmask.rom_mcs1.u3.27c322", 0x5a0dbd76, "06ab202f6bd5ebfb35b9d8cc7a8fb83ec8840659"),
    chip("sram", 0x000000, 0x020000, Linear, "ddp3_defaults.nv", 0x571e96c0, "348940c77ca348213331b85b9b1d3aabb96a528a"),
];

#[rustfmt::skip]
const ESPGAL: [RomEntry; 7] = [
    chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "espgaluda_v100.u38", 0x08ecec34, "bce2e7fb9105ed51603d09cbd3a9eeb5b8f47ee2"),
    chip("igs023", 0x000000, 0x200000, Linear, "t01s.u18", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x800000, Linear, "cave_t04801w064.u19", 0x6021c79e, "fbc340dafb18aa3094de29b881318a5a9794e4bc"),
    chip("igs023:sprcol", 0x000000, 0x800000, Linear, "cave_a04801w064.u7", 0x26dd4932, "9bbabb5a53cb5ba88397cc2c258980f3b70314ce"),
    chip("igs023:sprcol", 0x800000, 0x800000, Linear, "cave_a04802w064.u8", 0x0e6bf7a9, "a7541e2b5a0df2bc62a5b347e54dbc2ed1922db2"),
    chip("igs023:sprmask", 0x000000, 0x800000, Linear, "cave_b04801w064.u1", 0x98dce13a, "61d48b7117459f7babc022b68231f6928177a71d"),
    chip("ics", 0x400000, 0x400000, Linear, "cave_w04801b032.u17", 0x60298536, "6b7333f16cce778c5725dbdf75a5446f0906397a"),
];

#[rustfmt::skip]
const ESPGALBL: [RomEntry; 11] = [
    chip("maincpu", 0x000000, 0x020000, Load16WordSwap, "pgm_p02s.u20", 0x78c15fa2, "885a6558e022602cc6f482ac9667ba9f61e75092"),
    chip("maincpu", 0x000000, 0x400000, Load16WordSwap, "espgaluda_u8.bin", 0x6a92dd52, "d4b694c88deaeebb7b1c0ddbf29a06380b06426f"),
    chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_japan.bin", 0x742d34d2, "4491c08f3cefef2933ad5a741f4bb05cc2f3e1a0"),
    chip("user1", 0x000000, 0x020000, Linear, "v100.u23", 0x06c3dd29, "20c9479f158467fc2037dcf162b6c6be18c91d46"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x800000, Linear, "t04801w064.u19", 0x6021c79e, "fbc340dafb18aa3094de29b881318a5a9794e4bc"),
    chip("igs023:sprcol", 0x000000, 0x800000, Linear, "a04801w064.u7", 0x26dd4932, "9bbabb5a53cb5ba88397cc2c258980f3b70314ce"),
    chip("igs023:sprcol", 0x800000, 0x800000, Linear, "a04802w064.u8", 0x0e6bf7a9, "a7541e2b5a0df2bc62a5b347e54dbc2ed1922db2"),
    chip("igs023:sprmask", 0x000000, 0x800000, Linear, "b04801w064.u1", 0x98dce13a, "61d48b7117459f7babc022b68231f6928177a71d"),
    chip("ics", 0x000000, 0x200000, Linear, "pgm_m01s.rom", 0x45ae7159, "d3ed3ff3464557fd0df6b069b2e431528b0ebfa8"),
    chip("ics", 0x400000, 0x400000, Linear, "w04801b032.u17", 0x60298536, "6b7333f16cce778c5725dbdf75a5446f0906397a"),
];

#[rustfmt::skip]
const KET: [RomEntry; 8] = [
    chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketsui_v100.u38", 0xdfe62f3b, "baa58d1ce47a707f84f65779ac0689894793e9d9"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x800000, Linear, "cave_t04701w064.u19", 0x2665b041, "fb1107778b66f2af0de77ac82e1ee2902f53a959"),
    chip("igs023:sprcol", 0x000000, 0x800000, Linear, "cave_a04701w064.u7", 0x5ef1b94b, "f10dfa46e0a4d297c3a856aea5b49d648f98935c"),
    chip("igs023:sprcol", 0x800000, 0x800000, Linear, "cave_a04702w064.u8", 0x26d6da7f, "f20e07a7994f41b5ed917f8b0119dc5542f3541c"),
    chip("igs023:sprmask", 0x000000, 0x800000, Linear, "cave_b04701w064.u1", 0x1bec008d, "07d117dc2eebb35727fb18a7c563acbaf25a8d36"),
    chip("ics", 0x400000, 0x400000, Linear, "cave_m04701b032.u17", 0xb46e22d1, "670853dc485942fb96380568494bdf3235f446ee"),
    chip("sram", 0x000000, 0x020000, Linear, "ket_defaults.nv", 0x3ca892d8, "67430df5217e453ae8140c5653deeadfad8fa684"),
];

#[rustfmt::skip]
const KET1: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketsui_v100_alt_fill.u38", 0xe140f8a4, "34fd25f8896935503d7537e89a4cd174e8995070");
    chips
};

#[rustfmt::skip]
const KETA: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketsui_prg_revised.bin", 0x69fcf5eb, "f726e251b4daa2f8d717e32000d4d7abc71c710d");
    chips
};

#[rustfmt::skip]
const KETARR: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketarr17_v100.u38", 0x2cb80b89, "e1aa072b8344890486e11795e02703aa2d234bb1");
    chips
};

#[rustfmt::skip]
const KETARR10: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketarr_v100.u38", 0xd4c7a8ab, "65d104d17bd4fd03a2b44297a003ba03d746c7ee");
    chips
};

#[rustfmt::skip]
const KETARR15: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketarr15_v100.u38", 0x552a7d95, "4f3fb13f34d58a7482e1d26623d38aa0b54ca8dd");
    chips
};

#[rustfmt::skip]
const KETARR151: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketarr151_v100.u38", 0x2b7c030d, "9aaba1242d7ce29915a31d40341da82985927f9d");
    chips
};

#[rustfmt::skip]
const KETARRF: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketarrf_v100.u38", 0x6ad17aa4, "791bd1a107433a3811c8a79ea26a73e66ddd296f");
    chips
};

#[rustfmt::skip]
const KETARRS15: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketarrs15_v100.u38", 0xa95e71e0, "182c12e3581ebb20176d8abca41ee62aadcd63e0");
    chips
};

#[rustfmt::skip]
const KETARRS151: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketarrs151_v100.u38", 0x35c984e4, "d4517f318de0c40a3b30e41374f33bb355581434");
    chips
};

#[rustfmt::skip]
const KETB: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketsui_prg_original.bin", 0xcca5e153, "b653feaa2004c379312def6b1613c3497f654ddf");
    chips
};

#[rustfmt::skip]
const KETBL: [RomEntry; 11] = [
    chip("maincpu", 0x000000, 0x020000, Load16WordSwap, "pgm_p02s.u20", 0x78c15fa2, "885a6558e022602cc6f482ac9667ba9f61e75092"),
    chip("maincpu", 0x000000, 0x400000, Load16WordSwap, "ketsui_u1.bin", 0x391767b4, "722e364d3a8982a40df8f898e995212a1a6fee35"),
    chip("prot", 0x000000, 0x004000, Linear, "ddp2_igs027a_japan.bin", 0x742d34d2, "4491c08f3cefef2933ad5a741f4bb05cc2f3e1a0"),
    chip("user1", 0x000000, 0x020000, Linear, "v100.u23", 0x06c3dd29, "20c9479f158467fc2037dcf162b6c6be18c91d46"),
    chip("igs023", 0x000000, 0x200000, Linear, "pgm_t01s.rom", 0x1a7123a0, "cc567f577bfbf45427b54d6695b11b74f2578af3"),
    chip("igs023", 0x180000, 0x800000, Linear, "t04701w064.u19", 0x2665b041, "fb1107778b66f2af0de77ac82e1ee2902f53a959"),
    chip("igs023:sprcol", 0x000000, 0x800000, Linear, "a04701w064.u7", 0x5ef1b94b, "f10dfa46e0a4d297c3a856aea5b49d648f98935c"),
    chip("igs023:sprcol", 0x800000, 0x800000, Linear, "a04702w064.u8", 0x26d6da7f, "f20e07a7994f41b5ed917f8b0119dc5542f3541c"),
    chip("igs023:sprmask", 0x000000, 0x800000, Linear, "b04701w064.u1", 0x1bec008d, "07d117dc2eebb35727fb18a7c563acbaf25a8d36"),
    chip("ics", 0x000000, 0x200000, Linear, "pgm_m01s.rom", 0x45ae7159, "d3ed3ff3464557fd0df6b069b2e431528b0ebfa8"),
    chip("ics", 0x400000, 0x400000, Linear, "m04701b032.u17", 0xb46e22d1, "670853dc485942fb96380568494bdf3235f446ee"),
];

#[rustfmt::skip]
const KETIKD: [RomEntry; 8] = {
    let mut chips = KET;
    chips[0] = chip("maincpu", 0x000000, 0x200000, Load16WordSwap, "ketsui_v100_ikd.u38", 0xdfa8a180, "ba899ba93a269c200a478b1507071e24f9848327");
    chips
};

const fn board(
    short_name: &'static str,
    description: &'static str,
    year: &'static str,
    manufacturer: &'static str,
    relations: (Option<&'static str>, Option<&'static str>),
    is_bios: bool,
    roms: &'static [RomEntry],
) -> MachineMetadata {
    let (parent, rom_of) = relations;
    MachineMetadata {
        short_name,
        description,
        year,
        manufacturer,
        platform: PlatformKind::Pgm,
        clone_of: parent,
        rom_of,
        screen_width: if is_bios { 448 } else { 224 },
        screen_height: if is_bios { 224 } else { 448 },
        refresh_hz: 10_000_000.0 / (640.0 * 264.0),
        is_bios,
        is_synthetic_demo: false,
        roms,
    }
}

#[rustfmt::skip]
pub static PGM_MACHINES: &[MachineMetadata] = &[
    board("pgm", "PGM (Polygame Master) System BIOS", "1997", "IGS", (None, None), true, &PGM),
    board("ddp2", "DoDonPachi II - Bee Storm (World, ver. 102)", "2001", "IGS", (None, Some("pgm")), false, &DDP2),
    board("ddp2100", "DoDonPachi II - Bee Storm (World, ver. 100)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2100),
    board("ddp2100c", "DoDonPachi - Feng Bao (China, ver. 100)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2100C),
    board("ddp2100hk", "DoDonPachi II - Fung Bou (Hong Kong, ver. 100)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2100HK),
    board("ddp2100j", "DoDonPachi II (Japan, ver. 100)", "2001", "IGS (Cave license)", (Some("ddp2"), Some("ddp2")), false, &DDP2100J),
    board("ddp2100k", "DoDonPachi II - Bee Storm (Korea, ver. 100)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2100K),
    board("ddp2100t", "DoDonPachi - Feng Bao (Taiwan, ver. 100)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2100T),
    board("ddp2101", "DoDonPachi II - Bee Storm (World, ver. 101)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2101),
    board("ddp2101c", "DoDonPachi - Feng Bao (China, ver. 101)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2101C),
    board("ddp2101hk", "DoDonPachi II - Fung Bou (Hong Kong, ver. 101)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2101HK),
    board("ddp2101j", "DoDonPachi II (Japan, ver. 101)", "2001", "IGS (Cave license)", (Some("ddp2"), Some("ddp2")), false, &DDP2101J),
    board("ddp2101k", "DoDonPachi II - Bee Storm (Korea, ver. 101)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2101K),
    board("ddp2101t", "DoDonPachi - Feng Bao (Taiwan, ver. 101)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2101T),
    board("ddp2c", "DoDonPachi - Feng Bao (China, ver. 102)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2C),
    board("ddp2hk", "DoDonPachi II - Fung Bou (Hong Kong, ver. 102)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2HK),
    board("ddp2j", "DoDonPachi II (Japan, ver. 102)", "2001", "IGS (Cave license)", (Some("ddp2"), Some("ddp2")), false, &DDP2J),
    board("ddp2k", "DoDonPachi II - Bee Storm (Korea, ver. 102)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2K),
    board("ddp2t", "DoDonPachi - Feng Bao (Taiwan, ver. 102)", "2001", "IGS", (Some("ddp2"), Some("ddp2")), false, &DDP2T),
    board("ddp3", "DoDonPachi III (World, 2002.05.15 Master Ver)", "2002", "Cave (AMI license)", (None, None), false, &DDP3),
    board("ddpdoj", "DoDonPachi Dai-Ou-Jou (Japan, 2002.04.05.Master Ver, 68k Label V101)", "2002", "Cave (AMI license)", (Some("ddp3"), Some("ddp3")), false, &DDPDOJ),
    board("ddpdoja", "DoDonPachi Dai-Ou-Jou (Japan, 2002.04.05.Master Ver, 68k Label V100)", "2002", "Cave (AMI license)", (Some("ddp3"), Some("ddp3")), false, &DDPDOJA),
    board("ddpdojb", "DoDonPachi Dai-Ou-Jou (Japan, 2002.04.05 Master Ver)", "2002", "Cave (AMI license)", (Some("ddp3"), Some("ddp3")), false, &DDPDOJB),
    board("ddpdojblk", "DoDonPachi Dai-Ou-Jou Black Label (Japan, 2002.10.07.Black Ver, newer)", "2002", "Cave (AMI license)", (Some("ddp3"), Some("ddp3")), false, &DDPDOJBLK),
    board("ddpdojblka", "DoDonPachi Dai-Ou-Jou Black Label (Japan, 2002.10.07.Black Ver, older)", "2002", "Cave (AMI license)", (Some("ddp3"), Some("ddp3")), false, &DDPDOJBLKA),
    board("ddpdojblkb", "DoDonPachi Dai-Ou-Jou Black Label (Japan, 2002.10.07 Black Ver)", "2002", "Cave (AMI license)", (Some("ddp3"), Some("ddp3")), false, &DDPDOJBLKB),
    board("ddpdojblkbl", "DoDonPachi Dai-Ou-Jou Black Label (Japan, 2002.10.07 Black Ver., bootleg Knights of Valour Super Heroes conversion)", "2012", "bootleg", (Some("ddp3"), Some("ddp3")), false, &DDPDOJBLKBL),
    board("ddpdojp", "DoDonPachi Dai-Ou-Jou (Japan, 2002.04.05 Master Ver, location test)", "2002", "Cave (AMI license)", (Some("ddp3"), Some("ddp3")), false, &DDPDOJP),
    board("espgal", "Espgaluda (2003/10/15 Master Ver)", "2003", "Cave (AMI license)", (None, None), false, &ESPGAL),
    board("espgalbl", "Espgaluda (2003/10/15 Master Ver, bootleg cartridge conversion)", "2003", "bootleg", (Some("espgal"), Some("espgal")), false, &ESPGALBL),
    board("ket", "Ketsui: Kizuna Jigoku Tachi (2003/01/01. Master Ver.)", "2002", "Cave (AMI license)", (None, None), false, &KET),
    board("ket1", "Ketsui: Kizuna Jigoku Tachi (2003/01/01. Master Ver.) (alt ROM fill)", "2002", "Cave (AMI license)", (Some("ket"), Some("ket")), false, &KET1),
    board("keta", "Ketsui: Kizuna Jigoku Tachi (2003/01/01 Master Ver.)", "2002", "Cave (AMI license)", (Some("ket"), Some("ket")), false, &KETA),
    board("ketarr", "Ketsui: Kizuna Jigoku Tachi (2014/07/16 ARRANGE 1.7 VER) (hack)", "2014", "hack (trap15)", (Some("ket"), Some("ket")), false, &KETARR),
    board("ketarr10", "Ketsui: Kizuna Jigoku Tachi (2012/04/17 ARRANGE VER) (hack)", "2012", "hack (trap15)", (Some("ket"), Some("ket")), false, &KETARR10),
    board("ketarr15", "Ketsui: Kizuna Jigoku Tachi (2012/06/26 ARRANGE 1.5 VER) (hack)", "2012", "hack (trap15)", (Some("ket"), Some("ket")), false, &KETARR15),
    board("ketarr151", "Ketsui: Kizuna Jigoku Tachi (2012/06/26 ARRANGE 1.51 VER) (hack)", "2012", "hack (trap15)", (Some("ket"), Some("ket")), false, &KETARR151),
    board("ketarrf", "Ketsui: Kizuna Jigoku Tachi (2012/04/17 FAST. VER) (hack)", "2012", "hack (trap15)", (Some("ket"), Some("ket")), false, &KETARRF),
    board("ketarrs15", "Ketsui: Kizuna Jigoku Tachi (2012/06/27 MR.STOIC 1.5 VER) (hack)", "2012", "hack (trap15)", (Some("ket"), Some("ket")), false, &KETARRS15),
    board("ketarrs151", "Ketsui: Kizuna Jigoku Tachi (2012/06/27 MR.STOIC 1.51 VER) (hack)", "2012", "hack (trap15)", (Some("ket"), Some("ket")), false, &KETARRS151),
    board("ketb", "Ketsui: Kizuna Jigoku Tachi (2003/01/01 Master Ver)", "2002", "Cave (AMI license)", (Some("ket"), Some("ket")), false, &KETB),
    board("ketbl", "Ketsui: Kizuna Jigoku Tachi (2003/01/01. Master Ver., bootleg cartridge conversion)", "2002", "bootleg", (Some("ket"), Some("ket")), false, &KETBL),
    board("ketikd", "Ketsui: Kizuna Jigoku Tachi (IKD 2007 Special - 2007 Cave Matsuri Version)", "2007", "Cave (AMI license)", (Some("ket"), Some("ket")), false, &KETIKD),
];

pub fn find_pgm_machine(name: &str) -> Option<&'static MachineMetadata> {
    PGM_MACHINES
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(name))
}
