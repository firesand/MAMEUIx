//! Supplemental 68000 CAVE chip inventory. MAME 0.289 -listxml supplies the
//! per-chip lengths, CRC-32, SHA-1 and descriptive region offsets. Audit with
//! RomSetLoader::audit only. These records do not define board wiring.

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

const fn set(
    short_name: &'static str,
    description: &'static str,
    year: &'static str,
    manufacturer: &'static str,
    clone_of: Option<&'static str>,
    screen: (u32, u32),
    roms: &'static [RomEntry],
) -> MachineMetadata {
    MachineMetadata {
        short_name,
        description,
        year,
        manufacturer,
        platform: PlatformKind::Cave,
        clone_of,
        rom_of: clone_of,
        screen_width: screen.0,
        screen_height: screen.1,
        refresh_hz: 1_000_000.0 / 17_376.0,
        is_bios: false,
        is_synthetic_demo: false,
        roms,
    }
}

#[rustfmt::skip]
const MAZINGER: [RomEntry; 9] = [
    chip("mzp-0.u24", "maincpu", 0x0000000, 0x080000, 0x43a4279f, "2c17eb31040bb7f1554bc1c9a968eec5e72af097"),
    chip("mzp-1.924", "user1", 0x0000000, 0x080000, 0xdb40acba, "797a3046b6ab33773c5c4d6bb6d045ea60c1eb45"),
    chip("mzs.u21", "audiocpu", 0x0000000, 0x020000, 0xc5b4f7ed, "01f3cd1dd4045029260544e0e1c15dd08817012e"),
    chip("bp943a-2.u56", "sprites0", 0x0000000, 0x200000, 0x97e13959, "c30b1093aacebafefcae701af767dd36fc55fac7"),
    chip("bp943a-3.u55", "sprites0", 0x0200000, 0x080000, 0x9c4957dd, "e775605a01b6cadc318855ac046dad03c4fc5bb4"),
    chip("bp943a-1.u60", "layer0", 0x0000000, 0x200000, 0x46327415, "679d26caefa975569198fac550105c370e2be00d"),
    chip("bp943a-0.u63", "layer1", 0x0000000, 0x200000, 0xc1fed98a, "c276505f80a49b129862966a19db507f97153e45"),
    chip("bp943a-4.u64", "oki1", 0x0000000, 0x080000, 0x3fc7f29a, "feb21b918243c0a03dfa4a80cc80b86be4f62680"),
    chip("mazinger_world.nv", "eeprom", 0x0000000, 0x000080, 0x4f6225c6, "ed8e1c3ca9b961778cd317deb0dd8a0143eaab4f"),
];

#[rustfmt::skip]
const MAZINGERJ: [RomEntry; 9] = {
    let mut inventory = MAZINGER;
    inventory[8] = chip("mazinger_japan.nv", "eeprom", 0x0000000, 0x000080, 0xf84a2a45, "2e8ad10994bba9a3952889ed0ec3bcaca9b41d03");
    inventory
};

