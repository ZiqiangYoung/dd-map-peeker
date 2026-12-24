#!/usr/bin/env python3
"""
Darkest Dungeon Map Peeker (Read-Only)
Parse Darkest Dungeon binary DSON save files (persist.map.json, persist.raid.json,
persist.curio_tracker.json, persist.roster.json) in strictly read-only mode to
reveal the full expedition map, hidden secret rooms, quest curios, battles, traps,
obstacles, and hunger checks.
"""

from __future__ import annotations

import argparse
import glob
import os
import struct
import sys
import time
from pathlib import Path
from typing import Any


# ---------------------------------------------------------------------------
# DSON Binary Parser (Strictly Read-Only)
# ---------------------------------------------------------------------------

def dd_hash(text: str) -> int:
    h = 0
    for b in text.encode("utf-8"):
        h = ((h * 53) + b) & 0xFFFFFFFF
    return h


def dd_hash_i32(text: str) -> int:
    h = dd_hash(text)
    return h - 0x100000000 if h >= 0x80000000 else h


def i32_to_ascii4(val: int) -> str:
    raw = struct.pack("<i", val)
    try:
        s = raw.decode("ascii")
        if all(32 <= ord(c) < 127 for c in s):
            return s
    except Exception:
        pass
    return f"0x{val & 0xFFFFFFFF:08x}"


ASCII4_FIELDS = {
    "id", "area_id", "area_to", "entrance_id", "final_room_id",
    "in_area", "last_room_id", "retreat_room",
}
FLOAT_FIELDS = {
    "torchlight", "start_elapsed_time", "ambush_start_torchlight",
    "shard_consume_percent", "current_hp", "m_Stress",
}
FLOAT_ARRAY_FIELDS = {"mappos", "sidepos", "bounds"}


def parse_dson_bytes(data: bytes) -> dict[str, Any]:
    if len(data) < 64:
        raise ValueError("File too small to be a valid DSON file.")
    hdr = struct.unpack_from("<16I", data, 0)
    if hdr[0] != 0x0000B101:
        raise ValueError(f"Invalid DSON magic: 0x{hdr[0]:08x}")

    m1_cnt, m1_off = hdr[5], hdr[6]
    m2_cnt, m2_off = hdr[11], hdr[12]
    d_len, d_off = hdr[14], hdr[15]

    m1 = [struct.unpack_from("<4i", data, m1_off + i * 16) for i in range(m1_cnt)]
    m2 = []
    for i in range(m2_cnt):
        h, off, info = struct.unpack_from("<3I", data, m2_off + i * 12)
        is_obj = bool(info & 1)
        nlen = (info >> 2) & 0x1FF
        m1_idx = (info >> 11) & 0xFFFFF
        name = data[d_off + off : d_off + off + nlen - 1].decode("utf-8", errors="replace")
        m2.append({
            "idx": i,
            "hash": h,
            "off": off,
            "is_obj": is_obj,
            "nlen": nlen,
            "m1_idx": m1_idx,
            "name": name,
        })

    def get_val_bytes(idx: int) -> tuple[int, bytes]:
        start = m2[idx]["off"] + m2[idx]["nlen"]
        end = m2[idx + 1]["off"] if idx + 1 < m2_cnt else d_len
        return start, data[d_off + start : d_off + end]

    def decode_val(name: str, start_off: int, raw: bytes) -> Any:
        n = len(raw)
        if n == 0:
            return None
        if n == 1:
            return bool(raw[0])

        pad = (4 - (start_off % 4)) % 4
        aligned = raw[pad:]
        an = len(aligned)

        # Nested DSON blobs (e.g. static_save, hero_file_data.raw_data)
        if name in ("static_save", "raw_data") and an >= 8:
            blen = struct.unpack_from("<I", aligned, 0)[0]
            if 4 + blen == an and aligned[4:8] == b"\x01\xb1\x00\x00":
                return parse_dson_bytes(aligned[4:])

        if an == 4 and name in ASCII4_FIELDS:
            return i32_to_ascii4(struct.unpack_from("<i", aligned, 0)[0])

        if an == 4 and name in FLOAT_FIELDS:
            return round(struct.unpack_from("<f", aligned, 0)[0], 2)

        if name in FLOAT_ARRAY_FIELDS and an > 0 and an % 4 == 0:
            return [round(x, 3) for x in struct.unpack_from(f"<{an // 4}f", aligned, 0)]

        # Length-prefixed null-terminated UTF-8 string
        if an >= 5:
            slen = struct.unpack_from("<I", aligned, 0)[0]
            if 1 <= slen <= an - 4 and 4 + slen == an and aligned[4 + slen - 1] == 0:
                try:
                    s = aligned[4 : 4 + slen - 1].decode("utf-8")
                    if all(32 <= ord(c) < 127 or ord(c) in (9, 10, 13) for c in s):
                        return s
                except Exception:
                    pass

        # Array of length-prefixed strings
        if an >= 4:
            cnt = struct.unpack_from("<I", aligned, 0)[0]
            if 0 < cnt < 500:
                pos = 4
                strs = []
                ok = True
                for _ in range(cnt):
                    p_pad = (4 - ((start_off + pad + pos) % 4)) % 4
                    pos += p_pad
                    if pos + 4 > an:
                        ok = False
                        break
                    slen = struct.unpack_from("<I", aligned, pos)[0]
                    pos += 4
                    if slen < 1 or pos + slen > an or aligned[pos + slen - 1] != 0:
                        ok = False
                        break
                    try:
                        s = aligned[pos : pos + slen - 1].decode("utf-8")
                        if not all(32 <= ord(c) < 127 or ord(c) in (9, 10, 13) for c in s):
                            ok = False
                            break
                        strs.append(s)
                    except Exception:
                        ok = False
                        break
                    pos += slen
                if ok and pos == an:
                    return strs

        if an == 4:
            return struct.unpack_from("<i", aligned, 0)[0]

        if an > 0 and an % 4 == 0:
            vals = list(struct.unpack_from(f"<{an // 4}i", aligned, 0))
            if vals and vals[0] == len(vals) - 1:
                return vals[1:]
            return vals

        return raw

    def build_obj(m1_idx: int) -> dict[str, Any]:
        _, entry_idx, _, num_all = m1[m1_idx]
        obj: dict[str, Any] = {}
        cur = entry_idx + 1
        end = entry_idx + 1 + num_all
        while cur < end:
            e = m2[cur]
            if e["is_obj"]:
                child_m1 = e["m1_idx"]
                obj[e["name"]] = build_obj(child_m1)
                cur += 1 + m1[child_m1][3]
            else:
                start_off, raw = get_val_bytes(cur)
                obj[e["name"]] = decode_val(e["name"], start_off, raw)
                cur += 1
        return obj

    return {m2[0]["name"]: build_obj(0)}


