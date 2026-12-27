mod cli;
mod gamepads;
mod panels;
mod state;
mod window;

fn main() -> anyhow::Result<()> {
    cli::run()
}