#[rustfmt::skip]
const PLEGENDS: [RomEntry; 26] = [
    chip("d12.u45", "maincpu", 0x0000000, 0x080000, 0xed8a2e3d, "0a09c58cd8a726189cd7679d06343e0b8c3de945"),
    chip("d13.u44", "maincpu", 0x0000001, 0x080000, 0x25821731, "7c6ece92b36dc7eb489879d9ae3e8af9380b9f62"),
    chip("d14.u2", "maincpu", 0x0100000, 0x080000, 0xc2cb1402, "78e70915ca32b97c22605a304dc8611e1fe01ae9"),
    chip("d16.u3", "maincpu", 0x0100001, 0x080000, 0x50a1c63e, "5a8431a81aa61034e67141944b9e7cf97842773a"),
    chip("d15.u4", "user1", 0x0000000, 0x080000, 0x6352cec0, "a54d55b8d642e438158268d0d41880b6589e48e2"),
    chip("d17.u5", "user1", 0x0000001, 0x080000, 0x7af810d8, "5e24f78a228809a001f3f3372c1b32ea05070e17"),
    chip("d19.u3", "audiocpu", 0x0000000, 0x040000, 0x47598459, "4e9dcfebfbd160230768965e8c6e5ed446c1aa7b"),
    chip("g02.u61", "sprites0", 0x0000000, 0x200000, 0x91e30398, "2b59a5e40bed2a988382054fe30d92808dad3348"),
    chip("g02.u62", "sprites0", 0x0200000, 0x200000, 0xd9455dd7, "afa69fe9a540cd78b8cfecf09cffa1401c01141a"),
    chip("g02.u63", "sprites0", 0x0400000, 0x200000, 0x4d20560b, "ceaee8cf0b69cc366b95ddcb689a5594d79e5114"),
    chip("g02.u64", "sprites0", 0x0600000, 0x200000, 0xb17b9b6e, "fc6213d8322cda4c7f653e2d7d6d314ce84c97b7"),
    chip("g02.u65", "sprites0", 0x0800000, 0x200000, 0x08541878, "138cf077a49a26440a3da1bdc2c399a208359e57"),
    chip("g02.u66", "sprites0", 0x0a00000, 0x200000, 0xbecf2a36, "f8b386d0292b1dc745b7253a3df51d1aa8d5e9db"),
    chip("atgs.u1", "sprites0", 0x0c00000, 0x200000, 0xaa6f34a9, "00de85de1b413bd2c46931c13365f8556b50b634"),
    chip("atgs.u2", "sprites0", 0x0e00000, 0x200000, 0x553eda27, "5b9126f966f0c64b3ac7c06526064d71e4df60c5"),
    chip("atgs.u78", "layer0", 0x0000000, 0x200000, 0x16710ecb, "6277f7f6095457df649932550b04242e5853ec5e"),
    chip("atgs.u81", "layer1", 0x0000000, 0x200000, 0xcb2aca91, "869f0f2db35c45ec90b74d33d521cbb598e60a3f"),
    chip("atgs.u89", "layer2", 0x0000000, 0x200000, 0x65f45a0f, "b7f4b56308dcdc144100d0a92d91255459a320a4"),
    chip("text.u82", "layer3", 0x0000000, 0x080000, 0xf57333ea, "409d8005ffcf91943e4a743b2434ce425f5bdc36"),
    chip("g02.u53", "oki1", 0x0000000, 0x200000, 0xc4bdd9e0, "a938a831e789ddf6f3cc5f3e5f3877ec7bd62d4e"),
    chip("g02.u54", "oki1", 0x0200000, 0x200000, 0x1357d50e, "433766177ce9d6933f90de85ba91bfc6d8d5d664"),
    chip("g02.u55", "oki2", 0x0000000, 0x200000, 0x2d102898, "bd81f4cd2ba100707db0c5bb1419f0b23c998574"),
    chip("g02.u56", "oki2", 0x0200000, 0x200000, 0x9ff50dda, "1121685e387c20e228032f2b0f5cbb606376fc15"),
    chip("peel18cv8p-15.u7", "pal", 0x0000000, 0x000155, 0xe02b2d2b, "26293538ca17674e1b249ed82a6df2570c6e5155"),
    chip("peel18cv8p-15.u21", "pal", 0x0000155, 0x000155, 0x7ca78400, "1cebdd64e08bbc535f23592daf9380696bd2c281"),
    chip("peel18cv8p-15.u25", "pal", 0x00002aa, 0x000155, 0x61b414df, "f12c5e62f83114f83108895ee58ceea31cdcb9fd"),
];

#[rustfmt::skip]
const PLEGENDSJ: [RomEntry; 26] = {
    let mut inventory = PLEGENDS;
    inventory[0] = chip("prog.u45", "maincpu", 0x0000000, 0x080000, 0x94f53db2, "34c671f160cfcb7d46cc964731ff2b77dc0be928");
    inventory[1] = chip("prog.u44", "maincpu", 0x0000001, 0x080000, 0xdb0ad756, "9c1510491cdc9442062ee3bd8a1bb93f00d33d97");
    inventory[2] = chip("pr12.u2", "maincpu", 0x0100000, 0x080000, 0x0e202559, "217a8e47d5c679aff02ca43de1641230e4f78b01");
    inventory[3] = chip("pr12.u3", "maincpu", 0x0100001, 0x080000, 0x54742f21, "fae7bb7381478eb077f0409acd521f77417aa968");
    inventory[6] = chip("sound.u3", "audiocpu", 0x0000000, 0x020000, 0x36f71520, "11d0a059ddba3e1aa4c54ccdde7b3f5c7bde482f");
    inventory
};

