//! The NEO-PCM2 chip scrambles the sample ROMs.

/// Swap the halves of every block. The first games do no more than that.
pub(super) fn halves(rom: &mut [u8], block: usize) {
    for block in rom.chunks_exact_mut(block) {
        let (a, b) = block.split_at_mut(block.len() / 2);
        a.swap_with_slice(b);
    }
}

/// Later games move the samples, cross two address lines and add a key.
pub(super) struct Pcm2 {
    start: usize,
    flip: usize,
    key: [u8; 8],
}

impl Pcm2 {
    pub(super) fn unscramble(&self, rom: &mut Vec<u8>) {
        const SIZE: usize = 0x1000000;
        rom.resize(SIZE, 0);
        let mut plain = vec![0; SIZE];
        for (i, out) in plain.iter_mut().enumerate() {
            let at = i ^ self.flip;
            let from = at & 0xfefffe | (at & 1) << 16 | at >> 16 & 1;
            *out = rom[(from + self.start) % SIZE] ^ self.key[i & 7];
        }
        *rom = plain;
    }
}

macro_rules! games {
    ($($name:ident $start:literal $flip:literal $key:expr;)*) => {$(
        pub(super) static $name: Pcm2 = Pcm2 { start: $start, flip: $flip, key: $key };
    )*};
}
games! {
    KOF2002 0x000000 0xa5000 [0xf9, 0xe0, 0x5d, 0xf3, 0xea, 0x92, 0xbe, 0xef];
    MATRIM 0xffce20 0x01000 [0xc4, 0x83, 0xa8, 0x5f, 0x21, 0x27, 0x64, 0xaf];
    MSLUG5 0xfe2cf6 0x4e001 [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e];
    SVC 0xffac28 0xc2000 [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e];
    SAMSHO5 0xfeb2c0 0x0a000 [0xcb, 0x29, 0x7d, 0x43, 0xd2, 0x3a, 0xc2, 0xb4];
    KOF2003 0xff14ea 0xa7001 [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62];
    SAMSH5SP 0xffb440 0x02000 [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62];
}
