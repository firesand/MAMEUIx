mod category_loader;
mod launcher;
mod scanner;
mod software_list;

pub use category_loader::CategoryLoader;
pub(crate) use launcher::VerificationSearchPaths;
pub use launcher::{GameExit, launch_game_monitored, verify_plugin_support};
pub use scanner::GameScanner;
pub use software_list::{SoftwareEntry, SoftwareListLoader, SoftwareListSummary};