def parse_dson_file(path: Path) -> dict[str, Any]:
    with path.open("rb") as fp:
        return parse_dson_bytes(fp.read())


# ---------------------------------------------------------------------------
# Game Metadata & Curio / Item Dictionaries
# ---------------------------------------------------------------------------

DUNGEON_NAMES = {
    "crypts": "遗迹 (Ruins)",
    "weald": "荒野 (Weald)",
    "warrens": "兽窟 (Warrens)",
    "cove": "海湾 (Cove)",
    "darkestdungeon": "极暗地牢 (Darkest Dungeon)",
    "courtyard": "庭院 (Courtyard)",
    "farmstead": "农庄 (Farmstead)",
    "town": "城镇 (Town)",
}

DIFFICULTY_NAMES = {
    1: "学徒 (Lv.1)",
    3: "老兵 (Lv.3)",
    5: "冠军 (Lv.5)",
    6: "极暗 (Lv.6)",
}

LENGTH_NAMES = {
    1: "短型",
    2: "中型",
    3: "长型",
    4: "史诗",
}

QUEST_TYPE_NAMES = {
    "explore": "探索房间",
    "cleanse": "清理房间战斗",
    "gather": "收集任务物品",
    "activate": "激活任务奇物",
    "kill_boss": "击杀 Boss",
    "plot_quest": "剧情任务",
}

CLASS_NAMES = {
    "abomination": "咒缚者",
    "antiquarian": "古董商人",
    "arbalest": "弩手",
    "bounty_hunter": "赏金猎人",
    "crusader": "十字军",
    "flagellant": "苦修者",
    "grave_robber": "盗墓贼",
    "hellion": "恶棍",
    "highwayman": "强盗",
    "houndmaster": "训犬师",
    "jester": "小丑",
    "leper": "麻风剑客",
    "man_at_arms": "老兵",
    "musketeer": "火枪手",
    "occultist": "神秘学者",
    "plague_doctor": "瘟疫医生",
    "shieldbreaker": "破盾者",
    "vestal": "修女",
}

