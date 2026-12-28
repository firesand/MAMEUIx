mod bgfx;
mod category_loader;
mod launcher;
pub mod rmame;
mod scanner;
mod software_list;

pub use bgfx::{
    BgfxChainInfo, discover_bgfx_chains, discover_bgfx_chains_in_dirs, strip_json_comments,
};
pub use category_loader::{CategoryLoader, CategorySourceMetadata};
pub use launcher::{
    GameSessionEnded, PluginSupport, launch_game, launch_game_watched,
    launch_game_watched_with_repaint, launch_game_with_software, verify_plugin_support,
};
pub use scanner::GameScanner;
pub use software_list::{SoftwareEntry, SoftwareListLoader, SoftwareListSummary};
