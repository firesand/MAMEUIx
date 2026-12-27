//! 68000 CAVE sets. Chip identities and parent relationships are from MAME
//! 0.289 `-listxml`. Load modes describe how the board wires each ROM to its bus.
//! Undumped PLDs are excluded. They have no data to map.

use crate::Board;
use rmame_core::RomLoadMode::{Linear, Load16Byte, Load16WordSwap, Load32WordSwap};
use rmame_core::{
    CoreError, LoadedRomSet, MachineMetadata, PlatformKind, RomEntry, RomLoadMode, RomSetLoader,
};

const fn rom(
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

// A clone inherits its parent's bus layout. Only the chips that differ are
// replaced. The EEPROM remains in the original big-endian byte order.

#[rustfmt::skip]
const DDONPACH: [RomEntry; 12] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "b1.u27", 0xb5cdc8d3, "58757b50e21a27e500a82c03f62cf02a85389926"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "b2.u26", 0x6bbb063a, "e5de64b9c3efc0a38a2e0e16b78ee393bff63558"),
    rom("sprites0", 0x000000, 0x200000, Load16WordSwap, "u50.bin", 0x14b260ec, "33bda210302428d5500115d0c7a839cdfcb67d17"),
    rom("sprites0", 0x200000, 0x200000, Load16WordSwap, "u51.bin", 0xe7ba8cce, "ad74a6b7d53760b19587c4a6dbea937daa7e87ce"),
    rom("sprites0", 0x400000, 0x200000, Load16WordSwap, "u52.bin", 0x02492ee0, "64d9cc64a4ad189a8b03cf6a749ddb732b4a0014"),
    rom("sprites0", 0x600000, 0x200000, Load16WordSwap, "u53.bin", 0xcb4c10f0, "a622e8bd0c938b5d38b392b247400b744d8be288"),
    rom("layer0", 0x000000, 0x200000, Linear, "u60.bin", 0x903096a7, "a243e903fef7c4a7b71383263e82e42acd869261"),
    rom("layer1", 0x000000, 0x200000, Linear, "u61.bin", 0xd89b7631, "a66bb4955ca58fab8973ca37a0f971e9a67ce017"),
    rom("layer2", 0x000000, 0x200000, Linear, "u62.bin", 0x292bfb6b, "11b385991ee990eb5ef36e136b988802b5f90fa4"),
    rom("ymz", 0x000000, 0x200000, Linear, "u6.bin", 0x9dfdafaf, "f5cb450cdc78a20c3a74c6dac05c9ac3cba08327"),
    rom("ymz", 0x200000, 0x200000, Linear, "u7.bin", 0x795b17d5, "cbfc29f1df9600c82e0fdae00edd00da5b73e14c"),
    rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-ddonpach.bin", 0x315fb546, "7f597107d1610fc286413e0e93c794c80c0c554f"),
];

#[rustfmt::skip]
const DDONPACHJ: [RomEntry; 12] = {
    let mut set = DDONPACH;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "u27.bin", 0x2432ff9b, "fbc826c30553f6553ead40b312b73c049e8f4bf6");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "u26.bin", 0x4f3a914a, "ae98eba049f1462aa1145f6959b9f9a32c97278f");
    set
};

#[rustfmt::skip]
const DDONPACHA: [RomEntry; 12] = {
    let mut set = DDONPACH;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "arrange_u27.bin", 0x44b899ae, "798ec437d861b94fcd90c99a7015dd420887c788");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "arrange_u26.bin", 0x727a09a8, "91876386855f19e8a3d8d1df71dfe9b3d98e9ea9");
    set[3] = rom("sprites0", 0x200000, 0x200000, Load16WordSwap, "arrange_u51.bin", 0x0f3e5148, "3016f4d075940feae691389606cd2aa7ac53849e");
    set[8] = rom("layer2", 0x000000, 0x200000, Linear, "arrange_u62.bin", 0x42e4c6c5, "4d282f7592f5fc5e11839c57f39cae20b8422aa1");
    set[11] = rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-ddonpach.bin", 0x2df16438, "4881b70589a97e2420feb6d6e6737273beeff303");
    set
};

#[rustfmt::skip]
const DONPACHI: [RomEntry; 11] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "prgu.u29", 0x89c36802, "7857c726cecca5a4fce282e0d2b873774d2c1b1d"),
    rom("sprites0", 0x000000, 0x200000, Load16WordSwap, "atdp.u44", 0x7189e953, "53adbe6ea5e01ecb48575e9db82cc3d0dc8a3726"),
    rom("sprites0", 0x200000, 0x200000, Load16WordSwap, "atdp.u45", 0x6984173f, "625dd6674adeb206815855b8b6a1fba79ed5c4cd"),
    rom("layer0", 0x000000, 0x100000, Linear, "atdp.u54", 0x6bda6b66, "6472e6706505bac17484fb8bf4e8922ced4adf63"),
    rom("layer1", 0x000000, 0x100000, Linear, "atdp.u57", 0x0a0e72b9, "997e8253777e7acca5a1c0c4026e78eecc122d5d"),
    rom("layer2", 0x000000, 0x040000, Linear, "text.u58", 0x5dba06e7, "f9dab7f6c732a683fddb4cae090a875b3962332b"),
    rom("oki1", 0x000000, 0x200000, Linear, "atdp.u33", 0xd749de00, "64a0acc23eb2515e7d0459f0289919e083c63afc"),
    rom("oki2", 0x000000, 0x100000, Linear, "atdp.u32", 0x0d89fcca, "e16ed15fa5e72537822f7b37e83ccfed0fa87338"),
    rom("oki2", 0x100000, 0x200000, Linear, "atdp.u33", 0xd749de00, "64a0acc23eb2515e7d0459f0289919e083c63afc"),
    rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-donpachi.u10", 0x315fb546, "7f597107d1610fc286413e0e93c794c80c0c554f"),
    rom("pal", 0x000000, 0x000155, Linear, "peel18cv8p-15.u18", 0x3f4787e9, "fc7da25c9f36c9cbc6ba5a7314c4828d405d1261"),
];

#[rustfmt::skip]
const DONPACHIJ: [RomEntry; 11] = {
    let mut set = DONPACHI;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "prg.u29", 0x6be14af6, "5b1158071f160efeded816ae4c4edca1d00d6e05");
    set[5] = rom("layer2", 0x000000, 0x040000, Linear, "u58.bin", 0x285379ff, "b9552edcec29ddf4b552800b145c398b94117ab0");
    set[9] = rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-donpachi.bin", 0x315fb546, "7f597107d1610fc286413e0e93c794c80c0c554f");
    set
};

#[rustfmt::skip]
const DONPACHIJS: [RomEntry; 11] = {
    let mut set = DONPACHI;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "prg.u29", 0x810dbd42, "703a5aec90b595a1c5a679ab165643119ba6b2f3");
    set[5] = rom("layer2", 0x000000, 0x040000, Linear, "u58.bin", 0x285379ff, "b9552edcec29ddf4b552800b145c398b94117ab0");
    set
};

#[rustfmt::skip]
const DONPACHIKR: [RomEntry; 11] = {
    let mut set = DONPACHI;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "prgk.u26", 0xbbaf4c8b, "0f9d42c8c4c5b69e3d39bf768bc4b663f66b4f36");
    set[9] = rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-donpachi.bin", 0x315fb546, "7f597107d1610fc286413e0e93c794c80c0c554f");
    set
};

