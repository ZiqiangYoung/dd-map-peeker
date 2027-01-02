use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;

use dd_map_peeker::data::GameData;
use dd_map_peeker::data::install::discover_profile_dir;
use dd_map_peeker::error::{Error, Result};
use dd_map_peeker::expedition::decode::decode_expedition;
use dd_map_peeker::expedition::demo::build_demo;
use dd_map_peeker::server;
use dd_map_peeker::server::session::Session;

/// 《暗黑地牢》(Darkest Dungeon) 纯只读远征地图透视 Web 服务
#[derive(Debug, Parser)]
#[command(
    name = "dd-map-peeker",
    version,
    about = "《暗黑地牢》纯只读远征地图透视 Web 服务 (局域网手机直连 · 原版素材全开地图 · 零存档写入)",
    long_about = "以严格只读方式实时解码《暗黑地牢》二进制 DSON 存档（persist.map.json / persist.raid.json / persist.curio_tracker.json / persist.roster.json），\n并直接引用本地游戏原版素材，通过局域网 Web 页面呈现与游戏内地图全开一致的远征全图。"
)]
struct Cli {
    /// 存档目录路径（如 profile_0）或 persist.map.json 文件路径；省略时自动搜索 Steam 存档目录
    profile_dir: Option<PathBuf>,

    /// Web 服务监听地址（默认 0.0.0.0 以支持局域网手机浏览器访问）
    #[arg(long, default_value = "0.0.0.0")]
    host: String,

    /// Web 服务监听端口（默认 8765）
    #[arg(long, short = 'p', default_value_t = 8765)]
    port: u16,

    /// 《暗黑地牢》游戏安装目录（用于读取原版地图与图标素材；省略时自动搜索 Steam 安装目录）
    #[arg(long)]
    game_dir: Option<PathBuf>,

    /// 启动内置示例远征（无需本地存档即可预览完整界面与地图）
    #[arg(long)]
    demo: bool,

    /// 存档轮询兜底间隔秒数（默认 1.0s；配合内核文件系统事件实现实时推送）
    #[arg(long, default_value_t = 1.0)]
    interval: f64,

    /// 以结构化 JSON 格式输出一次解析后的远征数据后退出
    #[arg(long)]
    json: bool,
}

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

async fn run(cli: Cli) -> Result<()> {
    let game = GameData::discover(cli.game_dir.as_deref());

    if cli.json {
        let exp = if cli.demo {
            build_demo(&game)
        } else {
            let dir = discover_profile_dir(cli.profile_dir.as_deref())?;
            decode_expedition(&dir, &game)?
        };
        let json = serde_json::to_string_pretty(&exp)
            .map_err(|e| Error::Runtime(io::Error::other(e)))?;
        println!("{json}");
        return Ok(());
    }

    let interval = Duration::from_secs_f64(cli.interval.clamp(0.2, 60.0));
    let session = Session::new(cli.profile_dir, cli.demo, interval, game);
    server::serve(&cli.host, cli.port, session).await
}
