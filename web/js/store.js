// Pure domain constants, reactive application store, and derived expedition/route selectors.

export const TILE_SIZE = 24;
export const ROOM_SIZE = 64;
export const INDICATOR_W = 51;
export const INDICATOR_H = 48;
export const DESKTOP_MIN_WIDTH = 960;

export const MAP_SPRITE_NAMES = [
  "hall_clear",
  "hall_dark",
  "hall_dim",
  "hall_door",
  "indicator",
  "marker_battle",
  "marker_curio",
  "marker_hunger",
  "marker_obstacle",
  "marker_room_visited",
  "marker_secret",
  "marker_trap",
  "room_battle",
  "room_boss",
  "cc_boss",
  "room_curio",
  "room_empty",
  "room_entrance",
  "room_treasure",
  "room_unknown",
];

export const KNOWLEDGE_LABELS = {
  hidden: "隐藏",
  unexplored: "透视揭示",
  scouted: "已侦查",
  visited: "已访问",
};

export const CONTENT_LABELS = {
  empty: "空地",
  battle: "战斗",
  boss_battle: "Boss 战",
  trap: "陷阱",
  obstacle: "障碍物 (需铲子)",
  empty_room: "空房间",
  battle_and_curio: "战斗 + 奇物",
  curio: "奇物",
  hunger_check: "饥饿检定",
  secret_treasure: "隐藏宝箱",
  battle_and_treasure: "战斗 + 宝箱",
  quest_room: "任务房间",
  battle_and_quest_curio: "战斗 + 任务奇物",
  secret_entrance: "隐藏房间入口",
};

export const ENCOUNTER_KIND_LABELS = {
  boss: "Boss 战",
  named: "固定战",
  room: "房间战",
  hall: "走廊战",
  stall: "增援战",
  trap: "陷阱战",
};

export const PLAN_MODES = {
  fastest: {
    icon: "⚡",
    name: "速通撤离",
    short: "速通",
    tagline: "最低威胁 · 最少进房 · 仅顺路安全奇物",
    forwardStroke: "rgba(248, 206, 86, 0.96)",
    backtrackStroke: "rgba(255, 162, 74, 0.95)",
    turnFill: "rgba(56, 30, 10, 0.96)",
    turnStrokeRgb: "255, 168, 82",
    turnGlyph: "#ffe0b2",
    badgeFill: "#f5cc58",
  },
  safe: {
    icon: "🛡",
    name: "潜行搜刮",
    short: "潜行",
    tagline: "零额外威胁 · 安全奇物收益最大化（祖产优先）",
    forwardStroke: "rgba(86, 224, 170, 0.96)",
    backtrackStroke: "rgba(116, 208, 255, 0.95)",
    turnFill: "rgba(18, 46, 58, 0.96)",
    turnStrokeRgb: "116, 208, 255",
    turnGlyph: "#c8eeff",
    badgeFill: "#56d9a8",
  },
  bounty: {
    icon: "⚔",
    name: "赏金攻坚",
    short: "攻坚",
    tagline: "每多 1 处威胁至少换 1 房或 2 廊安全奇物",
    forwardStroke: "rgba(255, 120, 74, 0.97)",
    backtrackStroke: "rgba(244, 170, 255, 0.95)",
    turnFill: "rgba(54, 20, 38, 0.96)",
    turnStrokeRgb: "244, 170, 255",
    turnGlyph: "#f8dcff",
    badgeFill: "#ff7d52",
  },
};

export const store = {
  frame: null,
  expedition: null,
  wsConnected: false,
  profiles: null,

  // Map selection: { area: string, tile: number } | null
  selection: null,

  // Active route plan state (Stale-While-Revalidate: `plan` persists across footsteps until replaced)
  planMode: null, // "fastest" | "safe" | "bounty" | null
  plan: null,
  planLoading: false,
  planSeq: 0,

  // Unified panel state:
  // - On desktop (>=960px): `activeTab` is always visible in the docked right sidebar
  // - On mobile (<960px): `sheetOpen` controls whether the single bottom sheet is up
  activeTab: "intel", // "intel" | "inspect" | "route" | "pack" | "party"
  sheetOpen: false,

  // Dirty flag for power-aware canvas rendering
  needsDraw: true,
};

