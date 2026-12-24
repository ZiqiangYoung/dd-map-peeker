use std::path::PathBuf;

use clap::Parser;

/// 《暗黑地牢》(Darkest Dungeon) 纯只读远征地图透视 Web 服务
#[derive(Debug, Parser)]
#[command(
    name = "dd-map-peeker",
    version,
    about = "《暗黑地牢》纯只读远征地图透视 Web 服务 (支持局域网手机访问 · 原版素材全开地图 · 零存档写入)",
    long_about = "自动以严格只读方式解码《暗黑地牢》二进制 DSON 存档（persist.map.json / persist.raid.json / persist.curio_tracker.json / persist.roster.json），\n并直接引用本地游戏原版素材，通过局域网 Web 页面实时呈现与游戏内地图全开一致的远征全图。"
)]
pub struct Cli {
    /// 存档目录路径（如 profile_0）或 persist.map.json 文件路径；省略时自动搜索 Steam 存档目录
    pub profile_dir: Option<PathBuf>,

    /// Web 服务监听地址（默认 0.0.0.0 以支持局域网手机浏览器访问）
    #[arg(long, default_value = "0.0.0.0")]
    pub host: String,

    /// Web 服务监听端口（默认 8765）
    #[arg(long, short = 'p', default_value_t = 8765)]
    pub port: u16,

    /// 《暗黑地牢》游戏安装目录（用于直接读取原版地图与图标素材；省略时自动搜索 Steam 安装目录）
    #[arg(long)]
    pub game_dir: Option<PathBuf>,

    /// 启动内置示例远征（无需本地存档即可预览完整界面与地图）
    #[arg(long)]
    pub demo: bool,

    /// 存档轮询兜底间隔秒数（默认 1.0s；配合内核文件系统事件实现实时推送）
    #[arg(long, default_value_t = 1.0)]
    pub interval: f64,

    /// 以结构化 JSON 格式输出一次解析后的远征数据后退出
    #[arg(long)]
    pub json: bool,
}