#[rustfmt::skip]
const PWRINST2: [RomEntry; 23] = [
    chip("g02.u45a", "maincpu", 0x0000000, 0x080000, 0xddfff811, "720f577dc77fc12aeb67511251e995169df754b6"),
    chip("g02.u44a", "maincpu", 0x0000001, 0x080000, 0x5561f620, "3241ccc47e909930d79ad0a1a1b11a11879b17be"),
    chip("g02.u43a", "maincpu", 0x0100000, 0x080000, 0xc4fd5d62, "8d00adfe5da9b0d0134fc9921c12f20b80954c3b"),
    chip("g02.u42a", "maincpu", 0x0100001, 0x080000, 0x56279c1c, "f86edc2264758f9dc920a162d2dc71cc1f63d22e"),
    chip("g02.u3a", "audiocpu", 0x0000000, 0x020000, 0xebea5e1e, "4d3af9e5f29d0c1b26563f51250039c9e8bd3735"),
    chip("g02.u61", "sprites0", 0x0000000, 0x200000, 0x91e30398, "2b59a5e40bed2a988382054fe30d92808dad3348"),
    chip("g02.u62", "sprites0", 0x0200000, 0x200000, 0xd9455dd7, "afa69fe9a540cd78b8cfecf09cffa1401c01141a"),
    chip("g02.u63", "sprites0", 0x0400000, 0x200000, 0x4d20560b, "ceaee8cf0b69cc366b95ddcb689a5594d79e5114"),
    chip("g02.u64", "sprites0", 0x0600000, 0x200000, 0xb17b9b6e, "fc6213d8322cda4c7f653e2d7d6d314ce84c97b7"),
    chip("g02.u65", "sprites0", 0x0800000, 0x200000, 0x08541878, "138cf077a49a26440a3da1bdc2c399a208359e57"),
    chip("g02.u66", "sprites0", 0x0a00000, 0x200000, 0xbecf2a36, "f8b386d0292b1dc745b7253a3df51d1aa8d5e9db"),
    chip("g02.u67", "sprites0", 0x0c00000, 0x200000, 0x52fe2b8b, "dd50aa62f7db995e28f47de9b3fb749aeeaaa5b0"),
    chip("g02.u78", "layer0", 0x0000000, 0x200000, 0x1eca63d2, "538942b43301f950e3d5139461331c54dc90129d"),
    chip("g02.u81", "layer1", 0x0000000, 0x100000, 0x8a3ff685, "4a59ec50ec4470453374fe10f76d3e894494b49f"),
    chip("g02.u89", "layer2", 0x0000000, 0x100000, 0x373e1f73, "ec1ae9fab37eee41be8e1bc6dad03809b62fdbce"),
    chip("g02.82a", "layer3", 0x0000000, 0x080000, 0x4b3567d6, "d3e14783b312d2bea9722a8e3c22bcec81e26166"),
    chip("g02.u53", "oki1", 0x0000000, 0x200000, 0xc4bdd9e0, "a938a831e789ddf6f3cc5f3e5f3877ec7bd62d4e"),
    chip("g02.u54", "oki1", 0x0200000, 0x200000, 0x1357d50e, "433766177ce9d6933f90de85ba91bfc6d8d5d664"),
    chip("g02.u55", "oki2", 0x0000000, 0x200000, 0x2d102898, "bd81f4cd2ba100707db0c5bb1419f0b23c998574"),
    chip("g02.u56", "oki2", 0x0200000, 0x200000, 0x9ff50dda, "1121685e387c20e228032f2b0f5cbb606376fc15"),
    chip("peel18cv8p-15.u7", "pal", 0x0000000, 0x000155, 0xe02b2d2b, "26293538ca17674e1b249ed82a6df2570c6e5155"),
    chip("peel18cv8p-15.u21", "pal", 0x0000155, 0x000155, 0x7ca78400, "1cebdd64e08bbc535f23592daf9380696bd2c281"),
    chip("peel18cv8p-15.u25", "pal", 0x00002aa, 0x000155, 0x61b414df, "f12c5e62f83114f83108895ee58ceea31cdcb9fd"),
];

