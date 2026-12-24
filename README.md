# dd-map-peeker

《暗黑地牢》（Darkest Dungeon）当前远征地图的**纯只读**命令行透视工具，基于 Python 3 标准库，无任何第三方依赖，**绝不写入或修改任何存档文件**。

## 功能
* 自动解码《暗黑地牢》二进制 DSON 存档（`persist.map.json`、`persist.raid.json`、`persist.curio_tracker.json`、`persist.roster.json`）
* 按真实 `mappos` 坐标彩色渲染全图 ASCII 透视图
* 标出所有房间、走廊战斗、奇物及推荐补给、陷阱、障碍物、饥饿检定
* 高亮显示**任务目标位置**与**隐藏房间及其入口**
* 默认持续监听存档变更，进出房间或开启新远征自动刷新

## 使用方法

```bash
# 直接运行：自动发现 Steam 下最新的远征存档并持续监听（按 Ctrl+C 退出）
./dd_map_peeker.py

# 手动指定存档目录
./dd_map_peeker.py ~/.local/share/Steam/userdata/<UID>/262060/remote/profile_0

# 调整轮询间隔（默认 2.0 秒）
./dd_map_peeker.py --interval 1.0
```

## 图例
| 符号 | 含义 |
| :--- | :--- |
| `@` | 当前位置 |
| `A-Z` | 普通房间（青=空房 / 红=战斗房 / 黄=含任务目标） |
| `*` / `?` | 隐藏房间 / 隐藏房间入口 |
| `m` | 走廊中的任务物品 |
| `!` | 走廊战斗 |
| `^` | 陷阱 |
| `#` | 障碍物（需要铲子） |
| `f` | 饥饿检定 |
| `o` | 普通奇物 |
| `.` | 空走廊格 |