SUPPLY_NAMES = {
    "firewood": "柴火",
    "dog_treats": "狗粮",
    "shovel": "铲子",
    "bandage": "绷带",
    "antivenom": "解毒剂",
    "medicinal_herbs": "草药",
    "skeleton_key": "万能钥匙",
    "holy_water": "圣水",
    "torch": "火把",
    "laudanum": "鸦片酊",
    "the_blood": "猩红之血",
    "aegis_scale": "护盾鳞片",
    "food": "食物",
}

CONTENT_NAMES = {
    0: "空",
    1: "战斗",
    2: "Boss战",
    3: "陷阱",
    4: "障碍物(需铲子)",
    5: "空房间",
    6: "战斗+奇物",
    7: "奇物",
    8: "饥饿检定",
    9: "隐藏宝箱",
    10: "战斗+宝箱",
    11: "任务房间",
    12: "战斗+任务奇物",
    13: "隐藏房间入口",
}

KNOWLEDGE_NAMES = {
    0: "隐藏",
    1: "未探索",
    2: "已侦查",
    3: "已访问",
}

# (internal_id, display_name_zh, tip)
CURIO_DEFS: list[tuple[str, str, str]] = [
    # Universal
    ("crate", "木箱", "徒手开"),
    ("discarded_pack", "丢弃的背包", "徒手开"),
    ("eldritch_altar", "怪诞祭坛", "圣水(消负面怪癖)"),
    ("heirloom_chest", "传家宝宝箱", "万能钥匙(大量传家宝) / 解毒剂"),
    ("sack", "麻袋", "徒手开"),
    ("sconce", "壁灯", "徒手拿火把"),
    ("shamblers_altar", "蹒跚者祭坛", "警告:放火把召唤蹒跚者!"),
    ("stack_of_books", "成堆的书", "徒手有风险(压力/怪癖)"),
    ("unlocked_strongbox", "未上锁的保险箱", "徒手开无害"),
    ("locked_strongbox", "上锁的保险箱", "万能钥匙 / 铲子"),
    ("secret_stash", "隐藏宝箱", "万能钥匙(必出3珍稀宝石/头颅)"),
    ("ancestors_knapsack", "祖先的背包", "徒手开"),
    # Ruins
    ("alchemy_table", "炼金术桌", "草药(战利品) / 火把(全亮)"),
    ("altar_of_light", "光明祭坛", "圣水(强力增益)"),
    ("bookshelf", "书架", "徒手(可能侦查/怪癖/压力)"),
    ("confession_booth", "忏悔室", "圣水(大幅减压)"),
    ("decorative_urn", "装饰瓮", "圣水(战利品) / 铲子(易压力)"),
    ("holy_fountain", "圣泉", "圣水(大回血+减压+驱散)"),
    ("iron_maiden", "铁处女", "草药(战利品)"),
    ("locked_display_cabinet", "上锁的展示柜", "万能钥匙 / 铲子"),
    ("locked_sarcophagus", "上锁的石棺", "万能钥匙 / 铲子"),
    ("sarcophagus", "石棺", "徒手(战利品或负面怪癖)"),
    ("suit_of_armor", "盔甲", "徒手(增益)"),
    # Weald
    ("ancient_coffin", "古老的棺材", "徒手安全(战利品/正面怪癖)"),
    ("beast_carcass", "野兽尸体", "草药(换食物)"),
    ("lost_luggage", "遗落的行李", "万能钥匙 / 解毒剂"),
    ("mummified_remains", "干尸残骸", "绷带(战利品)"),
    ("old_tree", "老树", "解毒剂(战利品)"),
    ("pristine_fountain", "清澈喷泉", "圣水(减压)"),
    ("shallow_grave", "浅坟", "铲子(战利品)"),
    ("travellers_tent", "旅人帐篷", "徒手(战利品/侦查/压力)"),
    ("troubling_effigy", "令人不安的雕像", "圣水(必出正面怪癖)"),
    # Warrens
    ("bone_altar", "骸骨祭坛", "徒手(全队强力增益+回血)"),
    ("dinner_cart", "餐车", "草药(大量食物+战利品)"),
    ("makeshift_dining_table", "临时餐桌", "草药(食物+战利品)"),
    ("moonshine_barrel", "私酒桶", "草药(伤害增益)"),
    ("occult_scrawlings", "神秘涂鸦", "圣水(减益，建议徒手或跳过)"),
    ("pile_of_bones", "骨堆", "圣水(战利品)"),
    ("pile_of_scrolls", "卷轴堆", "火把(消除负面怪癖!)"),
    ("rack_of_blades", "刀架", "绷带(战利品)"),
    ("sacrificial_stone", "献祭石", "徒手(风险高)"),
    # Cove
    ("barnacle_crusted_chest", "藤壶宝箱", "铲子(战利品)"),
    ("bas_relief", "浅浮雕", "徒手(易出正面/负面怪癖)"),
    ("eerie_coral", "诡异珊瑚", "草药(消除负面怪癖!)"),
    ("fish_idol", "鱼人雕像", "圣水(强力伤害增益)"),
    ("giant_fish_carcass", "巨鱼尸体", "草药(战利品)"),
    ("giant_oyster", "巨型牡蛎", "铲子(高额战利品) / 狗粮(闪避)"),
    ("ship_figurehead", "船首像", "徒手(减压或增益)"),
    # Quest curios (known IDs)
    ("chirurgeons_satchel", "★任务药品(外科医生行囊)", "直接拾取"),
    ("infected_corpse", "★任务奇物(感染尸体)", "使用任务道具"),
    ("holy_relic", "★任务圣物", "直接拾取"),
    ("grain_sack", "★任务谷物袋", "直接拾取"),
]