#[rustfmt::skip]
const PWRINST2A: [RomEntry; 23] = {
    let mut inventory = PWRINST2;
    inventory[0] = chip("g02.u45", "maincpu", 0x0000000, 0x080000, 0x7b33bc43, "a68eb94e679f03c354932b8c5cd1bb2922fec0aa");
    inventory[1] = chip("g02.u44", "maincpu", 0x0000001, 0x080000, 0x8f6f6637, "024b12c0fe40e27c79e38bd7601a9183a62d75fd");
    inventory[2] = chip("g02.u43", "maincpu", 0x0100000, 0x080000, 0x178e3d24, "926234f4196a5d5e3bd1438abbf73355f2c65b06");
    inventory[3] = chip("g02.u42", "maincpu", 0x0100001, 0x080000, 0xa0b4ee99, "c6df4aa2543b04d8bda7683f503e5eb763e506af");
    inventory
};

#[rustfmt::skip]
const PWRINST2J: [RomEntry; 23] = {
    let mut inventory = PWRINST2;
    inventory[0] = chip("g02j.u45", "maincpu", 0x0000000, 0x080000, 0x42d0abd7, "c58861d43c4539ccc8b2f93eabc56aab37d3aa34");
    inventory[1] = chip("g02j.u44", "maincpu", 0x0000001, 0x080000, 0x362b7af3, "2d15611530cef76f0f9c82ee0411966079ae19c3");
    inventory[2] = chip("g02j.u43", "maincpu", 0x0100000, 0x080000, 0xc94c596b, "ee755a344f769e3ed05d8ca57f517b9e8c02f22e");
    inventory[3] = chip("g02j.u42", "maincpu", 0x0100001, 0x080000, 0x4f4c8270, "1fa964f5646bd1d078e3661c21e191b0789c05c9");
    inventory[4] = chip("g02j.u3a", "audiocpu", 0x0000000, 0x020000, 0xeead01f1, "0ced6755e471e0303fe397b3d54a5c799762ebd8");
    inventory[15] = chip("g02j.82a", "layer3", 0x0000000, 0x080000, 0x3be86fe1, "313bfe5fb8dc5fee4462db259738e079759f9390");
    inventory
};

#[rustfmt::skip]
const PWRINST2JA: [RomEntry; 23] = {
    let mut inventory = PWRINST2;
    inventory[0] = chip("g02_u45-j.u45", "maincpu", 0x0000000, 0x080000, 0x0dc8a37b, "241b171517f437620fd6144b91e0a9305a7ae46a");
    inventory[1] = chip("g02_u44-j.u44", "maincpu", 0x0000001, 0x080000, 0x42b35ec5, "ba923e838e4bcd2271f178be7f9c7068103d6d03");
    inventory[2] = chip("g02_u43-j.u43", "maincpu", 0x0100000, 0x080000, 0xc94c596b, "ee755a344f769e3ed05d8ca57f517b9e8c02f22e");
    inventory[3] = chip("g02_u42-j.u42", "maincpu", 0x0100001, 0x080000, 0x4f4c8270, "1fa964f5646bd1d078e3661c21e191b0789c05c9");
    inventory[4] = chip("g02_u3-j.u3", "audiocpu", 0x0000000, 0x020000, 0xeead01f1, "0ced6755e471e0303fe397b3d54a5c799762ebd8");
    inventory[15] = chip("g02_u82-j.u82", "layer3", 0x0000000, 0x080000, 0x3be86fe1, "313bfe5fb8dc5fee4462db259738e079759f9390");
    inventory
};

