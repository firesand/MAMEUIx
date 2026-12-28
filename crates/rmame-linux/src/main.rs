mod catalog;
mod cli;
mod gamepads;
mod panels;
mod picture;
mod settings;
mod sound;
mod state;
mod window;

fn main() -> std::process::ExitCode {
    match cli::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rmame: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
