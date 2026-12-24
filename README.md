# dd-map-peeker

> **《暗黑地牢》(Darkest Dungeon) 纯只读远征地图透视与战术终端**  
> 严格只读 · 零存档写入 · 实时文件监听 · 交互式空间地图 · 最短路径威胁评估 · 背包补给联动

基于 Rust + `ratatui` 从零打造的暗黑地牢主题终端仪表盘（TUI），并保留高速静态快照与 JSON 导出模式。程序仅以只读方式解析游戏二进制 DSON 存档（`persist.map.json`、`persist.raid.json`、`persist.curio_tracker.json`、`persist.roster.json`），**绝不打开任何写句柄，绝不修改任何存档文件**。

---

## 核心特性

* **高颜值暗黑地牢专属 TUI（Torchlight & Iron Crown 视觉主题）**
  * **交互式空间透视图**：支持 `1×` 紧凑 / `2×` 等比 / `4×` 战术三档缩放，自适应终端窗口，房间采用语义化着色徽章，走廊按方向绘制轨道并标出每个格点的战斗、陷阱、障碍物、饥饿检定、奇物与隐藏房间入口。
  * **实时最短路径规划**：通过键盘方向键/`hjkl` 或**鼠标左键直接点击**地图任意房间/走廊，基于 Dijkstra 算法在地图上高亮绘制从当前位置 `@` 出发的金色最短路径，并即时统计沿途的战斗场次、所需铲子数、陷阱与饥饿检定。
  * **背包补给智能联动**：自动交叉比对奇物推荐补给与当前背包库存，直接以 `✓ 圣水×3` / `✗ 缺万能钥匙` 高亮提示；当图上剩余障碍物多于铲子、存在隐藏房但缺少万能钥匙、或食物不足以应对饥饿检定时，自动弹出**战术预警**。
  * **动态火把计量与先祖语录**：顶部实时展示 0–100 火把光强（耀眼 / 昏暗 / 幽暗 / 黑暗 / 漆黑）并随火把档位变色。
  * **城镇休整待机界面**：队伍回到城镇时自动切换至静默监听待机页，新远征开启瞬间自动切回全图透视。
* **内核级实时监听**：结合 `notify`（Linux inotify / macOS FSEvents）与轮询兜底及写入中重试保护，进出房间或更新火把即刻刷新，零闪烁。
* **多槽位存档发现与切换**：自动扫描 Steam / Flatpak / 当前目录的全部 `profile_*` 存档，TUI 内按 `P` 一键切换，或按 `D` 体验内置演示远征。
* **多形态输出**：交互式 TUI（默认）、单次彩色静态报告（`--once` 或管道重定向自动启用）、结构化 JSON（`--json`）、纯 ASCII 兼容模式（`--ascii`）。

---

## 编译与运行

```bash
# Release 编译（如在 distrobox rust-dev 环境中）
distrobox enter rust-dev -- bash -lc 'source "$HOME/.cargo/env"; cargo build --release'

# 编译产物位于 target/release/dd-map-peeker
```

### 常用命令

```bash
# 自动发现最新 Steam 远征存档并启动交互式 TUI
./target/release/dd-map-peeker

# 无本地存档时，直接体验内置演示远征（推荐试玩！）
./target/release/dd-map-peeker --demo

# 手动指定存档目录（或 persist.map.json 文件）
./target/release/dd-map-peeker ~/.local/share/Steam/userdata/<UID>/262060/remote/profile_0

# 单次彩色静态快照输出（适合脚本或快速一览）
./target/release/dd-map-peeker --once

# 导出结构化 JSON 数据
./target/release/dd-map-peeker --json

# 纯 ASCII 模式 + 自定义兜底轮询间隔
./target/release/dd-map-peeker --ascii --interval 1.0
```

---

## 交互快捷键

| 按键 / 操作 | 功能 |
| :--- | :--- |
| `↑ ↓ ← →` / `h j k l` | 按空间方向移动地图选区，实时规划最短路线 |
| `鼠标左键` | 直接点击地图上的任意房间或走廊 |
| `鼠标滚轮` / `+` `-` `0` | 缩放地图（`1×` / `2×` / `4×` / `0` 自动居中适配） |
| `Shift + 方向键` | 自由平移地图视野 |
| `Tab` / `n` / `p` | 按优先级循环跳转全图关键节点 |
| `g` / `s` / `c` | 一键定位：**任务目标** / **隐藏房间** / **当前位置 `@`** |
| `1` `2` `3` `4` / `t` | 切换右侧战术面板（详情 / 目标预警 / 队伍背包 / 全图奇物） |
| `[` / `]` | 顺序遍历目标清单并联动地图路径 |
| `PgUp` `PgDn` / `u` `d` | 滚动右侧面板内容 |
| `P` / `D` | 打开存档槽位切换器 / 进入内置演示远征 |
| `?` / `q` / `Esc` | 快捷键帮助 / 退出 |

---

## 地图图例

| Unicode | ASCII | 含义 |
| :---: | :---: | :--- |
| `@` | `@` | 队伍当前位置（脉冲绿高亮） |
| `A-Z` | `A-Z` | 房间（青=空房 · 红=战斗房 · 金=任务目标 · 灰=已访问） |
| `*` / `◈` | `*` / `?` | 隐藏房间 / 走廊中的隐藏房间入口 |
| `★` | `m` | 任务物品 / 任务目标房间 |
| `!` / `B` | `!` / `B` | 普通战斗 / Boss 战 |
| `▲` | `^` | 陷阱 |
| `▓` | `#` | 障碍物（需要铲子） |
| `♦` | `f` | 饥饿检定 |
| `◆` / `×` | `o` / `X` | 普通奇物 / 高危奇物（如蹒跚者祭坛） |
| `━━` / `┃` | `==` / `\|` | 当前选区的金色最短规划路径 |

---

## 项目结构

```text
src/
├── main.rs            # 入口分发（TUI / 静态快照 / JSON）
├── lib.rs             # 模块导出
├── cli.rs             # Clap 命令行参数定义
├── error.rs           # 基于 thiserror 的领域错误类型
├── watcher.rs         # notify 实时监听 + 轮询兜底 + 写入中重试
├── dson/              # 纯只读二进制 DSON 解码器（零 unsafe，完整边界校验）
│   ├── hash.rs        # 暗黑地牢哈希算法与 ASCII4 解码
│   └── parser.rs      # Header/M1/M2 解析、字节对齐与嵌套 DSON 递归解码
├── game/              # 游戏领域模型与战术引擎
│   ├── catalog.rs     # 奇物词典（含补给映射与风险分级）、职业/副本元数据、先祖语录
│   ├── discovery.rs   # 多路径 Steam / Flatpak 存档自动发现
│   ├── model.rs       # 强类型远征快照与地图拓扑结构
│   ├── loader.rs      # 存档加载、奇物推断与背包预警分析
│   ├── pathfinder.rs  # Dijkstra 最短路径与沿途威胁统计
│   └── demo.rs        # 内置演示远征生成器
└── ui/                # 终端展示层
    ├── theme.rs       # Darkest Dungeon 真彩色板与等宽单字符图元集
    ├── map_canvas.rs  # 三档缩放空间地图渲染与鼠标点击坐标反算
    ├── app.rs         # Elm 风格 TUI 状态机
    ├── widgets.rs     # 顶部火把仪表、战术详情、目标预警、队伍背包与弹窗组件
    ├── tui.rs         # Ratatui + Crossterm 事件循环与终端安全守卫
    └── snapshot.rs    # --once / 非 TTY 静态真彩色输出
```