CURIO_BY_HASH: dict[int, tuple[str, str]] = {
    dd_hash_i32(cid): (name, tip) for cid, name, tip in CURIO_DEFS
}

# Verified by curio_tracker + Weald data (bandage -> loot, non-mummified_remains)
CURIO_BY_HASH[-2101263498] = ("诡异的蜘蛛网", "绷带(战利品)")

ITEM_HASH_TO_NAME: dict[int, str] = {
    dd_hash_i32(k): v for k, v in SUPPLY_NAMES.items()
}


# ---------------------------------------------------------------------------
# ANSI Styling
# ---------------------------------------------------------------------------

class Style:
    def wrap(self, code: str, text: str) -> str:
        return f"\033[{code}m{text}\033[0m"

    def bold(self, s: str) -> str: return self.wrap("1", s)
    def dim(self, s: str) -> str: return self.wrap("2", s)
    def red(self, s: str) -> str: return self.wrap("1;31", s)
    def green(self, s: str) -> str: return self.wrap("1;32", s)
    def yellow(self, s: str) -> str: return self.wrap("1;33", s)
    def blue(self, s: str) -> str: return self.wrap("1;34", s)
    def magenta(self, s: str) -> str: return self.wrap("1;35", s)
    def cyan(self, s: str) -> str: return self.wrap("1;36", s)


# ---------------------------------------------------------------------------
# Save Profile Discovery
# ---------------------------------------------------------------------------

def discover_profile_dir(explicit: str | None) -> Path:
    if explicit:
        p = Path(explicit).expanduser().resolve()
        if p.is_file() and p.name == "persist.map.json":
            return p.parent
        return p

    cwd = Path.cwd()
    if (cwd / "persist.map.json").is_file():
        return cwd

    patterns = [
        os.path.expanduser("~/.local/share/Steam/userdata/*/262060/remote/profile_*"),
        os.path.expanduser("~/.steam/steam/userdata/*/262060/remote/profile_*"),
        os.path.expanduser("~/.var/app/com.valvesoftware.Steam/.local/share/Steam/userdata/*/262060/remote/profile_*"),
    ]
    candidates: list[Path] = []
    for pat in patterns:
        for match in glob.glob(pat):
            mp = Path(match)
            if (mp / "persist.map.json").is_file():
                candidates.append(mp)

    if candidates:
        candidates.sort(key=lambda d: (d / "persist.map.json").stat().st_mtime, reverse=True)
        return candidates[0]

    # Fall back to any profile directory even if not currently in a raid
    for pat in patterns:
        for match in glob.glob(pat):
            mp = Path(match)
            if (mp / "persist.game.json").is_file():
                candidates.append(mp)
    if candidates:
        candidates.sort(key=lambda d: (d / "persist.game.json").stat().st_mtime, reverse=True)
        return candidates[0]

    raise FileNotFoundError(
        "未找到《暗黑地牢》存档目录。请通过参数指定 profile_0 目录路径，"
        "例如: dd_map_peeker.py ~/.local/share/Steam/userdata/<UID>/262060/remote/profile_0"
    )


