/// Layer kinds drawn by CPS-A-01 / CPS-B-xx.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpsLayer {
    Sprites = 0,
    Scroll1 = 1,
    Scroll2 = 2,
    Scroll3 = 3,
}

/// Which 32-bit half of a 64-bit GFX ROM row an 8x8 Scroll 1 tile reads from,
/// together with physical 128-byte tile bank offset remapping performed by CPS-B PALs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GfxMapperKind {
    /// Linear 1:1 addressing (`cps1_demo`, `CPS-2`).
    Linear,
    /// Street Fighter II, parent set.
    Stf29,
    /// Final Fight, parent set.
    S224b,
    /// `DM620` (*Ghouls'n Ghosts*): 3 MiB GFX
    Dm620,
    /// `ST24M1` (*Strider*): 3 MB GFX
    St24m1,
    /// `YI24B` (*1941: Counter Attack*): 2 MB GFX
    Yi24b,
    /// `O224B` (*Mercs*): 2.5 MB GFX
    O224b,
    /// `KR63B` (*Knights of the Round*): 4 MB GFX
    Kr63b,
}

impl GfxMapperKind {
    /// Physical 128-byte block and byte offset within that block.
    /// Each 64-byte Scroll 1 code holds two 8x8 tiles side by side.
    /// The tile column picks the left or right four bytes of each row.
    #[inline]
    pub fn map_tile(self, layer: CpsLayer, code: usize) -> Option<(usize, usize)> {
        match self {
            Self::Linear => match layer {
                CpsLayer::Scroll1 => Some((code, 0)),
                CpsLayer::Sprites | CpsLayer::Scroll2 => Some((code, 0)),
                CpsLayer::Scroll3 => Some((code * 4, 0)),
            },
            // Work in the native code units for each layer. A 2 MiB bank
            // holds 0x8000 Scroll 1, 0x4000 Scroll 2 or 0x1000 Scroll 3 codes.
            // Outside the PAL's decoded range the layer is transparent.
            Self::Stf29 => match (layer, code) {
                (CpsLayer::Sprites, 0..=0x8fff) => Some((code, 0)),
                (CpsLayer::Scroll1, 0x4000..=0x4fff) => Some((0x8000 + code / 2, (code & 1) * 64)),
                (CpsLayer::Scroll2, 0x2800..=0x3fff) => Some((0x8000 + code, 0)),
                (CpsLayer::Scroll3, 0x0400..=0x07ff) => Some((0x8000 + code * 4, 0)),
                _ => None,
            },
            Self::S224b => match (layer, code) {
                (CpsLayer::Sprites, 0..=0x21ff) => Some((code, 0)),
                (CpsLayer::Scroll1, 0x4400..=0x4bff) => Some((code / 2, (code & 1) * 64)),
                (CpsLayer::Scroll2, 0x3000..=0x3fff) => Some((code, 0)),
                (CpsLayer::Scroll3, 0x0980..=0x0bff) => Some((code * 4, 0)),
                _ => None,
            },
            Self::Yi24b => match (layer, code) {
                (CpsLayer::Sprites, 0..=0x0fff) => Some((code, 0)),
                (CpsLayer::Scroll1, 0x4000..=0x47ff) => Some((code / 2, (code & 1) * 64)),
                (CpsLayer::Scroll2, 0x2400..=0x3fff) => Some((code, 0)),
                (CpsLayer::Scroll3, 0x0400..=0x07ff) => Some((code * 4, 0)),
                _ => None,
            },
            // DM620 maps two additional 512 KiB banks over the main 2 MiB.
            Self::Dm620 => match (layer, code) {
                (CpsLayer::Sprites, 0x1000..=0x1fff) => Some((0x5000 + (code & 0xfff), 0)),
                (CpsLayer::Scroll3, 0x1000..=0x17ff) => Some((0x4000 + (code & 0x3ff) * 4, 0)),
                (CpsLayer::Scroll1, _) => Some(((code & 0x7fff) / 2, (code & 1) * 64)),
                (CpsLayer::Scroll3, _) => Some(((code & 0xfff) * 4, 0)),
                _ => Some((code & 0x3fff, 0)),
            },
            Self::St24m1 | Self::O224b => match layer {
                CpsLayer::Scroll1 => {
                    let c = code & 0x1FFF;
                    Some((c, 0))
                }
                CpsLayer::Sprites | CpsLayer::Scroll2 => Some((code & 0x7FFF, 0)),
                CpsLayer::Scroll3 => Some(((code * 4) & 0x7FFF, 0)),
            },
            Self::Kr63b => {
                // Knights of the Round (4 MB = 0x8000 128B units)
                match layer {
                    CpsLayer::Scroll1 => Some((code & 0x3FFF, 0)),
                    CpsLayer::Sprites | CpsLayer::Scroll2 => Some((code & 0x7FFF, 0)),
                    CpsLayer::Scroll3 => Some(((code * 4) & 0x7FFF, 0)),
                }
            }
        }
    }
}