#[rustfmt::skip]
const SAILORMN: [RomEntry; 18] = [
    chip("bpsm945a.u45", "maincpu", 0x0000000, 0x080000, 0x898c9515, "0fe8d7f13f5cfe2f6e79a0a21b2e8e7e70e65c4b"),
    chip("bpsm.u46", "maincpu", 0x0200000, 0x200000, 0x32084e80, "0ac503190d95009620b5ad7e7e0e63324f6fa4eb"),
    chip("bpsm945a.u9", "audiocpu", 0x0000000, 0x080000, 0x438de548, "81a0ca1cd662e2017aa980da162d39cfd0a19f14"),
    chip("bpsm.u76", "sprites0", 0x0000000, 0x200000, 0xa243a5ba, "3a32d685e53e0b75977f7acb187cf414a50c7f8b"),
    chip("bpsm.u77", "sprites0", 0x0200000, 0x200000, 0x5179a4ac, "ceb8d3d889aae885debb2c9cf2263f60be3f1212"),
    chip("bpsm.u53", "layer0", 0x0000000, 0x200000, 0xb9b15f83, "8c574c97d38fb9e2889648c8d677b171e80a4229"),
    chip("bpsm.u54", "layer1", 0x0000000, 0x200000, 0x8f00679d, "4ea412f8ecdb9fd46f2d1378809919d1a62fcc2b"),
    chip("bpsm.u57", "layer2", 0x0000000, 0x200000, 0x86be7b63, "6b7d3d41fb1e4045c765b3cc98304464d91e6e3d"),
    chip("bpsm.u58", "layer2", 0x0200000, 0x200000, 0xe0bba83b, "9e1434814efd9321b2e5210b995d2fe66cca37dd"),
    chip("bpsm.u62", "layer2", 0x0400000, 0x200000, 0xa1e3bfac, "4528887d57e519df8dd60b2392db4c175c57b239"),
    chip("bpsm.u61", "layer2", 0x0600000, 0x200000, 0x6a014b52, "107c687479b59c455fc514cd61d290853c95ad9a"),
    chip("bpsm.u60", "layer2", 0x0800000, 0x200000, 0x992468c0, "3c66cc08313a9a326badc44f53a98cdfe0643da4"),
    chip("bpsm.u65", "layer2", 0x0a00000, 0x200000, 0xf60fb7b5, "72cb8908cd687a330e14657664cd35037a52c39e"),
    chip("bpsm.u64", "layer2", 0x0c00000, 0x200000, 0x6559d31c, "bf688123a4beff625652cc1844bf0dc192f5c90f"),
    chip("bpsm.u63", "layer2", 0x0e00000, 0x200000, 0xd57a56b4, "e039b336887b66eba4e0630a3cb04cbd8fe14073"),
    chip("bpsm.u48", "oki1", 0x0000000, 0x200000, 0x498e4ed1, "28d45a41702d9e5af4e214c1800b2e513ec84d51"),
    chip("bpsm.u47", "oki2", 0x0000000, 0x080000, 0x0f2901b9, "ebd3e9e39e8d2bc91688dac19b99548a28b4733c"),
    chip("sailormn_japan.nv", "eeprom", 0x0000000, 0x000080, 0xea03c30a, "2afc71f932674e34fc4491db0e2027e0371569fc"),
];

#[rustfmt::skip]
const SAILORMNE: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[17] = chip("sailormn_europe.nv", "eeprom", 0x0000000, 0x000080, 0x59a7dc50, "6b116bdfbde42192b01678cb0b9bab0f2e56fd28");
    inventory
};

#[rustfmt::skip]
const SAILORMNH: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[17] = chip("sailormn_hongkong.nv", "eeprom", 0x0000000, 0x000080, 0x4d24c874, "93b87ef18cff98e4f6a60234692e7a9a9c8e7552");
    inventory
};

#[rustfmt::skip]
const SAILORMNK: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[17] = chip("sailormn_korea.nv", "eeprom", 0x0000000, 0x000080, 0x0e7de398, "b495bf43d8596a0dc9843c74fc04fd21499bd115");
    inventory
};

#[rustfmt::skip]
const SAILORMNNE: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x234f1152, "8fc6d4a8995d550862d328011d3357c09334f0fa");
    inventory[17] = chip("sailormn_europe.nv", "eeprom", 0x0000000, 0x000080, 0x59a7dc50, "6b116bdfbde42192b01678cb0b9bab0f2e56fd28");
    inventory
};

#[rustfmt::skip]
const SAILORMNNH: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x234f1152, "8fc6d4a8995d550862d328011d3357c09334f0fa");
    inventory[17] = chip("sailormn_hongkong.nv", "eeprom", 0x0000000, 0x000080, 0x4d24c874, "93b87ef18cff98e4f6a60234692e7a9a9c8e7552");
    inventory
};

#[rustfmt::skip]
const SAILORMNNJ: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x234f1152, "8fc6d4a8995d550862d328011d3357c09334f0fa");
    inventory
};

#[rustfmt::skip]
const SAILORMNNK: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x234f1152, "8fc6d4a8995d550862d328011d3357c09334f0fa");
    inventory[17] = chip("sailormn_korea.nv", "eeprom", 0x0000000, 0x000080, 0x0e7de398, "b495bf43d8596a0dc9843c74fc04fd21499bd115");
    inventory
};