# ---------------------------------------------------------------------------
# Curio Resolution (Dictionary + Tracker + Quest Deduction)
# ---------------------------------------------------------------------------

def load_tracker_hints(profile_dir: Path) -> dict[int, list[tuple[str, str]]]:
    tracker_path = profile_dir / "persist.curio_tracker.json"
    hints: dict[int, list[tuple[str, str]]] = {}
    if not tracker_path.is_file():
        return hints
    try:
        ct = parse_dson_file(tracker_path)["base_root"].get("tracked_results", {})
        for entry in ct.values():
            if not isinstance(entry, dict):
                continue
            prop_h = entry.get("prop_name_id")
            item_h = entry.get("item_id_hash")
            res = entry.get("curio_tracker_id", "")
            if isinstance(prop_h, int) and isinstance(item_h, int):
                item_name = ITEM_HASH_TO_NAME.get(item_h, f"#{item_h}")
                hints.setdefault(prop_h, []).append((item_name, str(res)))
    except Exception:
        pass
    return hints


def resolve_curios(
    dyn_areas: dict[str, Any],
    quest_type: str,
    goal_ids: list[str],
    tracker_hints: dict[int, list[tuple[str, str]]],
) -> tuple[dict[int, tuple[str, str]], set[int]]:
    """Return (hash -> (name, tip), quest_curio_hashes)."""
    resolved = dict(CURIO_BY_HASH)
    quest_hashes: set[int] = set()

    # Count occurrences of every curio hash on the current map
    counts: dict[int, int] = {}
    for da in dyn_areas.values():
        for dt in da.get("tiles", {}).values():
            ch = dt.get("curio_prop", 0)
            if ch:
                counts[ch] = counts.get(ch, 0) + 1

    # Detect quest curios for gather / activate quests:
    # They typically appear 3 times, are NOT in curio_tracker, and are not standard curios.
    is_quest_curio_mission = quest_type in ("gather", "activate")
    goal_label = ", ".join(goal_ids) if goal_ids else quest_type

    for ch, cnt in counts.items():
        if ch in resolved:
            if resolved[ch][0].startswith("★"):
                quest_hashes.add(ch)
            continue

        if is_quest_curio_mission and ch not in tracker_hints and cnt == 3:
            resolved[ch] = (f"★任务物品 ({goal_label})", "直接互动拾取/激活")
            quest_hashes.add(ch)
        elif ch in tracker_hints:
            tip_parts = [f"{it}->{res or '效果'}" for it, res in tracker_hints[ch]]
            resolved[ch] = (f"未知奇物({ch})", "历史记录: " + ", ".join(tip_parts))
        else:
            resolved[ch] = (f"未知奇物({ch})", "")

    return resolved, quest_hashes


# ---------------------------------------------------------------------------
# Party & Inventory Extraction
# ---------------------------------------------------------------------------

def load_party_info(profile_dir: Path, hero_ids: list[int]) -> list[dict[str, Any]]:
    roster_path = profile_dir / "persist.roster.json"
    if not roster_path.is_file() or not hero_ids:
        return []
    try:
        roster = parse_dson_file(roster_path)["base_root"].get("heroes", {})
    except Exception:
        return []

    party = []
    for hid in hero_ids:
        h = roster.get(str(hid))
        if not isinstance(h, dict):
            continue
        hd = h.get("hero_file_data", {}).get("raw_data")
        if isinstance(hd, dict) and "base_root" in hd:
            hd = hd["base_root"]
        else:
            hd = {}
        actor = hd.get("actor", {})
        cls = hd.get("heroClass", "?")
        party.append({
            "id": hid,
            "name": actor.get("name", f"#{hid}"),
            "class_id": cls,
            "class_zh": CLASS_NAMES.get(cls, cls),
            "hp": actor.get("current_hp", "?"),
            "stress": hd.get("m_Stress", "?"),
        })
    return party


# ---------------------------------------------------------------------------
# Rendering
# ---------------------------------------------------------------------------