export function wakeCanvas() {
  store.needsDraw = true;
}

export function isDesktopViewport() {
  return window.innerWidth >= DESKTOP_MIN_WIDTH;
}

export function escapeHtml(str) {
  return String(str ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function tileWorldCenter(tile) {
  return {
    x: tile.x * TILE_SIZE,
    y: tile.y * TILE_SIZE,
  };
}

export function resolvePos(exp, pos) {
  if (!exp || !pos) return null;
  const area = exp.map.areas[pos.area];
  const tile = area?.tiles?.[pos.tile];
  return tile ? { area, tile, index: pos.tile } : null;
}

export function getPartyWorldPos(exp) {
  const hit = resolvePos(exp, exp?.party_pos);
  return hit ? tileWorldCenter(hit.tile) : null;
}

export function shortRoomId(id) {
  if (!id) return "?";
  if (id.startsWith("sec")) return "★";
  return id.length >= 4 ? id[3].toUpperCase() : id.toUpperCase();
}

export function areaDisplayName(area) {
  if (!area) return "";
  if (area.is_secret) return "隐藏房间";
  if (area.kind === "room") {
    const badge = shortRoomId(area.id);
    return area.is_entrance ? `入口房间 ${badge}` : `房间 ${badge}`;
  }
  if (area.endpoints?.length === 2) {
    return `走廊 ${shortRoomId(area.endpoints[0])} ↔ ${shortRoomId(area.endpoints[1])}`;
  }
  return `走廊 ${area.id}`;
}

export function formatTileLocation(area, tileIdx = 0) {
  if (!area) return "";
  const base = areaDisplayName(area);
  return area.kind === "corridor" ? `${base} · 第 ${tileIdx + 1}/${area.tiles.length} 格` : base;
}

export function contentLabel(content) {
  return typeof content === "string" ? CONTENT_LABELS[content] || content : "未知事件";
}

export function hasBattleContent(content) {
  return (
    content === "battle" ||
    content === "boss_battle" ||
    content === "battle_and_curio" ||
    content === "battle_and_treasure" ||
    content === "battle_and_quest_curio"
  );
}

export function hungerBuffer(tile) {
  return tile?.content === "hunger_check" ? tile.hunger?.buffer_on_arrival ?? 0 : 0;
}

export function markerOpacity(tile) {
  const buf = hungerBuffer(tile);
  return buf >= 2 ? 0.36 : buf === 1 ? 0.68 : 1;
}

export function supplyStock(exp, id) {
  return exp?.supplies?.[id]?.amount ?? 0;
}

export function supplyName(exp, id, fallback = id) {
  return exp?.supplies?.[id]?.name || fallback;
}

export function resolveRoomSprites(area, dungeonId) {
  const tile = area.tiles[0];
  if (!tile) return { base: "room_empty", inset: null };

  const isBoss = Boolean(tile.is_boss);
  if (!isBoss && area.is_entrance) {
    return { base: "room_entrance", inset: null };
  }
  if (!isBoss && (area.is_secret || tile.content === "secret_treasure")) {
    return { base: "room_treasure", inset: null, secretBadge: true };
  }

  const battleBase = isBoss ? (dungeonId === "courtyard" ? "cc_boss" : "room_boss") : "room_battle";
  const curioSprite = tile.curio?.is_treasure ? "room_treasure" : "room_curio";

  switch (tile.content) {
    case "boss_battle":
    case "battle":
      return { base: battleBase, inset: null, questBadge: tile.is_quest_target };
    case "battle_and_treasure":
      return { base: battleBase, inset: "room_treasure", questBadge: tile.is_quest_target };
    case "battle_and_curio":
      return { base: battleBase, inset: curioSprite, questBadge: tile.is_quest_target };
    case "battle_and_quest_curio":
      return { base: battleBase, inset: "room_curio", questBadge: true };
    case "quest_room":
      return { base: "room_curio", inset: null, questBadge: true };
    case "curio":
      return { base: curioSprite, inset: null, questBadge: tile.is_quest_target };
    default:
      return { base: "room_empty", inset: null, questBadge: tile.is_quest_target };
  }
}

export function resolveCorridorMarker(tile) {
  if (!tile) return null;
  if (tile.is_boss || tile.content === "battle") return "marker_battle";
  switch (tile.content) {
    case "curio":
    case "battle_and_curio":
    case "battle_and_quest_curio":
    case "quest_room":
      return "marker_curio";
    case "trap":
      return "marker_trap";
    case "obstacle":
      return "marker_obstacle";
    case "hunger_check":
      return "marker_hunger";
    case "secret_entrance":
      return "marker_secret";
    default:
      return tile.curio ? "marker_curio" : null;
  }
}

export function corridorSemanticStroke(tile) {
  if (tile.is_quest_target) return "rgba(255, 222, 102, 0.92)";
  if (tile.curio?.risk === "danger") return "rgba(255, 62, 44, 0.94)";
  if (tile.is_boss || tile.content === "battle") return "rgba(238, 66, 48, 0.84)";
  switch (tile.content) {
    case "secret_entrance":
      return "rgba(248, 206, 84, 0.94)";
    case "obstacle":
      return "rgba(102, 186, 248, 0.88)";
    case "trap":
      return "rgba(186, 132, 248, 0.84)";
    case "hunger_check":
      return "rgba(176, 216, 82, 0.84)";
    case "curio":
      return "rgba(92, 214, 198, 0.72)";
    default:
      return tile.curio ? "rgba(92, 214, 198, 0.72)" : null;
  }
}

export function encounterSummary(encounter) {
  if (!encounter?.slots?.length) return "";
  const counts = new Map();
  for (const s of encounter.slots) {
    counts.set(s.name, (counts.get(s.name) || 0) + 1);
  }
  return Array.from(counts, ([name, n]) => (n > 1 ? `${name} ×${n}` : name)).join("、");
}

/// Derive categorized tactical intelligence directly from canonical `exp.map.areas`
/// (replaces 7 redundant server-side ObjectiveRef lists with one source of truth).
export function collectIntelGroups(exp) {
  const quests = [];
  const secrets = [];
  const battles = [];
  const dangers = [];
  const obstacles = [];
  const activeHunger = [];
  const bufferedHunger = [];
  const traps = [];

  for (const area of Object.values(exp.map.areas)) {
    area.tiles.forEach((tile, idx) => {
      const entry = { area, tile, idx };

      if (tile.is_quest_target) {
        quests.push(entry);
      }
      if (area.is_secret || tile.content === "secret_entrance") {
        secrets.push(entry);
      }
      if (hasBattleContent(tile.content)) {
        battles.push(entry);
      }
      if (tile.curio?.risk === "danger") {
        dangers.push(entry);
      }
      if (tile.content === "obstacle") {
        obstacles.push(entry);
      }
      if (tile.content === "hunger_check") {
        if (hungerBuffer(tile) > 0) bufferedHunger.push(entry);
        else activeHunger.push(entry);
      }
      if (tile.content === "trap") {
        traps.push(entry);
      }
    });
  }

  return {
    keyCount: quests.length + secrets.length,
    groups: [
      { key: "quests", title: "★ 任务目标与 Boss", icon: "room_boss", items: quests },
      { key: "secrets", title: "✦ 隐藏房间与密门", icon: "marker_secret", items: secrets },
      { key: "battles", title: "⚔ 敌方阵容透视", icon: "marker_battle", items: battles, isBattle: true },
      { key: "dangers", title: "⚠ 高危奇物预警", icon: "marker_curio", items: dangers },
      { key: "obstacles", title: "⛏ 障碍物 (需铲子)", icon: "marker_obstacle", items: obstacles },
      { key: "hunger", title: "🍖 饥饿检定", icon: "marker_hunger", items: [...activeHunger, ...bufferedHunger] },
      { key: "traps", title: "☠ 走廊陷阱", icon: "marker_trap", items: traps },
    ].filter((g) => g.items.length > 0),
  };
}

const planViewCache = new WeakMap();

export function getPlanView(exp, plan) {
  if (!exp || !plan) return null;
  const cached = planViewCache.get(plan);
  if (cached?.map === exp.map) return cached;

  const path = plan.path.map((pos) => resolvePos(exp, pos));
  const slotCounts = new Map();
  const actions = plan.actions.map((action) => {
    const target = resolvePos(exp, action.pos);
    const slot = slotCounts.get(target?.tile) || 0;
    if (target) slotCounts.set(target.tile, slot + 1);
    return { ...action, target, slot };
  });

  const turns = new Set();
  const edges = new Map();
  const runs = [];
  let backtrackSteps = 0;
  let lastRun = null;

  for (let i = 1; i < path.length; i++) {
    const a = path[i - 1];
    const b = path[i];
    if (!a || !b) {
      lastRun = null;
      continue;
    }
    if (b.area.kind === "corridor" && a.tile === path[i + 1]?.tile) {
      turns.add(b.tile);
    }
    const corridorEdge = a.area.kind === "corridor" || b.area.kind === "corridor";
    const isBack = corridorEdge && Boolean(edges.get(b.tile)?.has(a.tile));
    if (!edges.has(a.tile)) edges.set(a.tile, new Set());
    edges.get(a.tile).add(b.tile);
    if (isBack) backtrackSteps++;

    const pa = tileWorldCenter(a.tile);
    const pb = tileWorldCenter(b.tile);
    let p1 = pa;
    let p2 = pb;
    if (isBack) {
      const dx = pb.x - pa.x;
      const dy = pb.y - pa.y;
      const len = Math.hypot(dx, dy) || 1;
      const nx = (-dy / len) * 5.5;
      const ny = (dx / len) * 5.5;
      p1 = { x: pa.x + nx, y: pa.y + ny };
      p2 = { x: pb.x + nx, y: pb.y + ny };
    }

    if (lastRun?.isBack === isBack) {
      lastRun.pts.push(p2);
    } else {
      lastRun = { isBack, pts: [p1, p2] };
      runs.push(lastRun);
    }
  }

  // Metrics & supply tally across distinct visited tiles (excluding starting tile)
  const seen = new Set([path[0]?.tile]);
  let battles = 0;
  let obstacles = 0;
  let scoutedTraps = 0;
  let unscoutedTraps = 0;
  for (const step of path) {
    if (!step || seen.has(step.tile)) continue;
    seen.add(step.tile);
    const { tile } = step;
    if (hasBattleContent(tile.content)) battles++;
    if (tile.content === "obstacle") obstacles++;
    if (tile.content === "trap") {
      if (tile.knowledge === "scouted" || tile.knowledge === "visited") scoutedTraps++;
      else unscoutedTraps++;
    }
  }

  const neededSupplies = new Map();
  if (obstacles > 0) neededSupplies.set("shovel", obstacles);
  for (const { supply } of actions) {
    if (supply) neededSupplies.set(supply, (neededSupplies.get(supply) || 0) + 1);
  }

  const view = {
    map: exp.map,
    path,
    actions,
    turns,
    runs,
    steps: Math.max(0, path.length - 1),
    backtrackSteps,
    battles,
    obstacles,
    scoutedTraps,
    unscoutedTraps,
    neededSupplies,
  };
  planViewCache.set(plan, view);
  return view;
}
