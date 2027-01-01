# dd-map-peeker

> **《暗黑地牢》(Darkest Dungeon) 纯只读远征地图透视 Web 伴侣**  
> 严格只读 · 零存档写入 · 直接引用原版游戏素材 · 局域网免鉴权手机扫码直达 · WebSocket 实时推送

基于 Rust + `axum` + `tokio` + HTML5 高分 Canvas 打造的《暗黑地牢》远征全图透视服务。程序以严格只读方式实时解析二进制 DSON 存档（`persist.map.json`、`persist.raid.json`、`persist.curio_tracker.json`、`persist.roster.json`），并直接读取本地游戏安装目录中的原版地图、补给、英雄头像与怪物立绘，在手机或桌面浏览器上呈现**与游戏内地图全开完全一致的远征全图**。

---

## 核心特性

* **100% 原版素材全开地图还原**
  * 自动定位 Steam / Flatpak / Steam Deck microSD 卡中的 `DarkestDungeon` 安装目录，直接加载原版 `panels/icons_map/*.png`（`room_battle`、`room_treasure`、`room_curio`、`room_boss`、`room_entrance`、`marker_room_visited`、`hall_clear`、`hall_dim`、`marker_battle/curio/trap/obstacle/hunger/secret`、`indicator`）以及背包补给卡和英雄头像（精确匹配英雄配色皮肤 A–D）。
  * 按原版 `panel.map.darkest` 几何规范（`tilesize = 24px`、房间 `64×64`、走廊 `24×24`、队伍位置标记 `51×48` 弹性浮动）与存档精确浮点 `mappos` 坐标逐像素渲染。
  * 若未检测到本地游戏目录，自动优雅降级为同比例暗黑地牢风格矢量图元。
* **专为手机浏览器与 AMOLED 大屏优化（适配 vivo X100 Ultra 等 20:9 竖屏及横屏/桌面）**
  * **高刷手势地图画布**：单指拖动平移、双指捏合锚点缩放、双击回正全图；右侧拇指区一键定位队伍 / 视角追随 / 全图适配 / 缩放 / 图例。
  * **视角追随**：点击地图右侧的锁定准星按钮即可开启，再点一次关闭。默认关闭，浏览器会记住选择。开启后，队伍移动时地图视角会自动跟进居中。
  * **远征时保持屏幕常亮**。手机扫码打开 HTTP 页面后，点击地图右侧的太阳按钮即可开启，再点一次关闭。默认关闭，浏览器会记住选择。回城或切到后台时自动暂停，重新进入远征或切回前台时尝试恢复。
  * **轻点即查，零冗余交互**：点击任意房间或走廊格点，查看预计敌方阵容和地点事件。奇物详情卡按徒手和各类补给分行列出交互结果及准确概率。
  * **敌方站位预览**：地点详情和「关键点」抽屉用怪物的战斗待机姿势展示阵容，从左到右依次为前排 1 到后排 4。大型怪物横跨所占排位，空位以虚线标出。程序从本地读取 Spine 2.1 战斗骨架（`*.sprite.combat.skel`）、图集和纹理，按原版时间轴计算待机动作。浏览器用 WebGL 循环播放可见怪物的动画，离屏或切到后台时暂停。同种怪物共享动画数据。加载中、浏览器不支持 WebGL、系统开启「减少动态效果」或原版没有待机动作时，显示静态站姿。素材缺失时显示占位图。
  * **极简底部三栏抽屉**：**关键点**（任务目标、隐藏房与密门、全图敌方阵容透视、高危奇物、障碍物、饥饿检定一键飞往定位）、**补给奇物**（原版背包格 + 全图奇物对照）、**队伍存档**（英雄头像 / HP / 压力条 + 存档槽位与 DEMO 切换）。
* **局域网零配置直连 + 终端二维码**
  * 默认绑定 `0.0.0.0:8765`，无任何鉴权拦截；启动时自动探测局域网 IP 并在终端输出清晰二维码，手机扫码即可直接打开。
* **WebSocket 毫秒级实时推送**
  * 结合 `notify` 内核文件系统事件监听与轮询兜底重试，进出房间、移动走廊格点或触发奇物时页面自动平滑同步；回城时自动切至哈姆雷特待机页。

---

## 编译与运行

```bash
cargo build --release
```

### 饥饿风险与地图标记

