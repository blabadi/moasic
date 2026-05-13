mod app;
mod commands;
mod layout;
mod model;
mod runtime;
mod state;

fn main() -> anyhow::Result<()> {
    app::run()
}
