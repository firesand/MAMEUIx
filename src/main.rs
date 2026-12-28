use anyhow::Result;
use eframe::egui;
use mameuix::app::MameApp;

fn main() -> Result<()> {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .try_init();

    let loaded = mameuix::config::load_config();
    let startup_config = &loaded.config;
    let width = startup_config
        .window_width
        .unwrap_or(startup_config.preferences.window_width)
        .clamp(320.0, 7680.0);
    let height = startup_config
        .window_height
        .unwrap_or(startup_config.preferences.window_height)
        .clamp(240.0, 4320.0);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([width, height])
        .with_decorations(true) // Keep decorations for window movement/resize
        .with_resizable(true)
        .with_transparent(false); // Disable transparency

    if startup_config.window_maximized {
        viewport = viewport.with_maximized(true);
    }
    if startup_config.preferences.fullscreen {
        viewport = viewport.with_fullscreen(true);
    }

    let options = eframe::NativeOptions {
        viewport,
        vsync: startup_config.preferences.vsync,
        ..Default::default()
    };

    eframe::run_native(
        "MAMEUIx",
        options,
        Box::new(|cc| Ok(Box::new(MameApp::new(cc, loaded)))),
    )
    .map_err(|e| anyhow::anyhow!("Failed to run app: {}", e))
}