#[rustfmt::skip]
const DONPACHIHK: [RomEntry; 11] = {
    let mut set = DONPACHI;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "37.u29", 0x71f39f30, "08a028208f21c073d450a29061604f27775786a8");
    set[5] = rom("layer2", 0x000000, 0x040000, Linear, "u58.bin", 0x285379ff, "b9552edcec29ddf4b552800b145c398b94117ab0");
    set[9] = rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-donpachi.bin", 0x315fb546, "7f597107d1610fc286413e0e93c794c80c0c554f");
    set
};

#[rustfmt::skip]
const ESPRADE: [RomEntry; 13] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "u42.int", 0x3b510a73, "ab1666eb826cb4a71588d86831dd18a2ef1c2a33"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "u41.int", 0x97c1b649, "37a56b7b9662219a356aee3f4b5cbb774ac4950e"),
    rom("sprites0", 0x000000, 0x400000, Load32WordSwap, "esp_u63.u63", 0x2f2fe92c, "9519e365248bcec8419786eabb16fe4aae299af5"),
    rom("sprites0", 0x000002, 0x400000, Load32WordSwap, "esp_u64.u64", 0x491a3da4, "53549a2bd3edc7b5e73fb46e1421b156bb0c190f"),
    rom("sprites0", 0x800000, 0x400000, Load32WordSwap, "esp_u65.u65", 0x06563efe, "94e72da1f542b4e0525b4b43994242816b43dbdc"),
    rom("sprites0", 0x800002, 0x400000, Load32WordSwap, "esp_u66.u66", 0x7bbe4cfc, "e77d0ed7a11b5abca1df8a0eb20ac9360cf79e76"),
    rom("layer0", 0x000000, 0x400000, Linear, "esp_u54.u54", 0xe7ca6936, "b7f5ab67071a1d9dd3d2c1cd2304d9cdad68850c"),
    rom("layer0", 0x400000, 0x400000, Linear, "esp_u55.u55", 0xf53bd94f, "d0a74fb3d36fe522ef075e5ae44a9980da8abe2f"),
    rom("layer1", 0x000000, 0x400000, Linear, "esp_u52.u52", 0xe7abe7b4, "e98da45497e1aaf0d6ab352ec3e43c7438ed792a"),
    rom("layer1", 0x400000, 0x400000, Linear, "esp_u53.u53", 0x51a0f391, "8b7355cbad119f4e1add14e5cd5e343ec6706104"),
    rom("layer2", 0x000000, 0x400000, Linear, "esp_u51.u51", 0x0b9b875c, "ef05447cd8565ae24bb71db42342724622ad1e3e"),
    rom("ymz", 0x000000, 0x400000, Linear, "esp_u19.u19", 0xf54b1cab, "34d70bb5798de85d892c062001d9ac1d6604fd9f"),
    rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-esprade.bin", 0x315fb546, "7f597107d1610fc286413e0e93c794c80c0c554f"),
];

#[rustfmt::skip]
const ESPRADEJ: [RomEntry; 13] = {
    let mut set = ESPRADE;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "u42_ver.2", 0x75d03c42, "1c176185b6f1531752b633a97f705ffa0cfeb5ad");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "u41_ver.2", 0x734b3ef0, "f584227b85c347d62d5f179445011ce0f607bcfd");
    set
};

#[rustfmt::skip]
const ESPRADEJO: [RomEntry; 13] = {
    let mut set = ESPRADE;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "u42.bin", 0x0718c7e5, "c7d1f30bd2ef363cad15b6918f9980312a15809a");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "u41.bin", 0xdef30539, "957ad0b06f06689ae71393572592f6b8f818603a");
    set
};

#[rustfmt::skip]
const GUWANGE: [RomEntry; 11] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "gu-u0127.bin", 0xf86b5293, "f8b1cd77cc25328d5010889850e4b86c27d9e396"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "gu-u0129.bin", 0x6c0e3b93, "aaad6569b9a7b6f9a315062f9fedfc95851c1bc6"),
    rom("sprites0", 0x000000, 0x800000, Load32WordSwap, "u083.bin", 0xadc4b9c4, "3f9fb004e19187bbfa87ddfe8cfc69740656a1bd"),
    rom("sprites0", 0x000002, 0x800000, Load32WordSwap, "u082.bin", 0x3d75876c, "705b8c2dbdc31e9516f429969f87988beec796d7"),
    rom("sprites0", 0x1000000, 0x400000, Load32WordSwap, "u086.bin", 0x188e4f81, "626074d81782a6de0b52406331b4b8561d3e36f5"),
    rom("sprites0", 0x1000002, 0x400000, Load32WordSwap, "u085.bin", 0xa7d5659e, "10abac022ebe106a3ca7186ff18ca2757f903033"),
    rom("layer0", 0x000000, 0x800000, Linear, "u101.bin", 0x0369491f, "ca6b1345506f13a17c9bace01637d1f61a278644"),
    rom("layer1", 0x000000, 0x400000, Linear, "u10102.bin", 0xe28d6855, "7001a6e298c6a1fcceb79586bf5f4bf0f30027f6"),
    rom("layer2", 0x000000, 0x400000, Linear, "u10103.bin", 0x0fe91b8e, "8b71ebeef5e4d2b00fdaaab97776d74e1c96dc59"),
    rom("ymz", 0x000000, 0x400000, Linear, "u0462.bin", 0xb3d75691, "71d8dae92be1542a3cff50efeec0bf3c14ab59f5"),
    rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-guwange.bin", 0xc3174959, "29b5c94722756481e4f84bfd75dee15fdb5c8cf7"),
];

#[rustfmt::skip]
const GUWANGES: [RomEntry; 11] = {
    let mut set = GUWANGE;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "gu-u0127b.bin", 0x64667d2e, "a5893eb38e309e2bced4a46559f02850ab39afe7");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "gu-u0129b.bin", 0xa99c6b6c, "614a3cd1de9b325f73e461eaf250ff9cf773f4a5");
    set
};

#[rustfmt::skip]
const FEVERSOS: [RomEntry; 8] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "cv01-u34.sos", 0x24ef3ce6, "42799eebbb2686a837b8972aec684143deadca59"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "cv01-u33.sos", 0x64ff73fd, "7fc3a8469cec2361d373a4dac4a547c13ca5f709"),
    rom("sprites0", 0x000000, 0x400000, Linear, "cv01-u25.bin", 0xa6f6a95d, "e1eb45cb5d0e6163edfd9d830633b913fb53c6ca"),
    rom("sprites0", 0x400000, 0x400000, Linear, "cv01-u26.bin", 0x32edb62a, "3def74e1316b80cc25a8c3ac162cd7bcb8cc807c"),
    rom("layer0", 0x000000, 0x200000, Linear, "cv01-u50.bin", 0x7a344417, "828bd8f95d2fcc34407e17629ccafc904a4ea12d"),
    rom("layer1", 0x000000, 0x200000, Linear, "cv01-u49.bin", 0xd21cdda7, "cace4650de580c3c4a037f1f5c32bfc1846b383c"),
    rom("ymz", 0x000000, 0x400000, Linear, "cv01-u19.bin", 0x5f5514da, "53f27364aee544572a82649c9ff29bacc642b732"),
    rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-feversos.bin", 0xd80303aa, "8580f7c2223c72614516d800a98465e362c333ef"),
];

#[rustfmt::skip]
const DFEVERON: [RomEntry; 8] = {
    let mut set = FEVERSOS;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "cv01-u34.bin", 0xbe87f19d, "595239245df3835cdf5a99a6c62480465558d8d3");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "cv01-u33.bin", 0xe53a7db3, "ddced29f78dc3cc89038757b6577ba2ba0d8b041");
    set[7] = rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-dfeveron.bin", 0xc3174959, "29b5c94722756481e4f84bfd75dee15fdb5c8cf7");
    set
};

