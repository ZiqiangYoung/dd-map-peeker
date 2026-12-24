use std::path::PathBuf;

use clap::Parser;

/// 《暗黑地牢》(Darkest Dungeon) 纯只读远征地图透视与战术终端仪表盘
#[derive(Debug, Parser)]
#[command(
    name = "dd-map-peeker",
    version,
    about = "《暗黑地牢》纯只读远征地图透视与战术终端 (绝不写入或修改任何存档文件)",
    long_about = "自动解码《暗黑地牢》二进制 DSON 存档（persist.map.json / persist.raid.json / persist.curio_tracker.json / persist.roster.json），\n提供交互式地牢空间透视图、实时最短路径与威胁评估、背包补给联动提示、隐藏房间与任务目标定位。"
)]
pub struct Cli {
    /// 存档目录路径（如 profile_0）或 persist.map.json 文件路径；省略时自动搜索当前目录与 Steam 存档目录
    pub profile_dir: Option<PathBuf>,

    /// 仅渲染一次静态彩色透视图后退出（当 stdout 非 TTY 时也会自动启用）
    #[arg(long, short = '1')]
    pub once: bool,

    /// 以结构化 JSON 格式输出解析后的远征数据后退出
    #[arg(long)]
    pub json: bool,

    /// 启动内置示例远征（无需本地存档即可体验完整交互式 TUI 与全部战术功能）
    #[arg(long)]
    pub demo: bool,

    /// 存档轮询兜底间隔秒数（默认 1.5s；配合内核文件系统事件实现实时刷新）
    #[arg(long, default_value_t = 1.5)]
    pub interval: f64,

    /// 使用纯 ASCII 字符集渲染地图与边框（兼容极简终端环境）
    #[arg(long)]
    pub ascii: bool,
}
