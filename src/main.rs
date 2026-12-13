//! purepad — play an audio file to any output device.

mod audio;
mod cli;
mod ui;

use anyhow::Result;
use clap::Parser;

use cli::Cli;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    ui::run_gui(&cli)?;
    Ok(())
}
