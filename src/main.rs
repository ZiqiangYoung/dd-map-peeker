use std::io;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;

use dd_map_peeker::cli::Cli;
use dd_map_peeker::error::PeekerError;
use dd_map_peeker::game::assets::AssetResolver;
use dd_map_peeker::game::demo::build_demo_expedition_with_loc;
use dd_map_peeker::game::discovery::discover_profile_dir;
use dd_map_peeker::game::loader::load_expedition_with_loc_and_mash;
use dd_map_peeker::game::localization::GameLocalization;
use dd_map_peeker::game::mash::MashCatalog;
use dd_map_peeker::web;
use dd_map_peeker::web::state::WebAppState;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_target(false)
        .init();

    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("错误: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> dd_map_peeker::error::Result<()> {
    let assets = AssetResolver::discover(cli.game_dir.as_deref());

    // Optional one-shot JSON output for debugging / scripting
    if cli.json {
        let loc = GameLocalization::from_game_dir(assets.game_dir());
        let mash = MashCatalog::from_game_dir(assets.game_dir());
        let snap = if cli.demo {
            build_demo_expedition_with_loc(&loc)
        } else {
            let dir = discover_profile_dir(cli.profile_dir.as_deref())?;
            load_expedition_with_loc_and_mash(&dir, &loc, &mash)?
        };
        let json = serde_json::to_string_pretty(&snap)
            .map_err(|e| PeekerError::Runtime(io::Error::other(e)))?;
        println!("{json}");
        return Ok(());
    }

    let interval = Duration::from_secs_f64(cli.interval.clamp(0.2, 60.0));
    let state = WebAppState::new(cli.profile_dir, cli.demo, interval, assets);

    web::serve(&cli.host, cli.port, state).await
}
