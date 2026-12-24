use std::io::{self, IsTerminal};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;

use dd_map_peeker::cli::Cli;
use dd_map_peeker::error::PeekerError;
use dd_map_peeker::game::demo::build_demo_expedition;
use dd_map_peeker::game::discovery::discover_profile_dir;
use dd_map_peeker::game::loader::load_expedition;
use dd_map_peeker::ui::snapshot::print_snapshot;
use dd_map_peeker::ui::tui::run_tui;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("错误: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> dd_map_peeker::error::Result<()> {
    let interval = Duration::from_secs_f64(cli.interval.clamp(0.2, 60.0));

    // Mode 1: Structured JSON output
    if cli.json {
        let snap = if cli.demo {
            build_demo_expedition()
        } else {
            let dir = discover_profile_dir(cli.profile_dir.as_deref())?;
            load_expedition(&dir)?
        };
        let json = serde_json::to_string_pretty(&snap)
            .map_err(|e| PeekerError::Terminal(io::Error::other(e)))?;
        println!("{json}");
        return Ok(());
    }

    // Mode 2: Static one-shot colored report (--once or non-TTY stdout)
    if cli.once || !io::stdout().is_terminal() {
        let snap = if cli.demo {
            build_demo_expedition()
        } else {
            let dir = discover_profile_dir(cli.profile_dir.as_deref())?;
            load_expedition(&dir)?
        };
        print_snapshot(&snap, cli.ascii)?;
        return Ok(());
    }

    // Mode 3: Full interactive Darkest Dungeon TUI with live file watching
    let initial_profile = if cli.demo {
        None
    } else {
        discover_profile_dir(cli.profile_dir.as_deref()).ok()
    };

    run_tui(
        initial_profile,
        cli.profile_dir,
        cli.demo,
        interval,
        cli.ascii,
    )
}