#[rustfmt::skip]
const SAILORMNNT: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x234f1152, "8fc6d4a8995d550862d328011d3357c09334f0fa");
    inventory[17] = chip("sailormn_taiwan.nv", "eeprom", 0x0000000, 0x000080, 0x6c7e8c2a, "68ef4e6593e4c12e6488a20dcc6dda920b01de67");
    inventory
};

#[rustfmt::skip]
const SAILORMNNU: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x234f1152, "8fc6d4a8995d550862d328011d3357c09334f0fa");
    inventory[17] = chip("sailormn_usa.nv", "eeprom", 0x0000000, 0x000080, 0x3915abe3, "1b8d3b8c65cf2298939c27607ec52630c017c7ea");
    inventory
};

#[rustfmt::skip]
const SAILORMNOE: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x97837ab4, "bf5a8cf3fbb942c2bb74c3b93312d9018ae6e2fd");
    inventory[17] = chip("sailormn_europe.nv", "eeprom", 0x0000000, 0x000080, 0x59a7dc50, "6b116bdfbde42192b01678cb0b9bab0f2e56fd28");
    inventory
};

#[rustfmt::skip]
const SAILORMNOH: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x97837ab4, "bf5a8cf3fbb942c2bb74c3b93312d9018ae6e2fd");
    inventory[17] = chip("sailormn_hongkong.nv", "eeprom", 0x0000000, 0x000080, 0x4d24c874, "93b87ef18cff98e4f6a60234692e7a9a9c8e7552");
    inventory
};

#[rustfmt::skip]
const SAILORMNOJ: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x97837ab4, "bf5a8cf3fbb942c2bb74c3b93312d9018ae6e2fd");
    inventory
};

#[rustfmt::skip]
const SAILORMNOK: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x97837ab4, "bf5a8cf3fbb942c2bb74c3b93312d9018ae6e2fd");
    inventory[17] = chip("sailormn_korea.nv", "eeprom", 0x0000000, 0x000080, 0x0e7de398, "b495bf43d8596a0dc9843c74fc04fd21499bd115");
    inventory
};

#[rustfmt::skip]
const SAILORMNOT: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x97837ab4, "bf5a8cf3fbb942c2bb74c3b93312d9018ae6e2fd");
    inventory[17] = chip("sailormn_taiwan.nv", "eeprom", 0x0000000, 0x000080, 0x6c7e8c2a, "68ef4e6593e4c12e6488a20dcc6dda920b01de67");
    inventory
};

#[rustfmt::skip]
const SAILORMNOU: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[0] = chip("smprg.u45", "maincpu", 0x0000000, 0x080000, 0x97837ab4, "bf5a8cf3fbb942c2bb74c3b93312d9018ae6e2fd");
    inventory[17] = chip("sailormn_usa.nv", "eeprom", 0x0000000, 0x000080, 0x3915abe3, "1b8d3b8c65cf2298939c27607ec52630c017c7ea");
    inventory
};

#[rustfmt::skip]
const SAILORMNT: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[17] = chip("sailormn_taiwan.nv", "eeprom", 0x0000000, 0x000080, 0x6c7e8c2a, "68ef4e6593e4c12e6488a20dcc6dda920b01de67");
    inventory
};

#[rustfmt::skip]
const SAILORMNU: [RomEntry; 18] = {
    let mut inventory = SAILORMN;
    inventory[17] = chip("sailormn_usa.nv", "eeprom", 0x0000000, 0x000080, 0x3915abe3, "1b8d3b8c65cf2298939c27607ec52630c017c7ea");
    inventory
};