饥饿点始终在地图上可见，触发后也不会消失。地图按队伍直接抵达饥饿点时的预计冷却状态显示标记。冷却还剩 2 房时标记最淡，剩 1 房时稍亮，冷却结束后按普通走廊格显示，不加额外边框。界面不显示冷却数字。

### 手机常亮

局域网 HTTP 页面使用随程序内嵌的 [NoSleep.js 0.12.0](https://github.com/richtr/NoSleep.js) 播放无声短视频，无需证书或外网。太阳按钮亮起表示播放已启动。若 Chrome 限制自动播放，按钮会显示虚线边框，按提示轻点地图即可重试。实际防熄屏效果取决于手机和浏览器的省电及媒体播放策略。

### 常用命令

```bash
# 自动发现 Steam 存档与本地游戏原版素材，启动局域网 Web 服务（默认 0.0.0.0:8765）
./target/release/dd-map-peeker

# 指定端口与存档目录
./target/release/dd-map-peeker --port 9000 ~/.local/share/Steam/userdata/<UID>/262060/remote/profile_0

# 手动指定《暗黑地牢》游戏安装目录（若安装在非默认路径）
./target/release/dd-map-peeker --game-dir "/path/to/DarkestDungeon"

# 无需本地存档，直接预览内置演示远征
./target/release/dd-map-peeker --demo

# 导出结构化 JSON 快照（便于调试或二次集成）
./target/release/dd-map-peeker --json
```

---

## 项目结构

```text
src/
├── main.rs            # Tokio 异步服务入口与命令行分发
├── lib.rs             # 模块导出
├── cli.rs             # Clap 命令行参数定义
├── error.rs           # 基于 thiserror 的领域错误类型
├── watcher.rs         # notify 实时文件监听 + 轮询兜底 + 写入中重试
├── dson/              # 纯只读二进制 DSON 解码器（零 unsafe，完整边界校验）
│   ├── hash.rs        # 暗黑地牢哈希算法与 ASCII4 解码
│   └── parser.rs      # Header/M1/M2 解析、字节对齐与嵌套 DSON 递归解码
├── game/              # 游戏领域模型、原版素材解析与官方本地化
│   ├── assets.rs      # 本地游戏目录自动发现、原版 PNG 安全读取与矢量降级
│   ├── localization.rs# 统一游戏术语本地化模块（官方简中 XML > 内置词典 > 英文 ID）
│   ├── mash.rs        # 原版及 DLC 遭遇表 (*.mash.darkest) 解析与敌方阵容匹配
│   ├── catalog.rs     # 奇物交互表、风险分级与内置中文回退词典
│   ├── discovery.rs   # 多路径 Steam / Flatpak 存档自动发现
│   ├── model.rs       # 强类型远征快照与精确浮点地图拓扑结构
│   ├── loader.rs      # 存档加载、奇物推断与背包预警分析
│   ├── hunger.rs      # 饥饿检定冷却状态与地图标记
│   ├── plan.rs        # 远征路线与交互规划公开门面（PlanMode / RoutePlan / TileAction / TileRef）
│   ├── plan/          # 三策略穷举远征规划器
│   │   ├── problem.rs # 远征快照编译、任务目标识别、最小威胁基线与补给预留
│   │   ├── loot.rs    # 无副作用奇物交互与祖产、经济期望收益表
│   │   ├── search.rs  # 图最短路、组合子集枚举与停靠点矩阵去重全排列原语
│   │   ├── fastest.rs # 速通撤离：最少威胁与徒手挖障下最小化进房次数（重复进入亦计数）
│   │   ├── safe.rs    # 潜行搜刮：零额外威胁下最大化安全奇物收益
│   │   └── bounty.rs  # 赏金攻坚：按收益阈值权衡额外威胁的穷举搜刮
│   └── demo.rs        # 内置演示远征生成器
└── web/               # Axum Web 服务层
    ├── mod.rs         # HTTP 路由、原版素材接口、WebSocket 实时推送与静态资源嵌入
    ├── state.rs       # 共享状态机、存档切换与广播通道
    └── network.rs     # 局域网 IP 探测与终端二维码渲染
web/                   # 嵌入单二进制的前端界面（零外部构建依赖）
├── index.html         # 暗黑地牢移动优先界面骨架
├── style.css          # AMOLED 深黑羊皮纸与铁冠视觉主题
└── app.js             # 高分 Canvas 原版素材地图渲染引擎、多点触控手势与 WebSocket 同步
```