#[rustfmt::skip]
const AGALLET: [RomEntry; 11] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "bp962a.u45", 0x24815046, "f5eeae60b923ae850b335e7898a2760407631d8b"),
    rom("audiocpu", 0x000000, 0x080000, Linear, "bp962a.u9", 0x06caddbe, "6a3cc50558ba19a31b21b7f3ec6c6e2846244ff1"),
    rom("sprites0", 0x000000, 0x200000, Linear, "bp962a.u76", 0x858da439, "33a3d2a3ec3fa3364b00e1e43b405e5030a5b2a3"),
    rom("sprites0", 0x200000, 0x200000, Linear, "bp962a.u77", 0xea2ba35e, "72487f21d44fe7be9a98068ce7f57a43c132945f"),
    rom("layer0", 0x000000, 0x200000, Linear, "bp962a.u53", 0xfcd9a107, "169b94db8389e7d47d4d77f36907a62c30fea727"),
    rom("layer1", 0x000000, 0x200000, Linear, "bp962a.u54", 0x0cfa3409, "17107e26762ef7e3b902fb29a6d7bc534a4d09aa"),
    rom("layer2", 0x000000, 0x200000, Linear, "bp962a.u57", 0x6d608957, "15f6e8346f5f95eb229505b1b4666dabeb810ee8"),
    rom("layer2", 0x200000, 0x200000, Linear, "bp962a.u65", 0x135fcf9a, "2e8c89c2627bbdef160d96724d07883fb2fa1a57"),
    rom("oki1", 0x000000, 0x200000, Linear, "bp962a.u48", 0xae00a1ce, "5e8c74df0ac77efb3080406870856f958be14f79"),
    rom("oki2", 0x000000, 0x200000, Linear, "bp962a.u47", 0x6d4e9737, "81c7ecdfc2d38d0b35e26745866f6672f566f936"),
    rom("eeprom", 0x000000, 0x000080, Linear, "agallet_europe.nv", 0xec38bf65, "cb8d9eacc0cf55a0c6b187e6673e3354554314b5"),
];

#[rustfmt::skip]
const AGALLETA: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "u45", 0x2cab18b0, "5e779b74d8520cb482697b5efba4746854e7c9fe");
    set
};

#[rustfmt::skip]
const AGALLETAH: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "u45", 0x2cab18b0, "5e779b74d8520cb482697b5efba4746854e7c9fe");
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_hongkong.nv", 0x998d1a74, "13e7e27a18417949d49e97d521781fc0feeef792");
    set
};

#[rustfmt::skip]
const AGALLETAJ: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "u45", 0x2cab18b0, "5e779b74d8520cb482697b5efba4746854e7c9fe");
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_japan.nv", 0x0753f547, "aabb987470406b8729894108bc4d050f7200917d");
    set
};

#[rustfmt::skip]
const AGALLETAK: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "u45", 0x2cab18b0, "5e779b74d8520cb482697b5efba4746854e7c9fe");
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_korea.nv", 0x7f41c253, "50793d4da0ad6eb590941d26a729a1cf4b3c25c2");
    set
};

#[rustfmt::skip]
const AGALLETAT: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "u45", 0x2cab18b0, "5e779b74d8520cb482697b5efba4746854e7c9fe");
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_taiwan.nv", 0x0af46742, "37b704c4c573b2aabd6f016e9e8dd458f95148f7");
    set
};

#[rustfmt::skip]
const AGALLETAU: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "u45", 0x2cab18b0, "5e779b74d8520cb482697b5efba4746854e7c9fe");
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_usa.nv", 0x72e65056, "abf1a86df01064d9d5d8c418e8367817319ec335");
    set
};

#[rustfmt::skip]
const AGALLETH: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_hongkong.nv", 0x998d1a74, "13e7e27a18417949d49e97d521781fc0feeef792");
    set
};

#[rustfmt::skip]
const AGALLETJ: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_japan.nv", 0x0753f547, "aabb987470406b8729894108bc4d050f7200917d");
    set
};

#[rustfmt::skip]
const AGALLETK: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_korea.nv", 0x7f41c253, "50793d4da0ad6eb590941d26a729a1cf4b3c25c2");
    set
};

#[rustfmt::skip]
const AGALLETT: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_taiwan.nv", 0x0af46742, "37b704c4c573b2aabd6f016e9e8dd458f95148f7");
    set
};

#[rustfmt::skip]
const AGALLETU: [RomEntry; 11] = {
    let mut set = AGALLET;
    set[10] = rom("eeprom", 0x000000, 0x000080, Linear, "agallet_usa.nv", 0x72e65056, "abf1a86df01064d9d5d8c418e8367817319ec335");
    set
};

#[rustfmt::skip]
const GAIA: [RomEntry; 10] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "prg1.127", 0x47b904b2, "58b9b55f59cf00f70b690a0371096e86f4d723c2"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "prg2.128", 0x469b7794, "502f855c51005a866900b19c3a0a170d9ea02392"),
    rom("sprites0", 0x000000, 0x400000, Linear, "obj1.736", 0xf4f84e5d, "8f445dd7a5c8a996939c211e5aec5742121a6e7e"),
    rom("sprites0", 0x400000, 0x400000, Linear, "obj2.738", 0x15c2a9ce, "631eb2968395be86ef2403733e7d4ec769a013b9"),
    rom("layer0", 0x000000, 0x400000, Linear, "bg1.989", 0x013a693d, "2cc5be6f47c13febed942e1c3167946efedc5f9b"),
    rom("layer1", 0x000000, 0x400000, Linear, "bg2.995", 0x783cc62f, "8b6e4212688b53be5ecc29ff2d41fd43e7d0a420"),
    rom("layer2", 0x000000, 0x400000, Linear, "bg3.998", 0xbcd61d1c, "660a3b02a8c39e1117b00d0ad06f73221fef4ce8"),
    rom("ymz", 0x000000, 0x400000, Linear, "snd1.447", 0x92770a52, "81f6835e1b45eb0f367e4586fdda92466f02edb9"),
    rom("ymz", 0x400000, 0x400000, Linear, "snd2.454", 0x329ae1cf, "0c5e5074a5d8f4fb85ab4893bc953f192dcb301a"),
    rom("ymz", 0x800000, 0x400000, Linear, "snd3.455", 0x4048d64e, "5e4ec6d37e70484e2fcd04188385e79ef0b53026"),
];

#[rustfmt::skip]
const HOTDOGST: [RomEntry; 10] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "mp3.u29", 0x1f4e5479, "5c3d7b36b1eda4c87c53e4f7cf89951cc5bcc871"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "mp4.u28", 0x6f1c3c4b, "ab4e4d9b2ef74a2eefda718e120bef05fd0346ff"),
    rom("audiocpu", 0x000000, 0x040000, Linear, "mp2.u19", 0xff979ebe, "4cb80086cfdc69a321c7f75455cef89e20488b76"),
    rom("sprites0", 0x000000, 0x200000, Linear, "mp9.u55", 0x258d49ec, "f39e30c82d8f680f248e1eb59d7c5acb479fa277"),
    rom("sprites0", 0x200000, 0x200000, Linear, "mp8.u54", 0xbdb4d7b8, "0dd490988aa84b0e9a21ade5fd606b03eca13f6c"),
    rom("layer0", 0x000000, 0x080000, Linear, "mp7.u56", 0x87c21c50, "fc0eea79abdd96edb4fa2c7047aaa728ef838234"),
    rom("layer1", 0x000000, 0x080000, Linear, "mp6.u61", 0x4dafb288, "4756259adfe49ba42cde25e7902655b0f0731a6c"),
    rom("layer2", 0x000000, 0x080000, Linear, "mp5.u64", 0x9b26458c, "acef62422fa3f92e6ca1eba0ee6fb914cd1ee190"),
    rom("oki1", 0x000000, 0x080000, Linear, "mp1.u65", 0x4868be1b, "32b8234b19fdbe07fa5057fa7965e36807e35e77"),
    rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-hotdogst.u14", 0x12b4f934, "5b28d8fbd78869db78ce49e541a9d65558841966"),
];