/// Hardware CPS-B-xx register offsets (relative to `0x800140`, in byte offsets `0x00..0x3E`).
#[derive(Debug, Clone, Copy)]
pub struct CpsBoardConfig {
    pub m68k_hz: u32,
    pub is_cps2: bool,
    pub has_qsound: bool,
    pub mapper: GfxMapperKind,
    /// Optional CPS-B chip ID register `(reg_byte_offset, id_value)`.
    pub cpsb_id: Option<(u8, u16)>,
    /// Optional hardware 16x16 unsigned multiplier `[factor1, factor2, result_lo, result_hi]`.
    pub mult_regs: Option<[u8; 4]>,
    /// Layer control register byte offset (`0x800140 + layer_ctrl_reg`).
    pub layer_ctrl_reg: u8,
    /// Per-board Scroll 1, 2 and 3 enable masks. Draw order is separate
    /// and always uses four two-bit fields starting at bit 6.
    pub layer_enable_masks: [u16; 3],
    /// Palette DMA page-enable register byte offset (`0x800140 + pal_ctrl_reg`).
    pub pal_ctrl_reg: u8,
    /// Priority mask registers `[pri0, pri1, pri2, pri3]` byte offsets.
    pub pri_regs: [u8; 4],
}

impl CpsBoardConfig {
    /// CPS-B-01 (`ghouls`, `strider`, `cps1_demo`)
    pub const fn cps_b_01(mapper: GfxMapperKind) -> Self {
        Self {
            m68k_hz: 10_000_000,
            is_cps2: false,
            has_qsound: false,
            mapper,
            cpsb_id: None,
            mult_regs: None,
            layer_ctrl_reg: 0x26,
            layer_enable_masks: [0x02, 0x04, 0x08],
            pal_ctrl_reg: 0x30,
            pri_regs: [0x28, 0x2A, 0x2C, 0x2E],
        }
    }

    /// CPS-B-04 (*Final Fight*)
    pub const fn cps_b_04(mapper: GfxMapperKind) -> Self {
        Self {
            m68k_hz: 10_000_000,
            is_cps2: false,
            has_qsound: false,
            mapper,
            cpsb_id: Some((0x20, 0x0004)),
            mult_regs: None,
            layer_ctrl_reg: 0x2E,
            layer_enable_masks: [0x02, 0x04, 0x08],
            pal_ctrl_reg: 0x2A,
            pri_regs: [0x26, 0x30, 0x28, 0x32],
        }
    }

    /// CPS-B-05 (*1941: Counter Attack*)
    pub const fn cps_b_05(mapper: GfxMapperKind) -> Self {
        Self {
            m68k_hz: 10_000_000,
            is_cps2: false,
            has_qsound: false,
            mapper,
            cpsb_id: Some((0x20, 0x0005)),
            mult_regs: None,
            layer_ctrl_reg: 0x28,
            layer_enable_masks: [0x02, 0x08, 0x20],
            pal_ctrl_reg: 0x32,
            pri_regs: [0x2a, 0x2c, 0x2e, 0x30],
        }
    }

    /// CPS-B-11 (Street Fighter II, World 910522).
    pub const fn cps_b_11(mapper: GfxMapperKind) -> Self {
        Self {
            cpsb_id: Some((0x32, 0x0401)),
            layer_enable_masks: [0x08, 0x10, 0x20],
            ..Self::cps_b_01(mapper)
        }
    }

    /// CPS-B-12 (*Mercs*)
    pub const fn cps_b_12(mapper: GfxMapperKind) -> Self {
        Self {
            m68k_hz: 10_000_000,
            is_cps2: false,
            has_qsound: false,
            mapper,
            cpsb_id: Some((0x32, 0x0402)),
            mult_regs: None,
            layer_ctrl_reg: 0x26,
            layer_enable_masks: [0x02, 0x04, 0x08],
            pal_ctrl_reg: 0x30,
            pri_regs: [0x28, 0x2A, 0x2C, 0x2E],
        }
    }

    /// Legacy profile, unused by the parent sf2 set.
    pub const fn cps_b_17(mapper: GfxMapperKind) -> Self {
        Self {
            m68k_hz: 10_000_000,
            is_cps2: false,
            has_qsound: false,
            mapper,
            cpsb_id: Some((0x30, 0x0E01)),
            mult_regs: Some([0x20, 0x22, 0x24, 0x26]),
            layer_ctrl_reg: 0x2C,
            layer_enable_masks: [0x02, 0x04, 0x08],
            pal_ctrl_reg: 0x2E,
            pri_regs: [0x28, 0x2A, 0x32, 0x34],
        }
    }

    /// CPS-B-21 (*SF2CE*, *Knights of the Round*, and *CPS-2*!)
    pub const fn cps_b_21(mapper: GfxMapperKind, m68k_hz: u32, is_cps2: bool) -> Self {
        Self {
            m68k_hz,
            is_cps2,
            has_qsound: is_cps2,
            mapper,
            cpsb_id: Some((0x32, 0x0F00)),
            mult_regs: Some([0x20, 0x22, 0x24, 0x26]),
            layer_ctrl_reg: 0x26,
            layer_enable_masks: [0x02, 0x04, 0x08],
            pal_ctrl_reg: 0x30,
            pri_regs: [0x28, 0x2A, 0x2C, 0x2E],
        }
    }
}