def render_map(
    profile_dir: Path,
    show_all_corridors: bool = True,
) -> int:
    map_path = profile_dir / "persist.map.json"
    raid_path = profile_dir / "persist.raid.json"

    if not map_path.is_file():
        print(f"当前存档目录 ({profile_dir}) 不存在 persist.map.json（队伍可能不在远征中，正位于城镇）。")
        return 1

    st = Style()
    mp = parse_dson_file(map_path)["base_root"]["map"]
    raid = parse_dson_file(raid_path)["base_root"] if raid_path.is_file() else {}

    dyn_areas = mp["static_dynamic"]["areas"]
    sta_areas = mp["static_dynamic"]["static_save"]["base_root"]["areas"]

    ri = raid.get("raid_instance", {})
    dungeon_id = ri.get("dungeon", "unknown")
    quest_type = ri.get("type", "unknown")
    diff = ri.get("difficulty", 0)
    length = ri.get("length", 0)
    goal_ids = ri.get("goal_ids", [])
    if not isinstance(goal_ids, list):
        goal_ids = [str(goal_ids)] if goal_ids else []

    in_area = raid.get("in_area", mp.get("entrance_id", "?"))
    entrance_id = mp.get("entrance_id", "?")
    torch = raid.get("torchlight", "?")

    tracker_hints = load_tracker_hints(profile_dir)
    curio_map, quest_hashes = resolve_curios(dyn_areas, quest_type, goal_ids, tracker_hints)

    # Header
    print(st.bold("=" * 68))
    print(st.bold("  Darkest Dungeon Map Peeker (只读透视)"))
    print(st.bold("=" * 68))
    print(f"存档目录 : {profile_dir}")
    print(
        f"副本信息 : {st.cyan(DUNGEON_NAMES.get(dungeon_id, dungeon_id))} | "
        f"{DIFFICULTY_NAMES.get(diff, f'Lv.{diff}')} | "
        f"{LENGTH_NAMES.get(length, f'长度{length}')}"
    )
    print(
        f"任务目标 : {st.yellow(QUEST_TYPE_NAMES.get(quest_type, quest_type))} "
        f"({', '.join(goal_ids) if goal_ids else '-'})"
    )
    print(f"当前位置 : {st.green(str(in_area))} (入口: {entrance_id}) | 火把: {torch}")

    # Party
    party_ids = raid.get("party", {}).get("heroes", [])
    if isinstance(party_ids, list):
        party = load_party_info(profile_dir, party_ids)
        if party:
            p_str = " / ".join(
                f"{p['name']}({p['class_zh']} HP:{p['hp']} 压:{p['stress']})"
                for p in party
            )
            print(f"出战队伍 : {p_str}")

    # Supplies
    inv = raid.get("party", {}).get("inventory", {}).get("items", {})
    supply_totals: dict[str, int] = {}
    for item in inv.values():
        if not isinstance(item, dict):
            continue
        amt = item.get("amount", 0)
        if not amt:
            continue
        itype = item.get("type", "")
        iid = item.get("id", "")
        if itype == "provision":
            key = "食物"
        elif itype == "supply":
            key = SUPPLY_NAMES.get(iid, iid or "补给")
        else:
            continue
        supply_totals[key] = supply_totals.get(key, 0) + amt
    if supply_totals:
        s_str = ", ".join(f"{k}×{v}" for k, v in supply_totals.items())
        print(f"背包补给 : {s_str}")

    # Build ASCII grid
    xs: list[float] = []
    ys: list[float] = []
    for sa in sta_areas.values():
        for t in sa.get("tiles", {}).values():
            pos = t.get("mappos")
            if isinstance(pos, list) and len(pos) >= 2:
                xs.append(pos[0])
                ys.append(pos[1])

    min_x, max_x = min(xs), max(xs)
    min_y, max_y = min(ys), max(ys)
    width = int(round(max_x - min_x)) + 1
    height = int(round(max_y - min_y)) + 1

    grid: dict[tuple[int, int], tuple[str, str]] = {}  # (gx, gy) -> (char, color_tag)

    for aid, sa in sta_areas.items():
        da = dyn_areas.get(aid, {})
        for tk, st_tile in sa.get("tiles", {}).items():
            dt_tile = da.get("tiles", {}).get(tk, {})
            pos = st_tile.get("mappos")
            if not isinstance(pos, list) or len(pos) < 2:
                continue
            gx = int(round(pos[0] - min_x))
            gy = int(round(pos[1] - min_y))

            if sa.get("kind") == 0:
                if aid == in_area:
                    grid[(gx, gy)] = ("@", "green")
                elif aid.startswith("sec"):
                    grid[(gx, gy)] = ("*", "magenta")
                else:
                    ch = aid[3] if len(aid) >= 4 else "R"
                    c = dt_tile.get("content", 0)
                    cur_h = dt_tile.get("curio_prop", 0)
                    if cur_h in quest_hashes or c in (11, 12):
                        grid[(gx, gy)] = (ch, "yellow")
                    elif c in (1, 2, 6, 10):
                        grid[(gx, gy)] = (ch, "red")
                    else:
                        grid[(gx, gy)] = (ch, "cyan")
            else:
                c = dt_tile.get("content", 0)
                cur_h = dt_tile.get("curio_prop", 0)
                if aid == in_area and tk == f"tile{raid.get('areatile', -1)}":
                    grid[(gx, gy)] = ("@", "green")
                elif c == 13:
                    grid[(gx, gy)] = ("?", "magenta")
                elif c in (1, 2):
                    grid[(gx, gy)] = ("!", "red")
                elif c == 3:
                    grid[(gx, gy)] = ("^", "yellow")
                elif c == 4:
                    grid[(gx, gy)] = ("#", "red")
                elif c == 8:
                    grid[(gx, gy)] = ("f", "blue")
                elif c == 7 and cur_h in quest_hashes:
                    grid[(gx, gy)] = ("m", "yellow")
                elif c == 7:
                    grid[(gx, gy)] = ("o", "dim")
                else:
                    grid[(gx, gy)] = (".", "dim")

    def colorize(ch: str, tag: str) -> str:
        fn = getattr(st, tag, None)
        return fn(ch) if fn else ch

    print()
    print(st.bold("【全图透视】"))
    for gy in range(height):
        raw_chars = [grid.get((gx, gy), (" ", ""))[0] for gx in range(width)]
        if not "".join(raw_chars).strip():
            continue
        rendered = "".join(
            colorize(*grid[(gx, gy)]) if (gx, gy) in grid else " "
            for gx in range(width)
        )
        print("  " + rendered.rstrip())

    print()
    print(
        "图例: "
        f"{st.green('@')}当前位置  "
        f"{st.cyan('A-Z')}空房  "
        f"{st.red('A-Z')}战斗房  "
        f"{st.yellow('A-Z')}/{st.yellow('m')}任务目标  "
        f"{st.magenta('*')}/{st.magenta('?')}隐藏房/入口  "
        f"{st.red('!')}走廊战  "
        f"{st.yellow('^')}陷阱  "
        f"{st.red('#')}障碍物  "
        f"{st.blue('f')}饥饿  "
        f"o奇物  .空格"
    )

    # Collect highlights and stats
    quest_locs: list[str] = []
    secret_locs: list[str] = []
    obstacle_locs: list[str] = []
    hunger_locs: list[str] = []
    trap_locs: list[str] = []
    room_battles = 0
    corr_battles = 0

    room_rows: list[str] = []
    corr_rows: list[str] = []

    for aid, sa in sta_areas.items():
        da = dyn_areas.get(aid, {})
        kstr = KNOWLEDGE_NAMES.get(da.get("knowledge", 0), "?")
        if sa.get("kind") == 0:
            dt = da.get("tiles", {}).get("tile0", {})
            c = dt.get("content", 0)
            cur_h = dt.get("curio_prop", 0)
            if c in (1, 2, 6, 10, 12):
                room_battles += 1
            cname = CONTENT_NAMES.get(c, str(c))
            cur_desc = ""
            if cur_h:
                nm, tip = curio_map.get(cur_h, (f"奇物({cur_h})", ""))
                cur_desc = f" | {nm}" + (f" [{tip}]" if tip else "")
                if cur_h in quest_hashes:
                    quest_locs.append(f"房间 {aid} ({nm})")
            if aid.startswith("sec"):
                secret_locs.append(f"{aid}: {cname}{cur_desc}")
            if c != 0 or aid in (in_area, entrance_id) or aid.startswith("sec"):
                tag = " ←当前" if aid == in_area else (" (入口)" if aid == entrance_id else "")
                room_rows.append(f"  {aid:5s} [{kstr:^4s}] {cname}{cur_desc}{tag}")
        else:
            tkeys = sorted(sa.get("tiles", {}).keys(), key=lambda x: int(x[4:]))
            end_a = sa["tiles"][tkeys[0]]["door_to"]["area_to"]
            end_b = sa["tiles"][tkeys[-1]]["door_to"]["area_to"]
            events: list[str] = []
            for tk in tkeys:
                st_t = sa["tiles"][tk]
                dt_t = da.get("tiles", {}).get(tk, {})
                c = dt_t.get("content", 0)
                cur_h = dt_t.get("curio_prop", 0)
                if c == 0:
                    continue
                if c in (1, 2):
                    corr_battles += 1
                    events.append(f"{tk}:战斗")
                elif c == 3:
                    trap_locs.append(f"{aid}({end_a}<->{end_b}) {tk}")
                    events.append(f"{tk}:陷阱")
                elif c == 4:
                    obstacle_locs.append(f"{aid}({end_a}<->{end_b}) {tk}")
                    events.append(f"{tk}:障碍物(需铲子)")
                elif c == 8:
                    hunger_locs.append(f"{aid}({end_a}<->{end_b}) {tk}")
                    events.append(f"{tk}:饥饿检定")
                elif c == 13:
                    target = st_t["door_to"]["area_to"]
                    secret_locs.append(f"入口位于 {aid}({end_a}<->{end_b}) {tk} -> {target}")
                    events.append(f"{tk}:★隐藏房入口->{target}")
                elif cur_h:
                    nm, tip = curio_map.get(cur_h, (f"奇物({cur_h})", ""))
                    if cur_h in quest_hashes:
                        quest_locs.append(f"走廊 {aid}({end_a}<->{end_b}) {tk} ({nm})")
                    tip_s = f"({tip})" if tip else ""
                    events.append(f"{tk}:{nm}{tip_s}")
                else:
                    events.append(f"{tk}:{CONTENT_NAMES.get(c, str(c))}")

            if show_all_corridors or events:
                ev_str = " , ".join(events) if events else "空走廊"
                corr_rows.append(f"  {aid:5s} ({end_a}<->{end_b}) [{kstr:^4s}]: {ev_str}")

    print()
    print(st.bold("【关键目标与统计】"))
    print(
        f"  战斗: 共 {room_battles + corr_battles} 场 (房间 {room_battles} + 走廊 {corr_battles}) | "
        f"陷阱: {len(trap_locs)} | 障碍物: {len(obstacle_locs)} | 饥饿检定: {len(hunger_locs)}"
    )
    if quest_locs:
        print(st.yellow("  ★ 任务目标位置:"))
        for ql in quest_locs:
            print(f"    - {ql}")
    if secret_locs:
        print(st.magenta("  ★ 隐藏房间信息:"))
        for sl in secret_locs:
            print(f"    - {sl}")
    if obstacle_locs:
        print(st.red("  ! 障碍物位置 (需铲子): ") + " ; ".join(obstacle_locs))
    if hunger_locs:
        print(st.blue("  ! 饥饿检定位置: ") + " ; ".join(hunger_locs))

    print()
    print(st.bold("【重点房间明细】") + st.dim(" (未列出的其余普通房间均为空房)"))
    for r in room_rows:
        print(r)

    print()
    print(st.bold("【走廊明细】") + st.dim(" (tile0 靠近前者，tileN 靠近后者)"))
    for r in corr_rows:
        print(r)

    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Darkest Dungeon 远征地图只读透视工具（默认彩色输出并持续监听存档更新，不会修改任何存档文件）"
    )
    parser.add_argument(
        "profile_dir",
        nargs="?",
        default=None,
        help="存档目录路径（如 profile_0），省略时自动从当前目录或 Steam 默认目录查找",
    )
    parser.add_argument(
        "--interval",
        type=float,
        default=2.0,
        help="轮询存档更新的间隔秒数（默认 2.0）",
    )

    args = parser.parse_args()

    try:
        profile_dir = discover_profile_dir(args.profile_dir)
    except FileNotFoundError as exc:
        print(str(exc), file=sys.stderr)
        return 1

    last_sig: tuple[float, float] | None = None
    try:
        while True:
            mp = profile_dir / "persist.map.json"
            rp = profile_dir / "persist.raid.json"
            sig = (
                mp.stat().st_mtime if mp.is_file() else 0.0,
                rp.stat().st_mtime if rp.is_file() else 0.0,
            )
            if sig != last_sig:
                try:
                    if sys.stdout.isatty():
                        print("\033[2J\033[H", end="")
                    render_map(profile_dir)
                    print(f"\n[监听中，每 {args.interval}s 检测一次存档更新，按 Ctrl+C 退出]", flush=True)
                    last_sig = sig
                except (ValueError, OSError, struct.error):
                    # Save file may be mid-write; retry on next poll
                    pass
            time.sleep(args.interval)
    except KeyboardInterrupt:
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
