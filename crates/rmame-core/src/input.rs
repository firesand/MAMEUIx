/// Digital + 6-button arcade controls for a single player.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerInput {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// Up to 6 action buttons:
    /// - CPS-1 / CPS-2: `[LP, MP, HP, LK, MK, HK]`
    /// - Neo Geo: `[A, B, C, D, _, _]`
    pub buttons: [bool; 6],
    pub start: bool,
    pub coin: bool,
    /// Neo Geo select / game-select button (MVS/AES).
    pub select: bool,
}

/// Complete cabinet input snapshot for a single emulated frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArcadeInput {
    pub p1: PlayerInput,
    pub p2: PlayerInput,
    /// Extra players on multiplexed four-player adapters.
    pub p3: PlayerInput,
    pub p4: PlayerInput,
    /// Relative counts since last frame, X/Y for a trackball or two dials.
    pub motion: [i16; 2],
    /// Active touches in native screen coordinates on dual-panel cabinets.
    pub touch: [Option<[u16; 2]>; 2],
    /// Active high. A–G, H–N, then Pon, Chi, Kan, Ron and Reach.
    pub mahjong: [u8; 3],
    /// Service coin / cabinet service button.
    pub service: bool,
    /// Hardware test/configuration switch (F2 in MAME).
    pub test: bool,
    /// Optional 4 banks of 8-bit hardware DIP switches (active-high bit representation;
    /// individual board drivers invert to active-low where hardware requires).
    pub dip_switches: [u8; 4],
}