#[rustfmt::skip]
const METMQSTR: [RomEntry; 13] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "bp947a.u25", 0x0a5c3442, "684b79912dedc103f45c42fdebf9983e091b1308"),
    rom("maincpu", 0x100000, 0x080000, Load16WordSwap, "bp947a.u28", 0x8c55decf, "76c6ce4c8e621273258d31ceb9ec4442fcf1a393"),
    rom("maincpu", 0x200000, 0x080000, Load16WordSwap, "bp947a.u29", 0xcf0f3f3b, "49a3c0e7536edd53bbf09353e43e9166d736b3f4"),
    rom("audiocpu", 0x000000, 0x040000, Linear, "bp947a.u20", 0xa4a36170, "ae55094518bd968ea0d04613a133c1421e412012"),
    rom("sprites0", 0x000000, 0x200000, Linear, "bp947a.u49", 0x09749531, "6deeed2712241611ec3202c49a66beed28698af8"),
    rom("sprites0", 0x200000, 0x200000, Linear, "bp947a.u50", 0x19cea8b2, "87fb29458074f0e4852237e0184b8b3b44b0eb29"),
    rom("sprites0", 0x400000, 0x200000, Linear, "bp947a.u51", 0xc19bed67, "ac664a15512c0e8c8b701833aede95f53cd46a45"),
    rom("sprites0", 0x600000, 0x200000, Linear, "bp947a.u52", 0x70c64875, "1c20ab100ccfdf42c97a25e4deb9041b83f5ca8d"),
    rom("layer0", 0x000000, 0x200000, Linear, "bp947a.u48", 0x04ff6a3d, "7187db436f7a2ab59a3f5c6ab297b3d740e20f1d"),
    rom("layer1", 0x000000, 0x200000, Linear, "bp947a.u47", 0x0de42827, "05d452ca11a31f941cb8a9b0cbb0b59c6b0cbdcb"),
    rom("layer2", 0x000000, 0x200000, Linear, "bp947a.u46", 0x0f9c906e, "03872e8be28637df66373bddb04ed91de4f9db75"),
    rom("oki1", 0x000000, 0x200000, Linear, "bp947a.u42", 0x2ce8ff2a, "8ef8c5b7d4a0e60c980c2962e75f7977faafa311"),
    rom("oki2", 0x000000, 0x200000, Linear, "bp947a.u37", 0xc3077c8f, "0a76316a81b7de78279b859549eb5161a721ac71"),
];

#[rustfmt::skip]
const NMASTER: [RomEntry; 13] = {
    let mut set = METMQSTR;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "bp947a_n.u25", 0x748cc514, "11d882e77a539407c314f087386e50d691a6bc0b");
    set
};

#[rustfmt::skip]
const THEROES: [RomEntry; 10] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "t-hero-epm1.u0127", 0x09db7195, "6aa5aa80e3b74e405ed8f1b9b801ce4367756986"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "t-hero-epm0.u0129", 0x2d4e3310, "7c3284a2adc7943db50933a209d037422f87f80b"),
    rom("sprites0", 0x000000, 0x400000, Linear, "t-hero-obj1.u0736", 0x35090f7c, "035e6c12a87d9c7241eea34fc7e2170bec842acc"),
    rom("sprites0", 0x400000, 0x400000, Linear, "t-hero-obj2.u0738", 0x71605108, "6070c26d8f22fafc81d97cacfef96ae652e355d0"),
    rom("layer0", 0x000000, 0x400000, Linear, "t-hero-bg1.u0999", 0x47b0fb40, "a7217b3d805b4255c589821cdadd9b190cada525"),
    rom("layer1", 0x000000, 0x400000, Linear, "t-hero-bg2.u0995", 0xb16237a1, "66aed2c5036492a17d20de90333e172a6f117851"),
    rom("layer2", 0x000000, 0x400000, Linear, "t-hero-bg3.u0998", 0x08eb5604, "3d32966708c73198272c40e6ddc680bf4c7919eb"),
    rom("ymz", 0x000000, 0x400000, Linear, "crvsaders-snd1.u0447", 0x92770a52, "81f6835e1b45eb0f367e4586fdda92466f02edb9"),
    rom("ymz", 0x400000, 0x400000, Linear, "crvsaders-snd2.u0454", 0x329ae1cf, "0c5e5074a5d8f4fb85ab4893bc953f192dcb301a"),
    rom("ymz", 0x800000, 0x400000, Linear, "t-hero-snd3.u0455", 0x52b0b2c0, "6e96698905391c21a4fedd60e2768734b58add4e"),
];

#[rustfmt::skip]
const THEROESA: [RomEntry; 10] = {
    let mut set = THEROES;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "u0127", 0xa2c599a7, "6f78e4171dbe587e997b1453ab7cb933a23e671f");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "u0129", 0xf205a715, "baa94f5d6a5e3505ffab35c312686f1dc5ac15ef");
    set
};

#[rustfmt::skip]
const UOPOKO: [RomEntry; 6] = [
    rom("maincpu", 0x000000, 0x080000, Load16Byte, "u26.u26", 0xb445c9ac, "4dda1c6e19de629ea4d9061560c32a9f0deabd53"),
    rom("maincpu", 0x000001, 0x080000, Load16Byte, "u25.u25", 0xa1258482, "7f4adc4a6d069032aaf3d93eb60fde16b59483f8"),
    rom("sprites0", 0x000000, 0x400000, Linear, "cave_cv-02_u33.u33", 0x5d142ad2, "f26abcf7a625a322b83df44fbd6e852bfb03663c"),
    rom("layer0", 0x000000, 0x400000, Linear, "cave_cv-02_u49.u49", 0x12fb11bb, "953df1b16b5c9a6c3eb2fdebec4669a879270e73"),
    rom("ymz", 0x000000, 0x200000, Linear, "cave_cv-02_u4.u4", 0xa2d0d755, "f8493ef7f367f3dc2a229ba785ac67bc5c2c54c0"),
    rom("eeprom", 0x000000, 0x000080, Linear, "eeprom-uopoko.bin", 0xf4a24b95, "4043f0ffed24e38b4f7dbe1a5a4a9e79bdde7dfd"),
];

#[rustfmt::skip]
const UOPOKOJ: [RomEntry; 6] = {
    let mut set = UOPOKO;
    set[0] = rom("maincpu", 0x000000, 0x080000, Load16Byte, "u26j.u26", 0xe7eec050, "cf3a77741029f96dbbec5ca7217a1723e4233cff");
    set[1] = rom("maincpu", 0x000001, 0x080000, Load16Byte, "u25j.u25", 0x68cb6211, "a6db0bc2e3e54b6992a44b7d52395917e66db49b");
    set
};

