# dd-map-peeker

> **《暗黑地牢》(Darkest Dungeon) 纯只读远征地图透视 Web 伴侣**  
> 严格只读 · 零存档写入 · 直接引用原版游戏素材 · 局域网免鉴权手机扫码直达 · WebSocket 实时推送

基于 Rust + `axum` + `tokio` + 原生 ES Modules + 高分 Canvas/WebGL 打造的《暗黑地牢》远征全图透视服务。程序以严格只读方式实时解码二进制 DSON 存档（`persist.map.json`、`persist.raid.json`、`persist.curio_tracker.json`、`persist.roster.json`），并直接加载本地游戏安装目录中的原版地图、补给、英雄头像与 Spine 2.1 怪物战斗骨骼，在手机或桌面浏览器上呈现**与游戏内地图全开完全一致的远征全图**。

---

## 核心特性

* **100% 原版素材与几何规范还原**
  * 自动定位 Steam / Flatpak / `libraryfolders.vdf` / Steam Deck microSD 卡中的 `DarkestDungeon` 安装目录，直接读取原版 `panels/icons_map/*.png`、补给与战利品图标、英雄皮肤头像（A–D）及区域加载背景。
  * 按原版 `panel.map.darkest` 几何规范（`tilesize = 24px`、房间 `64×64`、走廊 `24×24`、队伍位置标记 `51×48` 弹性浮动）与精确浮点 `mappos` 坐标逐像素渲染；未检测到游戏目录时自动优雅降级为同比例暗黑风格 SVG 矢量图元。
* **敌方 1–4 排站位与 WebGL 骨骼待机动画**
  * 解析原版及 DLC 遭遇表（`*.mash.darkest`）与怪物尺寸定义（`*.info.darkest`），按前排 1 → 后排 4 还原敌方阵容（含多格巨型怪跨排展示）。
  * 从本地读取 Spine 2.1 战斗骨架（`*.sprite.combat.skel`）并采样为紧凑的 `DDM1` 顶点流（内存双缓存），由前端单共享 WebGL 上下文批量渲染循环待机动画，离屏或后台自动暂停。
* **三策略一键自动寻路（Stale-While-Revalidate 零走格闪烁）**
  * **⚡ 速通撤离**：最低威胁与零徒手挖障下最小化进房次数（重复进入亦计数），仅顺路搜刮无副作用安全奇物。
  * **🛡 潜行搜刮**：零额外战斗与未侦查陷阱前提下，按背包补给最大化安全奇物收益（祖产优先）。
  * **⚔ 赏金攻坚**：每多承受 1 处威胁至少换取 1 处房间或 2 处走廊安全奇物。
* **桌面端零画布遮挡 · 移动端单一底部面板状态机**
  * **桌面端（`>= 960px`）**：左侧 100% 无遮挡高分地图舞台，右侧常驻战术边栏（顶栏一键切换寻路策略，下方整合情报、地点详情、路线清单、背包与队伍）。
  * **移动端（`< 960px`）**：右上紧凑五键工具栏（定位、无锁矢量视角追随、全图适配、Screen Wake Lock + NoSleep 远征常亮、图例）与底部统一抽屉物理隔离，彻底杜绝浮层碰撞。

---

## 编译与常用命令

```bash
cargo build --release

# 自动发现 Steam 存档与本地游戏原版素材，启动局域网 Web 服务（默认 0.0.0.0:8765）
./target/release/dd-map-peeker

# 指定端口、存档目录或游戏安装目录
./target/release/dd-map-peeker --port 9000 --game-dir "/path/to/DarkestDungeon" ~/.local/share/Steam/userdata/<UID>/262060/remote/profile_0

# 无需本地存档，直接体验内置演示远征
./target/release/dd-map-peeker --demo

# 导出一次规范化远征领域快照 JSON 后退出
./target/release/dd-map-peeker --json
```

---

## 四层单向工程结构

```text
src/
├── main.rs              # Clap CLI 入口与模式分发（私有于二进制）
├── lib.rs               # 最小公开库门面
├── error.rs             # 领域与解码错误定义
├── dson/                # [Layer 1] 零业务耦合二进制 DSON 格式游标与哈希原语
├── data/                # [Layer 2] 不可变游戏知识库 (`GameData`：目录探测、三级汉化、奇物/遭遇/英雄表、双缓存素材与 Spine)
├── expedition/          # [Layer 3] 唯一 `TilePos` 远征领域模型、只读存档解码、饥饿 0-1 BFS、预警与三策略规划器
└── server/              # [Layer 4] 单异步任务 4 文件存档监听、`tokio::sync::watch` 会话状态机与 Axum 路由
web/                     # 零构建原生 ES Modules 前端（编译期嵌入单二进制）
├── index.html           # 响应式语义化界面骨架
├── style.css            # `@layer` 分层与 `[data-plan]` 变量驱动设计系统
└── js/                  # 模块化前端引擎 (`app`, `store`, `camera`, `canvas`, `ui`, `monsters`)
```