/// Excluded from driver instantiation. Only physical chip identities are audited.
#[rustfmt::skip]
pub static AUDIT_ONLY: &[MachineMetadata] = &[
    set("mazinger", "Mazinger Z (World)", "1994", "Banpresto / Dynamic Pl. Toei Animation", None, (240, 384), &MAZINGER),
    set("mazingerj", "Mazinger Z (Japan)", "1994", "Banpresto / Dynamic Pl. Toei Animation", Some("mazinger"), (240, 384), &MAZINGERJ),
    set("plegends", "Gogetsuji Legends (US, Ver. 95.06.20)", "1995", "Atlus", None, (320, 240), &PLEGENDS),
    set("plegendsj", "Gouketsuji Gaiden - Saikyou Densetsu (Japan, Ver. 95.06.20)", "1995", "Atlus", Some("plegends"), (320, 240), &PLEGENDSJ),
    set("pwrinst2", "Power Instinct 2 (US, Ver. 94.04.08, set 1)", "1994", "Atlus", None, (320, 240), &PWRINST2),
    set("pwrinst2a", "Power Instinct 2 (US, Ver. 94.04.08, set 2)", "1994", "Atlus", Some("pwrinst2"), (320, 240), &PWRINST2A),
    set("pwrinst2j", "Gouketsuji Ichizoku 2 (Japan, Ver. 94.04.08, set 1)", "1994", "Atlus", Some("pwrinst2"), (320, 240), &PWRINST2J),
    set("pwrinst2ja", "Gouketsuji Ichizoku 2 (Japan, Ver. 94.04.08, set 2)", "1994", "Atlus", Some("pwrinst2"), (320, 240), &PWRINST2JA),
    set("sailormn", "Bishoujo Senshi Sailor Moon (Version 95/03/22B, Japan)", "1995", "Gazelle (Banpresto license)", None, (320, 240), &SAILORMN),
    set("sailormne", "Pretty Soldier Sailor Moon (Version 95/03/22B, Europe)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNE),
    set("sailormnh", "Bishoujo Senshi Sailor Moon (Version 95/03/22B, Hong Kong)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNH),
    set("sailormnk", "Pretty Soldier Sailor Moon (Version 95/03/22B, Korea)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNK),
    set("sailormnne", "Pretty Soldier Sailor Moon (Version 95/03/22, Europe)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNNE),
    set("sailormnnh", "Bishoujo Senshi Sailor Moon (Version 95/03/22, Hong Kong)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNNH),
    set("sailormnnj", "Bishoujo Senshi Sailor Moon (Version 95/03/22, Japan)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNNJ),
    set("sailormnnk", "Pretty Soldier Sailor Moon (Version 95/03/22, Korea)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNNK),
    set("sailormnnt", "Bishoujo Senshi Sailor Moon (Version 95/03/22, Taiwan)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNNT),
    set("sailormnnu", "Pretty Soldier Sailor Moon (Version 95/03/22, USA)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNNU),
    set("sailormnoe", "Pretty Soldier Sailor Moon (Version 95/03/21, Europe)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNOE),
    set("sailormnoh", "Bishoujo Senshi Sailor Moon (Version 95/03/21, Hong Kong)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNOH),
    set("sailormnoj", "Bishoujo Senshi Sailor Moon (Version 95/03/21, Japan)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNOJ),
    set("sailormnok", "Pretty Soldier Sailor Moon (Version 95/03/21, Korea)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNOK),
    set("sailormnot", "Bishoujo Senshi Sailor Moon (Version 95/03/21, Taiwan)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNOT),
    set("sailormnou", "Pretty Soldier Sailor Moon (Version 95/03/21, USA)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNOU),
    set("sailormnt", "Bishoujo Senshi Sailor Moon (Version 95/03/22B, Taiwan)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNT),
    set("sailormnu", "Pretty Soldier Sailor Moon (Version 95/03/22B, USA)", "1995", "Gazelle (Banpresto license)", Some("sailormn"), (320, 240), &SAILORMNU),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inventory_has_unique_names_and_complete_digests() {
        let mut sets = std::collections::HashSet::new();
        for m in AUDIT_ONLY {
            assert!(sets.insert(m.short_name));
            assert!(m.roms.iter().any(|chip| chip.region == "maincpu"));
            for chip in m.roms {
                assert!(chip.size > 0 && !chip.optional);
                let digest = chip.sha1.unwrap();
                assert_eq!(digest.len(), 40);
                assert!(digest.bytes().all(|c| c.is_ascii_hexdigit()));
            }
        }
    }

    #[test]
    #[ignore = "requires local CAVE archives in RMAME_ROMPATH"]
    fn audit_local_inventory() {
        let loader =
            rmame_core::RomSetLoader::from_rompath_str(&std::env::var("RMAME_ROMPATH").unwrap());
        for m in AUDIT_ONLY {
            let report = loader.audit(m);
            assert!(report.is_ok(), "{report:?}");
        }
    }
}