#[rustfmt::skip]
const KOROKORO: [RomEntry; 5] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "mp-001_ver07.u0130", 0x86c7241f, "c9f0ab63c4fe36df1300445e9bb0d5c6a1bb733f"),
    rom("sprites0", 0x000000, 0x100000, Linear, "mp-001_ver01.u1066", 0xc5c6af7e, "13ac26fd703672a01d629be4e5efe9fb8720a4fb"),
    rom("sprites0", 0x100000, 0x080000, Linear, "mp-001_ver01.u1051", 0xfe5e28e8, "44da1a7d813b149f9bae351bbcbd0bc2d4c70e10"),
    rom("layer0", 0x000000, 0x100000, Linear, "mp-001_ver01.u1060", 0xec9cf9d8, "32fa7120e30c14e484de3b3a9c93efe3654d43c8"),
    rom("ymz", 0x000000, 0x100000, Linear, "mp-001_ver01.u1186", 0xd16e7c5d, "1f825ace3ed2e23c8d3212320c4645d3d52214c7"),
];

#[rustfmt::skip]
const CRUSHERM: [RomEntry; 6] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "mp-003ver01.u0130", 0xa4f56e6b, "1d3af7602c48a6b6c76c376dbc8ad3823b56868a"),
    rom("sprites0", 0x000000, 0x100000, Linear, "mp-003ver01.u1067", 0x268a4921, "8bb818466616051af01680b381af53b8b6a18428"),
    rom("sprites0", 0x100000, 0x100000, Linear, "mp-003ver01.u1066", 0x79e77a6e, "9d03dd083769851d628ba6b3d77cfde9603e74f4"),
    rom("layer0", 0x000000, 0x100000, Linear, "mp-003ver01.u1060", 0x7661893e, "d51645c96247b039214393ba5eae7357144dfd65"),
    rom("ymz", 0x000000, 0x100000, Linear, "mp-003ver01.u1186", 0xc3aeb745, "1bb8ab0512a9a9b0d3ce15f90b49cda431fb14eb"),
    rom("ymz", 0x100000, 0x100000, Linear, "mp-003ver01.u1187", 0xd9312497, "a349cfdbcad96701a74f06394e87f0e0614e115d"),
];

#[rustfmt::skip]
const TEKKENCW: [RomEntry; 6] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "mpr0.u41", 0x5b8919f3, "580298b6dc36527ab69889c848acab97726a6cc6"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "obj0.u52", 0x6d3c0c76, "92f9c9beae222a2c2a3242f812030e08036c9963"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "obj1.u53", 0x8069b731, "9f0409c28466503092b74f635602962d9f127de8"),
    rom("layer0", 0x000000, 0x040000, Load16Byte, "cha0.u60", 0x2a245ade, "7217017975c88c3edea613152ee6f2158f8777d7"),
    rom("layer0", 0x000001, 0x040000, Load16Byte, "cha1.u61", 0x43f62cce, "aa12ed0ccb94115ff8f9acf17850e1186c68bcf9"),
    rom("oki1", 0x000000, 0x040000, Linear, "voi0.u27", 0x3bcd9b7d, "7ecb47127733187f385a75b9db655e35c249de18"),
];

#[rustfmt::skip]
const TEKKENBS: [RomEntry; 6] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "tbs1_mpr-0a.u41", 0x625487d3, "6bdc0f0f9877eeb1041f8f5b0d44e41b83ddcc76"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "tbs1_obj-0a.u52", 0xa870481b, "644370e10b197832ee828b22e43f114d40740432"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "tbs1_obj-1a.u53", 0x73d8f520, "70ab5abeeaf0b3f5a263a7ece21d000a27148994"),
    rom("layer0", 0x000000, 0x080000, Load16Byte, "tbs1_cha-0a.u60", 0x73e5c069, "5e4e8a0bc1fdf57e4cdf7075704dc0b60d9629e3"),
    rom("layer0", 0x000001, 0x080000, Load16Byte, "tbs1_cha-1a.u61", 0xf41d3f2f, "d44f1506110fe9b7ef74ca05874146526ddaf020"),
    rom("oki1", 0x000000, 0x040000, Linear, "tbs1_voi-0a.u27", 0xbdccb92e, "7efcce4028fe492891e6f47b266d68a22dbe4c63"),
];

#[rustfmt::skip]
const TJUMPMAN: [RomEntry; 8] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "tj1_mpr-0c.u41", 0xde3030b8, "5f2165ea039c34cab605ebddc0b61eadc47b1532"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "tj1_obj-0a.u52", 0xb42cf8e8, "9ed7fb3574ed163a81f34a0d8cfa7a4661439932"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "tj1_obj-1a.u53", 0x5f0124d7, "4d9cfa464159998c176a178c668273d128dedff8"),
    rom("layer0", 0x000000, 0x040000, Load16Byte, "tj1_cha-0a.u60", 0x8aa08a38, "92b4df72fb8a833bb686ea478811243c5b868470"),
    rom("layer0", 0x000001, 0x040000, Load16Byte, "tj1_cha-1a.u61", 0x50072c82, "f8823e5a865afb8824cafd3b6483e2b6250ee77f"),
    rom("oki1", 0x000000, 0x040000, Linear, "tj1_voi-0a.u27", 0xb5693aae, "8887ae98030cb5d184e3d57d2b4e48bf1e76a232"),
    rom("plds", 0x000000, 0x000117, Linear, "n44u1g.u1", 0xe226ec18, "c14098e06413d6fc88926e31538d496ef7314903"),
    rom("plds", 0x000117, 0x000117, Linear, "n44u3b.u3", 0x4cd79750, "cfb3331cd8bb2eaaf5d2a80ae76a5a15ae92d379"),
];

#[rustfmt::skip]
const PACSLOT: [RomEntry; 7] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "pa1-mprob.u41", 0x56281370, "b75a7c5997adac14486cef7be4e41d113c86021f"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "pa1-obj0.u52", 0xbf9232ce, "9a887a964e9a75e16c59dcf217c664404e74cc2a"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "pa1-obj1.u53", 0x6eb76a04, "66c8e36bee4439c203a02b30898e4f741205d681"),
    rom("layer0", 0x000000, 0x040000, Load16Byte, "pa1-cha0.u60", 0x314b51a6, "eef102c4f0c0e0f668a7cf228cd4fbe45b2ce45f"),
    rom("layer0", 0x000001, 0x040000, Load16Byte, "pa1-cha1.u61", 0xf7a2c846, "3b505a7a3c7f30e6cd87803f5ae7e962205fc1f0"),
    rom("oki1", 0x000000, 0x040000, Linear, "pa1-voi0.u27", 0xe3e623e1, "396accc7f7384277b700f019b5083def8a48ccd7"),
    rom("plds", 0x00022e, 0x000117, Linear, "n44u51a.u51", 0x3c5e9bc5, "b4e04c4fa91ff33542b73971f67e71d13e24c5ec"),
];

