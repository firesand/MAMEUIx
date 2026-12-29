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
pub use launcher::{GameExit, PluginSupport, launch_game_monitored, verify_plugin_support};
pub(crate) use launcher::{VerificationSearchPaths, rom_folders};
pub use scanner::GameScanner;
pub use software_list::{SoftwareEntry, SoftwareListLoader, SoftwareListSummary};