#[rustfmt::skip]
const PACEIGHT: [RomEntry; 9] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "pae1-mpro.u41", 0xbb026f97, "70d48f05275c64b25f37f03206219ef3ee9c0ee2"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "pae1-obj0.u52", 0x2cd99155, "146ed2b3f2763232a60e6b238a16067d3ccfa959"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "pae1-obj1.u53", 0x9ae2685b, "5eed5f00d28d803358c8ffaf42c4979af23a0a8c"),
    rom("layer0", 0x000000, 0x040000, Load16Byte, "pae1-cha0.u60", 0x757263e3, "668060e9e209752474f48362752a3f819ff82d72"),
    rom("layer0", 0x000001, 0x040000, Load16Byte, "pae1-cha1.u61", 0x0396d241, "79382805fa4486d8dae792f9afc0f02aee1bbb33"),
    rom("oki1", 0x000000, 0x040000, Linear, "pae1-vo10.u27", 0x0be7b94f, "4179e2ab2d2d1df0cc6cfd71e277ea114578f147"),
    rom("plds", 0x000000, 0x000117, Linear, "n44u1c.u1", 0x903fc2d8, "becbae356efde873225ef64af462d9702aac03f0"),
    rom("plds", 0x000117, 0x000117, Linear, "n44u3c.u3", 0x72201412, "6ad7d22e612e27343eac5c38f00d548df644d52c"),
    rom("plds", 0x00022e, 0x000117, Linear, "n44u51a.u51", 0x3c5e9bc5, "b4e04c4fa91ff33542b73971f67e71d13e24c5ec"),
];

#[rustfmt::skip]
const PACCARN: [RomEntry; 6] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "pl1-mpr0b.u41", 0xef6b08ea, "61fe4db433a154233c4e1efd248ad51ba1d265d0"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "pl1-obj0.u52", 0x1dd7c292, "e78d4be35c24616a1954910039e381869246a246"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "pl1-obj1.u53", 0x7b9935d0, "ef05230689124d0999ba9e472968e04d6e75c405"),
    rom("layer0", 0x000000, 0x040000, Load16Byte, "pl1-cha0.u60", 0x7977662e, "5aaa69ffaa62b20196a7b638232716b7c6391490"),
    rom("layer0", 0x000001, 0x040000, Load16Byte, "pl1-cha1.u61", 0x2150eafa, "e744a0861ee8a76c2bb24f681df38966df5dc9f0"),
    rom("oki1", 0x000000, 0x040000, Linear, "pl1-voi0.u27", 0xe22b87e3, "83a6952fb0f695bb74cc5a3a1e24a916b6de9c8e"),
];

#[rustfmt::skip]
const JUMBOGOD: [RomEntry; 7] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "jg1-mpro.u41", 0xe57c842b, "a85ed036c36215d20ff95f5aaafdc5d5ef6bb94a"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "jg1-obj0.u52", 0x6ee8b190, "5dc3f8ee6ed71f80e0b1612c9440d1dd100c1181"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "jg1-obj1.u53", 0x460658cd, "2af915b161355907025f0705a44bf0de8e6c7dcd"),
    rom("layer0", 0x000000, 0x080000, Load16Byte, "jg1-cha0.u60", 0x88a86c34, "f2e9e235cfde9b8afc79fc88e5b7090ba134445b"),
    rom("layer0", 0x000001, 0x080000, Load16Byte, "jg1-cha1.u61", 0x55bd8830, "efecb20bb699b05bcefa011402d0dcc234e2696a"),
    rom("oki1", 0x000000, 0x040000, Linear, "jg1-voi1.u27", 0x94d1361a, "b693bff50cbbf75328959508fd912bd3061a2677"),
    rom("oki2", 0x000000, 0x040000, Linear, "jg1-voi2.u32", 0x82d40b9a, "4d8e7d994da96a40918ee9791a31d8c189b38e40"),
];

#[rustfmt::skip]
const CELLAGE: [RomEntry; 6] = [
    rom("maincpu", 0x000000, 0x080000, Load16WordSwap, "sra143.u41", 0x4e3e8ac5, "e58255c0ac85849e92c46a118cf3c47edcaa8b86"),
    rom("layer0", 0x000000, 0x080000, Load16Byte, "sra243.u60", 0xc117ba37, "00398a5acd49c39afe9342fabcd4e2b63905ecb8"),
    rom("oki1", 0x000000, 0x040000, Linear, "sra310.u27", 0xcb22e32e, "a1c335c2dda32e1b319d7edf7e76b559545e33ab"),
    rom("oki2", 0x000000, 0x040000, Linear, "sra410.u32", 0x502a86ca, "7f14352298a4cb641970804586e1ebc640ec72c8"),
    rom("plds", 0x000000, 0x000117, Linear, "n44u1j.u1", 0x2d8e06e1, "91e2a593ee83411c1c46be2b790c7acaa04b1e3e"),
    rom("plds", 0x000117, 0x000117, Linear, "n44u3j.u3", 0x5b12591d, "ed0fc64da0c9252fc67c1a63a871224719a20544"),
];

#[rustfmt::skip]
const PPSATAN: [RomEntry; 18] = [
    rom("maincpu", 0x000000, 0x020000, Load16Byte, "66a5.u79", 0x60efeed3, "72095cef77065a8f1089273050f60a2e99582cf1"),
    rom("maincpu", 0x000001, 0x020000, Load16Byte, "43b1.u61", 0xf14e6287, "75c0465780a10ec8f533349b008f0d489bf362a5"),
    rom("sprites0", 0x000000, 0x080000, Load16Byte, "ver1.0.u27", 0xd1b02639, "19bbcf951a6ace91da72af9232f3d808afa8416c"),
    rom("sprites0", 0x000001, 0x080000, Load16Byte, "ver1.0.u17", 0xc66730ca, "75c18c80c1d2ced69edd4f013685c4eaf015049c"),
    rom("sprites1", 0x000000, 0x080000, Load16Byte, "ver1.0.u13", 0x24c31e01, "c2c96bdd0a2a764ac0e1c8d64334d0ab76c46aa5"),
    rom("sprites1", 0x000001, 0x080000, Load16Byte, "ver1.0.u19", 0xffbc6284, "05a735f3193218d32ad253c5abe21e1d00d1a5ca"),
    rom("sprites2", 0x000000, 0x080000, Load16Byte, "ver1.0.u15", 0x24c31e01, "c2c96bdd0a2a764ac0e1c8d64334d0ab76c46aa5"),
    rom("sprites2", 0x000001, 0x080000, Load16Byte, "ver1.0.u23", 0xffbc6284, "05a735f3193218d32ad253c5abe21e1d00d1a5ca"),
    rom("layer0", 0x000000, 0x080000, Linear, "ver1.0.u57", 0x5faa697a, "308ea0a4dee7510b3bdd1b3b3c0a86c6508df40b"),
    rom("layer1", 0x000000, 0x080000, Linear, "ver1.0.u49", 0xf21787b0, "e29ffcf948ef55f8ee11949903e5a363e6c4fa44"),
    rom("layer2", 0x000000, 0x080000, Linear, "ver1.0.u53", 0xf21787b0, "e29ffcf948ef55f8ee11949903e5a363e6c4fa44"),
    rom("oki1", 0x000000, 0x080000, Linear, "7a1f.u83", 0x2ae77933, "a5eb0915813efd538b0812a6bbd5239b4b203f4a"),
    rom("plds", 0x000000, 0x000117, Linear, "u90.u90", 0xdae5e82a, "718ad537a917a0fdc3ef3c2307f04499a0029451"),
    rom("plds", 0x000000, 0x000117, Linear, "u91.u91", 0x28382623, "9fd4b4964f71807ae35a92bd5e81d6d1a5fdf469"),
    rom("plds", 0x000000, 0x000117, Linear, "u92.u92", 0x40b16ace, "1cdf39743713109e9510aeb6323df2bedfddbeb1"),
    rom("plds", 0x000000, 0x000117, Linear, "u94.u94", 0xeefe343a, "c7627d20711c3bf00f5d498d67ff43c8a0962a23"),
    rom("plds", 0x000000, 0x000117, Linear, "u95.u95", 0xb1a78112, "65a4da294c74ce4d36ceead8284b79be6cbb6379"),
    rom("plds", 0x000000, 0x000117, Linear, "u111.u111", 0x7f93cbdd, "7432b21c83249ab53d8f37e0c6fffd28f8de4ef3"),
];

const fn game(
    short_name: &'static str,
    description: &'static str,
    year: &'static str,
    manufacturer: &'static str,
    parent: Option<&'static str>,
    roms: &'static [RomEntry],
    board: Board,
) -> MachineMetadata {
    let (screen_width, screen_height) = board.display();
    MachineMetadata {
        short_name,
        description,
        year,
        manufacturer,
        platform: PlatformKind::Cave,
        clone_of: parent,
        rom_of: parent,
        screen_width,
        screen_height,
        refresh_hz: 57.550_645,
        is_bios: false,
        is_synthetic_demo: false,
        roms,
    }
}

const ATLUS: &str = "Cave (Atlus license)";
const NIHON: &str = "Cave (Nihon System license)";

#[rustfmt::skip]
pub static CAVE_MACHINES: &[MachineMetadata] = &[
    game("ddonpach", "DoDonPachi (World, 1997 2/ 5 Master Ver.)", "1997", ATLUS, None, &DDONPACH, Board::Ddonpach),
    game("ddonpachj", "DoDonPachi (Japan, 1997 2/ 5 Master Ver.)", "1997", ATLUS, Some("ddonpach"), &DDONPACHJ, Board::Ddonpach),
    game("ddonpacha", "DoDonPachi (2012/02/12 Arrange Ver. 1.1) (hack)", "2012", "hack (trap15)", Some("ddonpach"), &DDONPACHA, Board::Ddonpach),
    game("donpachi", "DonPachi (US)", "1995", ATLUS, None, &DONPACHI, Board::Donpachi),
    game("donpachij", "DonPachi (Japan)", "1995", ATLUS, Some("donpachi"), &DONPACHIJ, Board::Donpachi),
    game("donpachijs", "DonPachi (Japan, Satsuei version)", "1995", ATLUS, Some("donpachi"), &DONPACHIJS, Board::Donpachi),
    game("donpachikr", "DonPachi (Korea)", "1995", ATLUS, Some("donpachi"), &DONPACHIKR, Board::Donpachi),
    game("donpachihk", "DonPachi (Hong Kong)", "1995", ATLUS, Some("donpachi"), &DONPACHIHK, Board::Donpachi),
    game("esprade", "ESP Ra.De. (World, 1998 4/22 International Ver.)", "1998", ATLUS, None, &ESPRADE, Board::Esprade),
    game("espradej", "ESP Ra.De. (Japan, 1998 4/21 Master Ver.)", "1998", ATLUS, Some("esprade"), &ESPRADEJ, Board::Esprade),
    game("espradejo", "ESP Ra.De. (Japan, 1998 4/14 Master Ver.)", "1998", ATLUS, Some("esprade"), &ESPRADEJO, Board::Esprade),
    game("guwange", "Guwange (Japan, 1999 6/24 Master Ver 16:55)", "1999", ATLUS, None, &GUWANGE, Board::Guwange),
    game("guwanges", "Guwange (Japan, 2000 7/ 7 Special Ver 13:22)", "1999", ATLUS, Some("guwange"), &GUWANGES, Board::Guwange),
    game("feversos", "Fever SOS (World, 98/09/25 VER)", "1998", NIHON, None, &FEVERSOS, Board::Feveron),
    game("dfeveron", "Dangun Feveron (Japan, 98/09/17 VER.)", "1998", NIHON, Some("feversos"), &DFEVERON, Board::Feveron),
    game("agallet", "Air Gallet (Europe)", "1996", "Gazelle (Banpresto license)", None, &AGALLET, Board::Agallet),
    game("agalleta", "Air Gallet (older, Europe)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETA, Board::Agallet),
    game("agalletah", "Air Gallet (older, Hong Kong)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETAH, Board::Agallet),
    game("agalletaj", "Akuu Gallet (older, Japan)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETAJ, Board::Agallet),
    game("agalletak", "Air Gallet (older, Korea)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETAK, Board::Agallet),
    game("agalletat", "Air Gallet (older, Taiwan)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETAT, Board::Agallet),
    game("agalletau", "Air Gallet (older, USA)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETAU, Board::Agallet),
    game("agalleth", "Air Gallet (Hong Kong)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETH, Board::Agallet),
    game("agalletj", "Akuu Gallet (Japan)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETJ, Board::Agallet),
    game("agalletk", "Air Gallet (Korea)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETK, Board::Agallet),
    game("agallett", "Air Gallet (Taiwan)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETT, Board::Agallet),
    game("agalletu", "Air Gallet (USA)", "1996", "Gazelle (Banpresto license)", Some("agallet"), &AGALLETU, Board::Agallet),
    game("gaia", "Gaia Crusaders", "1999", "Noise Factory", None, &GAIA, Board::Gaia),
    game("hotdogst", "Hotdog Storm (Korea)", "1996", "Marble (Ace International license)", None, &HOTDOGST, Board::Hotdogst),
    game("metmqstr", "Metamoqester (World)", "1995", "Banpresto / Pandorabox", None, &METMQSTR, Board::Metmqstr),
    game("nmaster", "Oni - The Ninja Master (Japan)", "1995", "Banpresto / Pandorabox", Some("metmqstr"), &NMASTER, Board::Metmqstr),
    game("theroes", "Thunder Heroes (set 1)", "2001", "Primetek Investments", None, &THEROES, Board::Gaia),
    game("theroesa", "Thunder Heroes (set 2)", "2001", "Primetek Investments", Some("theroes"), &THEROESA, Board::Gaia),
    game("uopoko", "Puzzle Uo Poko (World)", "1998", "Cave (Jaleco license)", None, &UOPOKO, Board::Uopoko),
    game("uopokoj", "Puzzle Uo Poko (Japan)", "1998", "Cave (Jaleco license)", Some("uopoko"), &UOPOKOJ, Board::Uopoko),
    game("korokoro", "Koro Koro Quest (Japan)", "1999", "Takumi", None, &KOROKORO, Board::Korokoro),
    game("crusherm", "Crusher Makochan (Japan)", "1999", "Takumi", None, &CRUSHERM, Board::Crusherm),
    game("tekkencw", "Tekken Card World", "1997", "Namco", None, &TEKKENCW, Board::Tekkencw),
    game("tekkenbs", "Tekken Battle Scratch", "1998", "Namco", None, &TEKKENBS, Board::Tekkenbs),
    game("tjumpman", "Tobikose! Jumpman", "1999", "Namco", None, &TJUMPMAN, Board::Tjumpman),
    game("pacslot", "Pac-Slot", "1996", "Namco", None, &PACSLOT, Board::Pacslot),
    game("paceight", "Pac-Eight", "1996", "Namco", None, &PACEIGHT, Board::Paceight),
    game("paccarn", "Pac-Carnival", "1996", "Namco", None, &PACCARN, Board::Paccarn),
    game("jumbogod", "Jumbo Godzilla", "1995", "Namco", None, &JUMBOGOD, Board::Jumbogod),
    game("cellage", "Cellage", "1996", "Yujin / Namco", None, &CELLAGE, Board::Cellage),
    game("ppsatan", "Poka Poka Satan (Japan)", "1996", "Kato Seisakujo Co., Ltd.", None, &PPSATAN, Board::Ppsatan),
];

pub fn find_cave_machine(name: &str) -> Option<&'static MachineMetadata> {
    CAVE_MACHINES
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(name))
}

pub(crate) fn board_for_machine(name: &str) -> Board {
    let meta = find_cave_machine(name).expect("board selection requires a registered CAVE set");
    match meta.clone_of.unwrap_or(meta.short_name) {
        "ddonpach" => Board::Ddonpach,
        "donpachi" => Board::Donpachi,
        "esprade" => Board::Esprade,
        "guwange" => Board::Guwange,
        "feversos" => Board::Feveron,
        "agallet" => Board::Agallet,
        "gaia" => Board::Gaia,
        "theroes" => Board::Gaia,
        "hotdogst" => Board::Hotdogst,
        "metmqstr" => Board::Metmqstr,
        "uopoko" => Board::Uopoko,
        "korokoro" => Board::Korokoro,
        "crusherm" => Board::Crusherm,
        "tekkencw" => Board::Tekkencw,
        "tekkenbs" => Board::Tekkenbs,
        "tjumpman" => Board::Tjumpman,
        "pacslot" => Board::Pacslot,
        "paceight" => Board::Paceight,
        "paccarn" => Board::Paccarn,
        "jumbogod" => Board::Jumbogod,
        "cellage" => Board::Cellage,
        "ppsatan" => Board::Ppsatan,
        _ => unreachable!("CAVE board missing for {name}"),
    }
}

pub(crate) fn load_roms(
    meta: &MachineMetadata,
    loader: &RomSetLoader,
) -> Result<LoadedRomSet, CoreError> {
    let mut roms = loader.load_verified(meta)?;
    let board = board_for_machine(meta.short_name);
    // These boards connect the upper half of a two-megabyte chip at
    // the same address as the lower half. Audit the entire dump first.
    let overlays: &[(&str, usize)] = match board {
        Board::Agallet => &[("layer0", 0), ("layer2", 0x200000)],
        Board::Metmqstr => &[
            ("layer0", 0),
            ("layer1", 0),
            ("layer2", 0),
            ("oki1", 0),
            ("oki2", 0),
        ],
        _ => &[],
    };
    for &(name, offset) in overlays {
        let region = roms
            .regions
            .get_mut(name)
            .filter(|r| r.len() == offset + 0x200000)
            .ok_or_else(|| CoreError::InvalidState(format!("invalid {name} overlay size")))?;
        region.copy_within(offset + 0x100000.., offset);
        region.truncate(offset + 0x100000);
    }
    if board == Board::Cellage {
        // The same ROM drives both byte lanes.
        if let Some(data) = roms.regions.get_mut("layer0") {
            for [even, odd] in data.as_chunks_mut::<2>().0 {
                *odd = *even;
            }
        }
    }
    if board == Board::Ppsatan {
        for region in ["sprites0", "sprites1", "sprites2"] {
            if let Some(data) = roms.regions.get_mut(region) {
                data.resize(0x200000, 0);
            }
        }
    }
    if board == Board::Guwange {
        // Both 4 MiB ROMs in the upper pair are mapped twice. Mirror the
        // interleaved 8 MiB bank so the renderer sees the full 32 MiB region.
        let sprites = roms
            .regions
            .get_mut("sprites0")
            .filter(|region| region.len() == 0x180_0000)
            .ok_or_else(|| CoreError::InvalidState("invalid Guwange sprite region".into()))?;
        sprites.extend_from_within(0x100_0000..);
    }
    Ok(roms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_sets_have_complete_board_layouts() {
        let mut names = std::collections::HashSet::new();
        for meta in CAVE_MACHINES {
            assert!(names.insert(meta.short_name));
            let board = board_for_machine(meta.short_name);
            assert_eq!(meta.platform, PlatformKind::Cave);
            if let Some(parent) = meta.clone_of {
                let base = find_cave_machine(parent).unwrap();
                assert_eq!(board, board_for_machine(parent));
                assert_eq!(meta.roms.len(), base.roms.len());
                for (chip, original) in meta.roms.iter().zip(base.roms) {
                    assert_eq!(chip.region, original.region);
                    assert_eq!(chip.offset, original.offset);
                    assert_eq!(chip.size, original.size);
                    assert_eq!(chip.mode, original.mode);
                }
            }
            let has = |region| meta.roms.iter().any(|rom| rom.region == region);
            for region in ["maincpu", "layer0"] {
                assert!(has(region), "{} is missing {region}", meta.short_name);
            }
            assert_eq!(has("sprites0"), board != Board::Cellage);
            assert_eq!(has("layer1"), board != Board::Uopoko && !board.medal());
            assert_eq!(
                has("layer2"),
                !matches!(board, Board::Feveron | Board::Uopoko) && !board.medal()
            );
            assert_eq!(
                has("ymz"),
                board != Board::Donpachi
                    && board != Board::Ppsatan
                    && !board.z80()
                    && !board.namco()
            );
            assert_eq!(has("audiocpu"), board.z80());
            assert_eq!(
                has("oki1"),
                board == Board::Donpachi || board == Board::Ppsatan || board.z80() || board.namco()
            );
            assert_eq!(
                has("oki2"),
                matches!(
                    board,
                    Board::Donpachi
                        | Board::Agallet
                        | Board::Metmqstr
                        | Board::Jumbogod
                        | Board::Cellage
                )
            );
            assert_eq!(
                has("eeprom"),
                !matches!(board, Board::Gaia | Board::Metmqstr | Board::Ppsatan) && !board.medal()
            );
            assert_eq!((meta.screen_width, meta.screen_height), board.display());
        }
        assert_eq!(board_for_machine("DFEVERON"), Board::Feveron);
        assert!(find_cave_machine("unknown").is_none());
    }

    #[test]
    #[ignore = "requires RMAME_ROMPATH containing all registered CAVE sets"]
    fn verify_cave_roms_and_reset_vectors() {
        let paths = std::env::var("RMAME_ROMPATH").expect("set RMAME_ROMPATH");
        let loader = RomSetLoader::from_rompath_str(&paths);
        for meta in CAVE_MACHINES {
            let name = meta.short_name;
            let roms = load_roms(meta, &loader).unwrap_or_else(|err| panic!("{name}: {err}"));
            let cpu = roms.region("maincpu").unwrap();
            let stack = u32::from_be_bytes(cpu[..4].try_into().unwrap());
            let pc = u32::from_be_bytes(cpu[4..8].try_into().unwrap());
            let board = board_for_machine(name);
            let stack_base = match board {
                Board::Guwange => 0x200000,
                Board::Hotdogst | Board::Korokoro => 0x300000,
                Board::Crusherm => 0x340000,
                Board::Ppsatan => 0x040000,
                Board::Metmqstr => 0xf08000,
                _ => 0x100000,
            };
            assert!(
                (stack_base..=(stack_base | 0xffff) + 1).contains(&stack),
                "{name} stack {stack:#x}"
            );
            assert!(
                pc >= 8 && pc & 1 == 0 && (pc as usize) < cpu.len(),
                "{name}"
            );
            if let Some(image) = roms.region("eeprom") {
                assert_eq!(image.len(), 128);
            }
            if board == Board::Guwange {
                let sprites = roms.region("sprites0").unwrap();
                assert_eq!(sprites.len(), 0x200_0000);
                assert!(sprites[0x100_0000..0x180_0000] == sprites[0x180_0000..]);
            }
            if board == Board::Donpachi {
                let oki2 = roms.region("oki2").unwrap();
                assert!(roms.region("oki1").unwrap() == &oki2[0x10_0000..]);
            }
            eprintln!("{name} verified, reset PC {pc:#08x}");
        }
    }
}
