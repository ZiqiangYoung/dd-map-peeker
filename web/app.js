(() => {
  "use strict";

  // Exact Darkest Dungeon constants read from scripts/layout/panel.map.darkest
  const TILE_SIZE = 24;
  const ROOM_SIZE = 64;
  const INDICATOR_W = 51;
  const INDICATOR_H = 48;

  const MAP_SPRITE_NAMES = [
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

  const TREASURE_CURIO_IDS = new Set([
    "heirloom_chest",
    "unlocked_strongbox",
    "locked_strongbox",
    "secret_stash",
    "locked_display_cabinet",
    "lost_luggage",
    "barnacle_crusted_chest",
    "cc_treasure_chest",
    "goal_strongbox",
    "redkey_heirloom_chest",
    "bluekey_heirloom_chest",
    "greenkey_heirloom_chest",
    "yellowkey_heirloom_chest",
    "trinket_chest",
  ]);

  const RISK_LABELS = {
    safe: "安全",
    caution: "谨慎",
    danger: "极危",
    quest: "★ 任务",
  };

  const KNOWLEDGE_LABELS = {
    hidden: "隐藏",
    unexplored: "透视揭示",
    scouted: "已侦查",
    visited: "已访问",
  };

  const CONTENT_LABELS = {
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

  // =========================================================================
  // Application State
  // =========================================================================

  const state = {
    envelope: null,
    snapshot: null,
    wsConnected: false,
    sprites: new Map(),
    spritesLoaded: 0,

    // Camera (world pixel coordinates -> screen CSS pixels)
    cam: {
      x: 0,
      y: 0,
      scale: 1.0,
      targetX: 0,
      targetY: 0,
      targetScale: 1.0,
      initialized: false,
      userMoved: false,
      lastDungeonKey: null,
    },

    // Smooth party indicator animation
    partyPos: {
      x: 0,
      y: 0,
      initialized: false,
    },

    // Selection & route
    selectedAreaId: null,
    selectedTileIndex: 0,
    activeRoute: null,

    // Optimal auto-planning route
    autoPlanMode: null, // "fastest_quest" | "safe_max_profit" | null
    autoPlan: null,
    planExpanded: false,
    planFetchSeq: 0,

    // Active drawer panel on mobile / desktop
    activePanel: "targets",
    drawerOpen: false,

    // Multi-touch & pointer tracking
    pointers: new Map(),
    dragStart: null,
    dragMoved: false,
    pinchStartDist: 0,
    pinchStartScale: 1,
    pinchCenter: null,
    lastTapTime: 0,
  };

  // =========================================================================
  // DOM References
  // =========================================================================

  const el = {
    bgBackdrop: document.getElementById("bgBackdrop"),
    canvas: document.getElementById("mapCanvas"),
    topHud: document.getElementById("topHud"),
    dungeonName: document.getElementById("dungeonName"),
    difficultyBadge: document.getElementById("difficultyBadge"),
    battleBadge: document.getElementById("battleBadge"),
    questType: document.getElementById("questType"),
    roomProgress: document.getElementById("roomProgress"),
    sourceBtn: document.getElementById("sourceBtn"),
    syncDot: document.getElementById("syncDot"),
    sourceLabel: document.getElementById("sourceLabel"),
    planBar: document.getElementById("planBar"),
    btnPlanFastest: document.getElementById("btnPlanFastest"),
    btnPlanProfit: document.getElementById("btnPlanProfit"),
    alertStrip: document.getElementById("alertStrip"),

    btnCenterParty: document.getElementById("btnCenterParty"),
    btnFitMap: document.getElementById("btnFitMap"),
    btnZoomIn: document.getElementById("btnZoomIn"),
    btnZoomOut: document.getElementById("btnZoomOut"),
    btnLegend: document.getElementById("btnLegend"),

    standbyOverlay: document.getElementById("standbyOverlay"),
    standbyTitle: document.getElementById("standbyTitle"),
    standbySubtitle: document.getElementById("standbySubtitle"),
    standbyMeta: document.getElementById("standbyMeta"),
    standbyDemoBtn: document.getElementById("standbyDemoBtn"),
    standbyRefreshBtn: document.getElementById("standbyRefreshBtn"),

    inspectCard: document.getElementById("inspectCard"),
    inspectIcon: document.getElementById("inspectIcon"),
    inspectTitle: document.getElementById("inspectTitle"),
    inspectStatus: document.getElementById("inspectStatus"),
    inspectSub: document.getElementById("inspectSub"),
    inspectRoute: document.getElementById("inspectRoute"),
    inspectBody: document.getElementById("inspectBody"),
    inspectClose: document.getElementById("inspectClose"),

    planCard: document.getElementById("planCard"),
    planModePill: document.getElementById("planModePill"),
    planTitle: document.getElementById("planTitle"),
    planSummary: document.getElementById("planSummary"),
    planMetrics: document.getElementById("planMetrics"),
    planBody: document.getElementById("planBody"),
    planToggleSteps: document.getElementById("planToggleSteps"),
    planClose: document.getElementById("planClose"),

    bottomDock: document.getElementById("bottomDock"),
    badgeTargets: document.getElementById("badgeTargets"),
    badgeSupplies: document.getElementById("badgeSupplies"),
    badgeParty: document.getElementById("badgeParty"),

    drawerBackdrop: document.getElementById("drawerBackdrop"),
    sideDrawer: document.getElementById("sideDrawer"),
    drawerClose: document.getElementById("drawerClose"),
    panelTargets: document.getElementById("panelTargets"),
    panelSupplies: document.getElementById("panelSupplies"),
    panelParty: document.getElementById("panelParty"),

    legendModal: document.getElementById("legendModal"),
    legendClose: document.getElementById("legendClose"),
    sourceModal: document.getElementById("sourceModal"),
    sourceClose: document.getElementById("sourceClose"),
    sourceList: document.getElementById("sourceList"),
  };

  const ctx = el.canvas.getContext("2d", { alpha: false });

  // =========================================================================
  // Preload Original Game Sprites
  // =========================================================================

  function preloadSprites() {
    for (const name of MAP_SPRITE_NAMES) {
      const img = new Image();
      img.decoding = "async";
      img.onload = () => {
        state.sprites.set(name, img);
        state.spritesLoaded += 1;
      };
      img.src = `/assets/map/${name}`;
    }
  }

  // =========================================================================
  // Helpers
  // =========================================================================

  function escapeHtml(str) {
    return String(str ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function tileWorldCenter(tile) {
    return {
      x: tile.mx * TILE_SIZE,
      y: tile.my * TILE_SIZE,
    };
  }

  function areaDisplayName(area) {
    if (!area) return "";
    if (area.is_secret) return "隐藏房间";
    if (area.kind === "room") {
      const badge = area.id.length >= 4 ? area.id[3].toUpperCase() : area.id;
      return area.is_entrance ? `入口房间 ${badge}` : `房间 ${badge}`;
    }
    if (area.endpoints && area.endpoints.length === 2) {
      const a = shortRoomId(area.endpoints[0]);
      const b = shortRoomId(area.endpoints[1]);
      return `走廊 ${a} ↔ ${b}`;
    }
    return `走廊 ${area.id}`;
  }

  function shortRoomId(id) {
    if (!id) return "?";
    if (id.startsWith("sec")) return "隐藏房";
    return id.length >= 4 ? id[3].toUpperCase() : id;
  }

  function isQuestRoom(area) {
    return area.tiles.some(
      (t) =>
        t.content === "quest_room" ||
        t.content === "battle_and_quest_curio" ||
        (t.curio && t.curio.is_quest)
    );
  }

  function isDangerArea(area) {
    return area.tiles.some((t) => t.curio && t.curio.risk === "danger");
  }

  function contentLabel(content) {
    if (typeof content === "string") {
      return CONTENT_LABELS[content] || content;
    }
    return "未知事件";
  }

  function hasBattleContent(content) {
    return (
      content === "battle" ||
      content === "boss_battle" ||
      content === "battle_and_curio" ||
      content === "battle_and_treasure" ||
      content === "battle_and_quest_curio"
    );
  }

  function encounterTypeLabel(encounter, area, isBoss) {
    if (isBoss) return "Boss 战";
    if (encounter && encounter.mash_type === "named") return "固定战";
    if (encounter && encounter.mash_type === "boss") return "Boss 战";
    if (area && area.kind === "room") return "房间战";
    return "走廊战";
  }

  function resolvePartyTileVecIndex(snap, area) {
    if (!snap || !area || !area.tiles || area.tiles.length === 0) return 0;
    if (area.kind === "room") return 0;
    const raw = snap.in_tile_index;
    if (raw == null) {
      return area.reversed ? area.tiles.length - 1 : 0;
    }
    const byIndex = area.tiles.findIndex((t) => t.index === raw);
    if (byIndex >= 0) return byIndex;
    return Math.max(0, Math.min(area.tiles.length - 1, raw));
  }

  function getPartyWorldPos(snap) {
    if (!snap || !snap.map || !snap.map.areas) return null;
    const area = snap.map.areas[snap.in_area];
    if (!area || !area.tiles || area.tiles.length === 0) return null;
    const idx = resolvePartyTileVecIndex(snap, area);
    return tileWorldCenter(area.tiles[idx]);
  }

  function resolveRoomSprites(area, dungeonId) {
    const tile = area.tiles[0];
    if (!tile) return { base: "room_empty", inset: null };

    if (area.is_entrance) {
      return { base: "room_entrance", inset: null };
    }
    if (area.is_secret || tile.content === "secret_treasure") {
      return { base: "room_treasure", inset: null, secretBadge: true };
    }
    switch (tile.content) {
      case "boss_battle":
        return {
          base: dungeonId === "courtyard" ? "cc_boss" : "room_boss",
          inset: null,
        };
      case "battle":
        return { base: "room_battle", inset: null };
      case "battle_and_treasure":
        return { base: "room_battle", inset: "room_treasure" };
      case "battle_and_curio":
        return {
          base: "room_battle",
          inset:
            tile.curio && TREASURE_CURIO_IDS.has(tile.curio.id)
              ? "room_treasure"
              : "room_curio",
        };
      case "battle_and_quest_curio":
        return { base: "room_battle", inset: "room_curio", questBadge: true };
      case "quest_room":
        return { base: "room_curio", inset: null, questBadge: true };
      case "curio":
        return {
          base:
            tile.curio && TREASURE_CURIO_IDS.has(tile.curio.id)
              ? "room_treasure"
              : "room_curio",
          inset: null,
          questBadge: Boolean(tile.curio && tile.curio.is_quest),
        };
      default:
        return { base: "room_empty", inset: null };
    }
  }

  function resolveCorridorMarker(tile) {
    switch (tile.content) {
      case "battle":
      case "boss_battle":
        return "marker_battle";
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

  function supplyStock(supplyId) {
    const snap = state.snapshot;
    if (!snap || !snap.supplies || !supplyId) return 0;
    return snap.supplies[supplyId] ? snap.supplies[supplyId].amount : 0;
  }

  function supplyLabel(supplyId, fallback) {
    const snap = state.snapshot;
    if (snap && snap.supplies && snap.supplies[supplyId] && snap.supplies[supplyId].name_zh) {
      return snap.supplies[supplyId].name_zh;
    }
    return fallback;
  }

  // =========================================================================
  // Camera & Coordinate Transforms
  // =========================================================================

  function getCanvasViewportInsets() {
    const rect = el.canvas.getBoundingClientRect();
    const isDesktop = window.innerWidth >= 920;
    const topPad = (el.topHud ? el.topHud.offsetHeight : 96) + 14;
    const bottomPad = isDesktop ? 24 : 122;
    return {
      width: rect.width,
      height: rect.height,
      topPad,
      bottomPad,
      sidePad: isDesktop ? 28 : 16,
    };
  }

  function computeExactMapBounds(snap) {
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const area of Object.values(snap.map.areas)) {
      const half = area.kind === "room" ? ROOM_SIZE / 2 + 6 : TILE_SIZE / 2 + 4;
      for (const tile of area.tiles) {
        const p = tileWorldCenter(tile);
        if (p.x - half < minX) minX = p.x - half;
        if (p.x + half > maxX) maxX = p.x + half;
        if (p.y - half < minY) minY = p.y - half;
        if (p.y + half > maxY) maxY = p.y + half;
      }
    }
    if (!Number.isFinite(minX)) {
      return { minX: -32, maxX: 32, minY: -32, maxY: 32 };
    }
    return { minX, maxX, minY, maxY };
  }

  function fitMapToView(immediate = false) {
    const snap = state.snapshot;
    if (!snap || !snap.map) return;

    const { width, height, topPad, bottomPad, sidePad } = getCanvasViewportInsets();
    if (width <= 0 || height <= 0) return;

    const bounds = computeExactMapBounds(snap);
    const worldW = Math.max(ROOM_SIZE, bounds.maxX - bounds.minX);
    const worldH = Math.max(ROOM_SIZE, bounds.maxY - bounds.minY);
    const centerX = (bounds.minX + bounds.maxX) / 2;
    const centerY = (bounds.minY + bounds.maxY) / 2;

    const availW = Math.max(120, width - sidePad * 2);
    const availH = Math.max(160, height - topPad - bottomPad);
    const fitScale = Math.min(availW / worldW, availH / worldH);
    const clampedScale = Math.max(0.28, Math.min(2.2, fitScale));

    // Shift camera target slightly so map centers inside the usable area between HUD & dock
    const centerOffsetY = (topPad - bottomPad) / 2;

    state.cam.targetScale = clampedScale;
    state.cam.targetX = centerX;
    state.cam.targetY = centerY - centerOffsetY / clampedScale;
    state.cam.userMoved = false;

    if (immediate || !state.cam.initialized) {
      state.cam.x = state.cam.targetX;
      state.cam.y = state.cam.targetY;
      state.cam.scale = state.cam.targetScale;
      state.cam.initialized = true;
    }
  }

  function focusWorldPoint(wx, wy, desiredScale = null) {
    const { topPad, bottomPad } = getCanvasViewportInsets();
    const scale = desiredScale
      ? Math.max(0.4, Math.min(2.8, desiredScale))
      : Math.max(state.cam.targetScale, 1.05);
    const centerOffsetY = (topPad - bottomPad) / 2;
    state.cam.userMoved = true;
    state.cam.targetScale = scale;
    state.cam.targetX = wx;
    state.cam.targetY = wy - centerOffsetY / scale;
  }

  function screenToWorld(sx, sy) {
    const rect = el.canvas.getBoundingClientRect();
    const cx = rect.width / 2;
    const cy = rect.height / 2;
    return {
      x: (sx - cx) / state.cam.scale + state.cam.x,
      y: (sy - cy) / state.cam.scale + state.cam.y,
    };
  }

  function resizeCanvas() {
    const rect = el.canvas.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 3.5);
    const targetW = Math.max(1, Math.round(rect.width * dpr));
    const targetH = Math.max(1, Math.round(rect.height * dpr));
    if (el.canvas.width !== targetW || el.canvas.height !== targetH) {
      el.canvas.width = targetW;
      el.canvas.height = targetH;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }

  // =========================================================================
  // Authentic Darkest Dungeon Canvas Renderer
  // =========================================================================

  function renderFrame(nowMs) {
    resizeCanvas();

    const rect = el.canvas.getBoundingClientRect();
    const viewW = rect.width;
    const viewH = rect.height;

    // Smooth camera interpolation
    const ease = 0.18;
    state.cam.x += (state.cam.targetX - state.cam.x) * ease;
    state.cam.y += (state.cam.targetY - state.cam.y) * ease;
    state.cam.scale += (state.cam.targetScale - state.cam.scale) * ease;

    // Clear with obsidian dungeon background
    ctx.fillStyle = "#060607";
    ctx.fillRect(0, 0, viewW, viewH);

    const snap = state.snapshot;
    if (!snap || !snap.map) {
      requestAnimationFrame(renderFrame);
      return;
    }

    const cam = state.cam;
    ctx.save();
    ctx.translate(viewW / 2, viewH / 2);
    ctx.scale(cam.scale, cam.scale);
    ctx.translate(-cam.x, -cam.y);

    // 1. Authentic Darkest Dungeon 24x24 Stone Grid (mirrors panels/panel_map.png)
    drawDungeonGrid(viewW, viewH, cam);

    const areas = Object.values(snap.map.areas);
    const corridors = [];
    const rooms = [];
    for (const a of areas) {
      if (a.kind === "room") rooms.push(a);
      else corridors.push(a);
    }

    // 2. Secret passage dashed golden connector beneath tiles
    drawSecretLinks(corridors, snap.map.areas, nowMs);

    // 3. Corridor tiles (24x24) — drawn BEFORE rooms so doorway tiles tuck seamlessly under 64x64 rooms
    for (const corr of corridors) {
      for (const tile of corr.tiles) {
        drawCorridorTile(corr, tile, nowMs);
      }
    }

    // 4. Tactical route overlay (Auto-Planned optimal route takes priority over point-to-point)
    if (state.autoPlan && state.autoPlan.steps && state.autoPlan.steps.length > 1) {
      drawAutoPlanOverlay(state.autoPlan, nowMs);
    } else if (
      state.activeRoute &&
      ((Array.isArray(state.activeRoute.tiles) && state.activeRoute.tiles.length > 1) ||
        state.activeRoute.areas.length > 1)
    ) {
      drawRouteOverlay(snap, state.activeRoute, nowMs);
    }

    // 5. Room tiles (64x64) — drawn ABOVE corridor doorway tiles just like Darkest Dungeon
    for (const room of rooms) {
      drawRoomTile(room, snap.dungeon_id, nowMs);
    }

    // 6. Selected Corridor Tile Bracket (drawn above rooms if a corridor tile is selected)
    if (state.selectedAreaId) {
      const selArea = snap.map.areas[state.selectedAreaId];
      if (selArea && selArea.kind === "corridor") {
        const selTile = selArea.tiles[state.selectedTileIndex];
        if (selTile) {
          const p = tileWorldCenter(selTile);
          drawSelectionBrackets(p.x - TILE_SIZE / 2 - 2, p.y - TILE_SIZE / 2 - 2, TILE_SIZE + 4, TILE_SIZE + 4, 6);
        }
      }
    }

    // 6.5 Auto-Plan Turnaround & Numbered Waypoint Badges (drawn crisp above rooms)
    if (state.autoPlan) {
      drawAutoPlanMarkers(snap, state.autoPlan, nowMs);
    }

    // 7. Party Location Indicator (original indicator.png, 51x48, exact panel.map.darkest bounce)
    const partyTarget = getPartyWorldPos(snap);
    if (partyTarget) {
      if (!state.partyPos.initialized) {
        state.partyPos.x = partyTarget.x;
        state.partyPos.y = partyTarget.y;
        state.partyPos.initialized = true;
      } else {
        state.partyPos.x += (partyTarget.x - state.partyPos.x) * 0.2;
        state.partyPos.y += (partyTarget.y - state.partyPos.y) * 0.2;
      }
      drawPartyIndicator(state.partyPos.x, state.partyPos.y, nowMs);
    }

    ctx.restore();

    // Subtle dark vignette framing the viewport edges
    drawViewportVignette(viewW, viewH);

    requestAnimationFrame(renderFrame);
  }

  function drawDungeonGrid(viewW, viewH, cam) {
    const halfW = viewW / (2 * cam.scale);
    const halfH = viewH / (2 * cam.scale);
    const minX = Math.floor((cam.x - halfW) / TILE_SIZE) * TILE_SIZE - TILE_SIZE;
    const maxX = Math.ceil((cam.x + halfW) / TILE_SIZE) * TILE_SIZE + TILE_SIZE;
    const minY = Math.floor((cam.y - halfH) / TILE_SIZE) * TILE_SIZE - TILE_SIZE;
    const maxY = Math.ceil((cam.y + halfH) / TILE_SIZE) * TILE_SIZE + TILE_SIZE;

    ctx.beginPath();
    ctx.strokeStyle = "rgba(180, 172, 152, 0.055)";
    ctx.lineWidth = Math.max(0.75, 1 / cam.scale);
    for (let x = minX; x <= maxX; x += TILE_SIZE) {
      ctx.moveTo(x - TILE_SIZE / 2, minY);
      ctx.lineTo(x - TILE_SIZE / 2, maxY);
    }
    for (let y = minY; y <= maxY; y += TILE_SIZE) {
      ctx.moveTo(minX, y - TILE_SIZE / 2);
      ctx.lineTo(maxX, y - TILE_SIZE / 2);
    }
    ctx.stroke();
  }

  function drawSecretLinks(corridors, areasMap, nowMs) {
    const pulse = 0.55 + 0.35 * Math.sin(nowMs * 0.003);
    for (const corr of corridors) {
      for (const tile of corr.tiles) {
        if (tile.content === "secret_entrance" && tile.door_to && areasMap[tile.door_to]) {
          const secArea = areasMap[tile.door_to];
          if (!secArea.tiles || !secArea.tiles[0]) continue;
          const a = tileWorldCenter(tile);
          const b = tileWorldCenter(secArea.tiles[0]);

          ctx.save();
          ctx.beginPath();
          ctx.setLineDash([5, 5]);
          ctx.lineDashOffset = -(nowMs * 0.015);
          ctx.strokeStyle = `rgba(245, 200, 75, ${pulse.toFixed(3)})`;
          ctx.lineWidth = 2.2;
          ctx.moveTo(a.x, a.y);
          ctx.lineTo(b.x, b.y);
          ctx.stroke();
          ctx.restore();
        }
      }
    }
  }

  function drawCorridorTile(corr, tile, nowMs) {
    const p = tileWorldCenter(tile);
    const x = p.x - TILE_SIZE / 2;
    const y = p.y - TILE_SIZE / 2;

    // Base hallway tile: exact in-game full-reveal look
    // Visited -> hall_clear; Unvisited/Scouted -> hall_dim (strictly per-tile so entering 1 tile doesn't light the whole corridor)
    const isVisited = tile.knowledge === "visited";
    const baseName = isVisited ? "hall_clear" : "hall_dim";
    const baseImg = state.sprites.get(baseName);
    if (baseImg) {
      ctx.drawImage(baseImg, x, y, TILE_SIZE, TILE_SIZE);
    } else {
      ctx.fillStyle = isVisited ? "#68645c" : "#2e2d29";
      ctx.fillRect(x, y, TILE_SIZE, TILE_SIZE);
    }

    // Event marker (24x24 original sprite)
    const markerName = resolveCorridorMarker(tile);
    if (markerName) {
      const markerImg = state.sprites.get(markerName);
      if (markerImg) {
        ctx.drawImage(markerImg, x, y, TILE_SIZE, TILE_SIZE);
      }
    }

    // Highlight quest curio inside corridor with golden pulse & star pip
    if (tile.curio && tile.curio.is_quest) {
      const glow = 0.65 + 0.35 * Math.sin(nowMs * 0.0045);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 224, 112, ${glow.toFixed(3)})`;
      ctx.lineWidth = 2;
      ctx.strokeRect(x + 1, y + 1, TILE_SIZE - 2, TILE_SIZE - 2);
      drawQuestStar(x + TILE_SIZE - 4, y + 4, 5.5);
      ctx.restore();
    } else if (tile.curio && tile.curio.risk === "danger") {
      const glow = 0.6 + 0.4 * Math.sin(nowMs * 0.006);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 58, 42, ${glow.toFixed(3)})`;
      ctx.lineWidth = 2;
      ctx.strokeRect(x + 1, y + 1, TILE_SIZE - 2, TILE_SIZE - 2);
      ctx.restore();
    }
  }

  function drawRoomTile(room, dungeonId, nowMs) {
    const tile = room.tiles[0];
    if (!tile) return;
    const p = tileWorldCenter(tile);
    const x = p.x - ROOM_SIZE / 2;
    const y = p.y - ROOM_SIZE / 2;

    const spec = resolveRoomSprites(room, dungeonId);
    const visited = room.knowledge === "visited";

    // Crisp drop shadow separating room from underlying corridor doorways
    ctx.save();
    ctx.shadowColor = "rgba(0, 0, 0, 0.88)";
    ctx.shadowBlur = 10;
    ctx.shadowOffsetY = 2;

    const baseImg = state.sprites.get(spec.base);
    if (baseImg) {
      ctx.drawImage(baseImg, x, y, ROOM_SIZE, ROOM_SIZE);
    } else {
      ctx.fillStyle = "#2b2a27";
      ctx.fillRect(x, y, ROOM_SIZE, ROOM_SIZE);
    }
    ctx.restore();

    // Combined rooms (Battle + Treasure / Battle + Curio): draw crisp uncropped inset icon in bottom-right
    if (spec.inset) {
      const insetImg = state.sprites.get(spec.inset);
      if (insetImg) {
        const size = 28;
        const ix = x + ROOM_SIZE - size - 4;
        const iy = y + ROOM_SIZE - size - 4;
        ctx.save();
        ctx.fillStyle = "#050505";
        ctx.fillRect(ix - 2, iy - 2, size + 4, size + 4);
        ctx.drawImage(insetImg, ix, iy, size, size);
        ctx.strokeStyle = spec.questBadge ? "#f5cf64" : "#8b8473";
        ctx.lineWidth = 1.4;
        ctx.strokeRect(ix - 1, iy - 1, size + 2, size + 2);
        ctx.restore();
      }
    }

    // Authentic Darkest Dungeon visited room overlay (marker_room_visited.png: golden border + checkmark)
    if (visited) {
      const visitedImg = state.sprites.get("marker_room_visited");
      if (visitedImg) {
        ctx.drawImage(visitedImg, x, y, ROOM_SIZE, ROOM_SIZE);
      }
    }

    // Secret room golden frame + original secret star emblem
    if (spec.secretBadge) {
      const pulse = 0.65 + 0.35 * Math.sin(nowMs * 0.0035);
      ctx.save();
      ctx.strokeStyle = `rgba(248, 206, 84, ${pulse.toFixed(3)})`;
      ctx.lineWidth = 2.5;
      ctx.strokeRect(x - 1, y - 1, ROOM_SIZE + 2, ROOM_SIZE + 2);
      const starImg = state.sprites.get("marker_secret");
      if (starImg) {
        ctx.drawImage(starImg, x + ROOM_SIZE - 20, y - 6, 24, 24);
      }
      ctx.restore();
    }

    // Quest objective room golden halo + crisp star crest
    if (spec.questBadge || isQuestRoom(room)) {
      const pulse = 0.6 + 0.4 * Math.sin(nowMs * 0.0045);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 220, 102, ${pulse.toFixed(3)})`;
      ctx.lineWidth = 2.6;
      ctx.strokeRect(x - 2, y - 2, ROOM_SIZE + 4, ROOM_SIZE + 4);
      drawQuestStar(x + ROOM_SIZE - 4, y + 4, 9);
      ctx.restore();
    } else if (isDangerArea(room)) {
      const pulse = 0.55 + 0.45 * Math.sin(nowMs * 0.006);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 58, 42, ${pulse.toFixed(3)})`;
      ctx.lineWidth = 2.4;
      ctx.strokeRect(x - 2, y - 2, ROOM_SIZE + 4, ROOM_SIZE + 4);
      ctx.restore();
    }

    // Selected room corner brackets
    if (state.selectedAreaId === room.id) {
      drawSelectionBrackets(x - 5, y - 5, ROOM_SIZE + 10, ROOM_SIZE + 10, 13);
    }
  }

  function drawRouteOverlay(snap, route, nowMs) {
    const pts = buildRoutePolyline(snap, route);
    if (pts.length < 2) return;

    ctx.save();
    ctx.lineCap = "round";
    ctx.lineJoin = "round";

    // Dark ink under-stroke for crisp legibility over all markers
    ctx.beginPath();
    ctx.moveTo(pts[0].x, pts[0].y);
    for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
    ctx.strokeStyle = "rgba(0, 0, 0, 0.78)";
    ctx.lineWidth = 7;
    ctx.stroke();

    // Warm glowing gold tactical path
    ctx.beginPath();
    ctx.moveTo(pts[0].x, pts[0].y);
    for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
    ctx.strokeStyle = "rgba(248, 206, 92, 0.9)";
    ctx.lineWidth = 3.2;
    ctx.setLineDash([8, 6]);
    ctx.lineDashOffset = -(nowMs * 0.025);
    ctx.stroke();
    ctx.restore();
  }

  function drawAutoPlanOverlay(plan, nowMs) {
    const steps = plan.steps;
    if (!steps || steps.length < 2) return;

    const isProfit = plan.mode === "safe_max_profit";
    const forwardColor = isProfit ? "rgba(86, 224, 170, 0.95)" : "rgba(248, 206, 86, 0.95)";
    const backtrackColor = isProfit ? "rgba(116, 208, 255, 0.94)" : "rgba(255, 162, 74, 0.94)";

    // Split step transitions into contiguous forward vs mid-corridor backtrack runs
    const runs = [];
    for (let i = 1; i < steps.length; i++) {
      const a = steps[i - 1];
      const b = steps[i];
      const isBack = Boolean(b.is_backtrack);
      const ax = a.mx * TILE_SIZE;
      const ay = a.my * TILE_SIZE;
      const bx = b.mx * TILE_SIZE;
      const by = b.my * TILE_SIZE;

      let p1 = { x: ax, y: ay };
      let p2 = { x: bx, y: by };

      // Offset backtrack segments slightly perpendicular so forward & return paths remain clearly readable
      if (isBack) {
        const dx = bx - ax;
        const dy = by - ay;
        const len = Math.hypot(dx, dy) || 1;
        const offset = 5.5;
        const nx = (-dy / len) * offset;
        const ny = (dx / len) * offset;
        p1 = { x: ax + nx, y: ay + ny };
        p2 = { x: bx + nx, y: by + ny };
      }

      const lastRun = runs[runs.length - 1];
      if (lastRun && lastRun.isBack === isBack) {
        lastRun.pts.push(p2);
      } else {
        runs.push({ isBack, pts: [p1, p2] });
      }
    }

    ctx.save();
    ctx.lineCap = "round";
    ctx.lineJoin = "round";

    // Draw forward runs first, then offset backtrack runs on top
    for (const passBack of [false, true]) {
      for (const run of runs) {
        if (run.isBack !== passBack || run.pts.length < 2) continue;

        ctx.beginPath();
        ctx.moveTo(run.pts[0].x, run.pts[0].y);
        for (let i = 1; i < run.pts.length; i++) {
          ctx.lineTo(run.pts[i].x, run.pts[i].y);
        }
        ctx.setLineDash([]);
        ctx.strokeStyle = "rgba(0, 0, 0, 0.84)";
        ctx.lineWidth = run.isBack ? 6.2 : 7.4;
        ctx.stroke();

        ctx.beginPath();
        ctx.moveTo(run.pts[0].x, run.pts[0].y);
        for (let i = 1; i < run.pts.length; i++) {
          ctx.lineTo(run.pts[i].x, run.pts[i].y);
        }
        ctx.strokeStyle = run.isBack ? backtrackColor : forwardColor;
        ctx.lineWidth = run.isBack ? 2.9 : 3.6;
        ctx.setLineDash(run.isBack ? [5, 5] : [9, 6]);
        ctx.lineDashOffset = -(nowMs * (run.isBack ? 0.032 : 0.026));
        ctx.stroke();
      }
    }

    ctx.restore();
  }

  function drawAutoPlanMarkers(snap, plan, nowMs) {
    const isProfit = plan.mode === "safe_max_profit";
    const steps = plan.steps || [];
    const pulse = 0.72 + 0.28 * Math.sin(nowMs * 0.005);

    // 1. Mid-corridor turnaround badges (↩)
    for (let i = 0; i < steps.length; i++) {
      const s = steps[i];
      if (!s.is_turnaround) continue;
      const wx = s.mx * TILE_SIZE;
      const wy = s.my * TILE_SIZE;
      const bx = wx - 11;
      const by = wy + 11;

      ctx.save();
      ctx.beginPath();
      ctx.arc(bx, by, 9, 0, Math.PI * 2);
      ctx.fillStyle = isProfit ? "rgba(18, 46, 58, 0.96)" : "rgba(56, 30, 10, 0.96)";
      ctx.fill();
      ctx.lineWidth = 1.8;
      ctx.strokeStyle = isProfit
        ? `rgba(116, 208, 255, ${pulse.toFixed(3)})`
        : `rgba(255, 168, 82, ${pulse.toFixed(3)})`;
      ctx.stroke();

      ctx.fillStyle = isProfit ? "#c8eeff" : "#ffe0b2";
      ctx.font = "700 11px system-ui, sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText("↩", bx, by + 0.5);
      ctx.restore();
    }

    // 2. Numbered Waypoint Badges (1, 2, 3...)
    for (const wp of plan.waypoints || []) {
      const area = snap.map.areas[wp.area_id];
      const wx = wp.mx * TILE_SIZE;
      const wy = wp.my * TILE_SIZE;
      const isRoom = area && area.kind === "room";
      const bx = isRoom ? wx - ROOM_SIZE / 2 + 8 : wx + 10;
      const by = isRoom ? wy - ROOM_SIZE / 2 + 8 : wy - 10;
      const radius = isRoom ? 11 : 9.5;

      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.92)";
      ctx.shadowBlur = 6;
      ctx.beginPath();
      ctx.arc(bx, by, radius, 0, Math.PI * 2);
      ctx.fillStyle = isProfit ? "#56d9a8" : "#f5cc58";
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = "#080706";
      ctx.stroke();

      ctx.shadowBlur = 0;
      ctx.fillStyle = "#080706";
      ctx.font = `800 ${isRoom ? 12 : 10.5}px system-ui, sans-serif`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(String(wp.order), bx, by + 0.5);
      ctx.restore();
    }
  }

  function buildRoutePolyline(snap, route) {
    if (route && Array.isArray(route.tiles) && route.tiles.length > 0) {
      return route.tiles.map((t) => ({
        x: t.mx * TILE_SIZE,
        y: t.my * TILE_SIZE,
      }));
    }

    const pts = [];
    const areas = route.areas.map((id) => snap.map.areas[id]).filter(Boolean);
    for (let i = 0; i < areas.length; i++) {
      const area = areas[i];
      if (area.kind === "room") {
        if (area.tiles[0]) pts.push(tileWorldCenter(area.tiles[0]));
      } else {
        const prev = i > 0 ? areas[i - 1] : null;
        const next = i + 1 < areas.length ? areas[i + 1] : null;
        const orderedTiles = [...area.tiles];
        // Orient corridor tiles to walk from prev room toward next room
        if (prev && area.endpoints) {
          if (area.endpoints[1] === prev.id) {
            orderedTiles.reverse();
          }
        } else if (next && area.endpoints) {
          if (area.endpoints[0] === next.id) {
            orderedTiles.reverse();
          }
        }
        // If stepping into a secret room mid-corridor, stop at secret entrance tile
        for (const t of orderedTiles) {
          pts.push(tileWorldCenter(t));
          if (next && next.is_secret && t.door_to === next.id) {
            break;
          }
        }
      }
    }
    return pts;
  }

  function drawPartyIndicator(wx, wy, nowMs) {
    // Exact animation spec from panel.map.darkest:
    // .bounce 5 .up_time 0.50 .down_time 0.50 .max_scale 1.05 .min_scale 0.95
    const phase = (nowMs % 1000) / 1000;
    const wave = Math.sin(phase * Math.PI * 2);
    const bounceY = -wave * 5 - 6;
    const scale = 1.0 + wave * 0.05;

    // Subtle warm ambient halo behind the party marker
    const haloRadius = 42;
    const grad = ctx.createRadialGradient(wx, wy, 2, wx, wy, haloRadius);
    grad.addColorStop(0, "rgba(255, 168, 42, 0.28)");
    grad.addColorStop(0.55, "rgba(255, 92, 12, 0.11)");
    grad.addColorStop(1, "rgba(0, 0, 0, 0)");
    ctx.fillStyle = grad;
    ctx.beginPath();
    ctx.arc(wx, wy, haloRadius, 0, Math.PI * 2);
    ctx.fill();

    const img = state.sprites.get("indicator");
    const drawW = INDICATOR_W * scale;
    const drawH = INDICATOR_H * scale;
    if (img) {
      ctx.drawImage(img, wx - drawW / 2, wy - drawH / 2 + bounceY, drawW, drawH);
    }
  }

  function drawSelectionBrackets(x, y, w, h, arm) {
    ctx.save();
    ctx.strokeStyle = "#ffe58c";
    ctx.lineWidth = 2.6;
    ctx.shadowColor = "rgba(255, 210, 82, 0.85)";
    ctx.shadowBlur = 8;

    ctx.beginPath();
    // Top-left
    ctx.moveTo(x, y + arm);
    ctx.lineTo(x, y);
    ctx.lineTo(x + arm, y);
    // Top-right
    ctx.moveTo(x + w - arm, y);
    ctx.lineTo(x + w, y);
    ctx.lineTo(x + w, y + arm);
    // Bottom-right
    ctx.moveTo(x + w, y + h - arm);
    ctx.lineTo(x + w, y + h);
    ctx.lineTo(x + w - arm, y + h);
    // Bottom-left
    ctx.moveTo(x + arm, y + h);
    ctx.lineTo(x, y + h);
    ctx.lineTo(x, y + h - arm);
    ctx.stroke();
    ctx.restore();
  }

  function drawQuestStar(cx, cy, radius) {
    ctx.save();
    ctx.beginPath();
    for (let i = 0; i < 10; i++) {
      const r = i % 2 === 0 ? radius : radius * 0.44;
      const angle = (Math.PI / 5) * i - Math.PI / 2;
      const px = cx + Math.cos(angle) * r;
      const py = cy + Math.sin(angle) * r;
      if (i === 0) ctx.moveTo(px, py);
      else ctx.lineTo(px, py);
    }
    ctx.closePath();
    ctx.fillStyle = "#ffe275";
    ctx.strokeStyle = "#090705";
    ctx.lineWidth = 1.6;
    ctx.fill();
    ctx.stroke();
    ctx.restore();
  }

  function drawViewportVignette(viewW, viewH) {
    const grad = ctx.createRadialGradient(
      viewW / 2,
      viewH / 2,
      Math.min(viewW, viewH) * 0.32,
      viewW / 2,
      viewH / 2,
      Math.max(viewW, viewH) * 0.72
    );
    grad.addColorStop(0, "rgba(0,0,0,0)");
    grad.addColorStop(1, "rgba(0,0,0,0.46)");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, viewW, viewH);
  }

  // =========================================================================
  // Hit Testing & Map Selection
  // =========================================================================

  function hitTestWorld(wx, wy) {
    const snap = state.snapshot;
    if (!snap || !snap.map) return null;

    const areas = Object.values(snap.map.areas);
    // Check rooms first (higher visual z-order, generous touch padding)
    const roomHalf = ROOM_SIZE / 2 + 4;
    for (const area of areas) {
      if (area.kind !== "room" || !area.tiles[0]) continue;
      const p = tileWorldCenter(area.tiles[0]);
      if (Math.abs(wx - p.x) <= roomHalf && Math.abs(wy - p.y) <= roomHalf) {
        return { areaId: area.id, tileIndex: 0 };
      }
    }

    // Check corridor tiles (generous touch radius for mobile fingers)
    const tileHalf = TILE_SIZE / 2 + 5;
    let best = null;
    let bestDist = Infinity;
    for (const area of areas) {
      if (area.kind !== "corridor") continue;
      for (let i = 0; i < area.tiles.length; i++) {
        const p = tileWorldCenter(area.tiles[i]);
        const dx = wx - p.x;
        const dy = wy - p.y;
        if (Math.abs(dx) <= tileHalf && Math.abs(dy) <= tileHalf) {
          const d = dx * dx + dy * dy;
          if (d < bestDist) {
            bestDist = d;
            best = { areaId: area.id, tileIndex: i };
          }
        }
      }
    }
    return best;
  }

  async function selectLocation(areaId, tileIndex = 0, shouldFocus = false) {
    const snap = state.snapshot;
    if (!snap || !snap.map || !snap.map.areas[areaId]) {
      clearSelection();
      return;
    }

    const area = snap.map.areas[areaId];
    const clampedIdx = Math.max(0, Math.min(area.tiles.length - 1, tileIndex));
    state.selectedAreaId = areaId;
    state.selectedTileIndex = clampedIdx;
    state.activeRoute = null;

    if (shouldFocus && area.tiles[clampedIdx]) {
      const p = tileWorldCenter(area.tiles[clampedIdx]);
      focusWorldPoint(p.x, p.y, Math.max(state.cam.targetScale, 1.15));
    }

    renderInspectCard();
    // Temporarily hide plan card while inspecting a specific tile (route stays visible on canvas)
    el.planCard.classList.add("hidden");

    // Fetch shortest tactical path if destination differs from party's exact current tile
    const partyVecIdx =
      areaId === snap.in_area ? resolvePartyTileVecIndex(snap, area) : -1;
    const needsRoute =
      areaId !== snap.in_area ||
      (area.kind === "corridor" && clampedIdx !== partyVecIdx);
    if (needsRoute) {
      const selTile = area.tiles[clampedIdx];
      const tileParam =
        area.kind === "corridor" && selTile != null
          ? `&tile=${encodeURIComponent(selTile.index)}`
          : "";
      try {
        const res = await fetch(
          `/api/route?to=${encodeURIComponent(areaId)}${tileParam}`
        );
        if (
          res.ok &&
          state.selectedAreaId === areaId &&
          state.selectedTileIndex === clampedIdx
        ) {
          state.activeRoute = await res.json();
          renderInspectRoute();
        }
      } catch {
        // Ignore transient network hiccups
      }
    }
  }

  function clearSelection() {
    state.selectedAreaId = null;
    state.selectedTileIndex = 0;
    state.activeRoute = null;
    el.inspectCard.classList.add("hidden");
    if (state.autoPlan && state.snapshot) {
      el.planCard.classList.remove("hidden");
    }
  }

  // =========================================================================
  // Optimal Auto-Route Planner (Fastest Quest & Safe Max Profit)
  // =========================================================================

  function syncPlanModeButtons() {
    const mode = state.autoPlanMode;
    document.querySelectorAll("[data-plan-mode]").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.planMode === mode);
    });
  }

  async function toggleAutoPlan(mode) {
    if (state.autoPlanMode === mode) {
      clearAutoPlan();
      return;
    }
    await loadAutoPlan(mode, true);
  }

  async function loadAutoPlan(mode, shouldFrame = false) {
    if (!state.snapshot) return;
    state.autoPlanMode = mode;
    syncPlanModeButtons();

    const seq = ++state.planFetchSeq;
    try {
      const res = await fetch(`/api/plan?mode=${encodeURIComponent(mode)}`, {
        cache: "no-store",
      });
      if (!res.ok || seq !== state.planFetchSeq || state.autoPlanMode !== mode) {
        return;
      }
      const plan = await res.json();
      state.autoPlan = plan;

      if (shouldFrame) {
        // Dismiss inspect card so user immediately sees the planned route summary
        state.selectedAreaId = null;
        state.activeRoute = null;
        el.inspectCard.classList.add("hidden");
        state.planExpanded = plan.waypoints && plan.waypoints.length > 0 && window.innerWidth >= 920;
        frameAutoPlan(plan);
      }

      renderAutoPlanCard();
    } catch {
      // Ignore transient network hiccups
    }
  }

  function clearAutoPlan() {
    state.autoPlanMode = null;
    state.autoPlan = null;
    state.planExpanded = false;
    syncPlanModeButtons();
    el.planCard.classList.add("hidden");
  }

  function frameAutoPlan(plan) {
    if (!plan || !plan.steps || plan.steps.length <= 1) return;
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const s of plan.steps) {
      const wx = s.mx * TILE_SIZE;
      const wy = s.my * TILE_SIZE;
      const pad = s.is_room ? ROOM_SIZE / 2 + 16 : TILE_SIZE / 2 + 16;
      if (wx - pad < minX) minX = wx - pad;
      if (wx + pad > maxX) maxX = wx + pad;
      if (wy - pad < minY) minY = wy - pad;
      if (wy + pad > maxY) maxY = wy + pad;
    }
    if (!Number.isFinite(minX)) return;

    const { width, height, topPad, bottomPad, sidePad } = getCanvasViewportInsets();
    const extraBottom = window.innerWidth < 920 ? 115 : 30;
    const availW = Math.max(120, width - sidePad * 2);
    const availH = Math.max(140, height - topPad - bottomPad - extraBottom);
    const worldW = Math.max(ROOM_SIZE * 2, maxX - minX);
    const worldH = Math.max(ROOM_SIZE * 2, maxY - minY);
    const scale = Math.max(0.35, Math.min(1.85, Math.min(availW / worldW, availH / worldH)));
    const centerX = (minX + maxX) / 2;
    const centerY = (minY + maxY) / 2;
    const centerOffsetY = (topPad - (bottomPad + extraBottom)) / 2;

    state.cam.userMoved = true;
    state.cam.targetScale = scale;
    state.cam.targetX = centerX;
    state.cam.targetY = centerY - centerOffsetY / scale;
  }

  function renderAutoPlanCard() {
    const plan = state.autoPlan;
    const snap = state.snapshot;
    if (!plan || !snap) {
      el.planCard.classList.add("hidden");
      return;
    }

    const isProfit = plan.mode === "safe_max_profit";
    el.planCard.classList.toggle("mode-profit", isProfit);
    el.planModePill.className = `plan-mode-pill ${isProfit ? "profit" : "fastest"}`;
    el.planModePill.textContent = isProfit ? "🛡 避战利益" : "⚡ 最快任务";
    el.planTitle.textContent = plan.mode_name;
    el.planSummary.textContent = plan.summary;

    const metrics = [];
    if (plan.completed && plan.total_steps === 0) {
      metrics.push(`<span class="route-pill ok">✓ 任务已完成，可立即返回城镇</span>`);
    } else if (!plan.feasible) {
      metrics.push(`<span class="route-pill danger">暂无可行路线</span>`);
    } else {
      if (plan.completed) {
        metrics.push(`<span class="route-pill ok">✓ 任务已完成</span>`);
      }
      metrics.push(`<span class="route-pill">${plan.total_steps} 步</span>`);
      if (isProfit) {
        if (plan.battles === 0) {
          metrics.push(`<span class="route-pill ok">🛡 全程 0 战</span>`);
        } else {
          metrics.push(`<span class="route-pill mandatory">🛡 ${plan.battles} 必经战 · 0 额外战</span>`);
        }
        if (plan.estimated_profit > 0) {
          metrics.push(`<span class="route-pill profit">✦ 预估收益 +${plan.estimated_profit}</span>`);
        }
      } else if (plan.battles > 0) {
        metrics.push(`<span class="route-pill danger">⚔ ${plan.battles} 战</span>`);
      } else {
        metrics.push(`<span class="route-pill ok">✓ 0 战</span>`);
      }
      if (plan.turnaround_count > 0) {
        metrics.push(
          `<span class="route-pill backtrack">↩ ${plan.turnaround_count} 次中途折返 (${plan.backtrack_steps}步)</span>`
        );
      }
      if (plan.obstacles > 0) {
        const shovels = supplyStock("shovel");
        const cls = plan.obstacles > shovels ? "danger" : "ok";
        metrics.push(`<span class="route-pill ${cls}">⛏ ${plan.obstacles} 障</span>`);
      }
      if (plan.traps > 0) {
        metrics.push(`<span class="route-pill">☠ ${plan.traps} 陷阱</span>`);
      }
      if (plan.hunger_checks > 0) {
        metrics.push(`<span class="route-pill">🍖 ${plan.hunger_checks} 饥饿</span>`);
      }
    }
    el.planMetrics.innerHTML = metrics.join("");

    // Body: supplies needed, warnings, and clickable numbered waypoint itinerary
    const bodyParts = [];
    if (plan.supplies_needed && plan.supplies_needed.length > 0) {
      const chips = plan.supplies_needed
        .map((s) => {
          const ok = s.in_stock >= s.needed;
          return `<span class="supply-match-pill ${ok ? "have" : "missing"}">${
            ok
              ? `✓ ${escapeHtml(s.name_zh)} 需×${s.needed} (剩${s.in_stock})`
              : `✗ ${escapeHtml(s.name_zh)} 需×${s.needed} (仅${s.in_stock})`
          }</span>`;
        })
        .join("");
      bodyParts.push(`<div class="plan-supply-row">${chips}</div>`);
    }

    if (plan.warnings && plan.warnings.length > 0) {
      for (const w of plan.warnings) {
        bodyParts.push(`<div class="plan-warning-box">⚠ ${escapeHtml(w)}</div>`);
      }
    }

    if (plan.waypoints && plan.waypoints.length > 0) {
      const rows = plan.waypoints
        .map((wp) => {
          const area = snap.map.areas[wp.area_id];
          const locText = area
            ? area.kind === "corridor"
              ? `${areaDisplayName(area)} · 第${wp.tile_index + 1}格`
              : areaDisplayName(area)
            : wp.area_id;
          const isQuestStop =
            wp.kind === "quest" ||
            wp.kind === "boss" ||
            wp.kind === "explore_room" ||
            wp.kind === "cleanse_battle";
          const roleBadge = isQuestStop
            ? `<span class="plan-role-tag quest">★ 任务</span>`
            : wp.value_score > 0
              ? `<span class="plan-role-tag loot">✦ +${wp.value_score}</span>`
              : "";
          const backTag = wp.will_backtrack_after
            ? `<span class="plan-backtrack-tag">↩ 拿完原路后退${
                wp.return_room_id && snap.map.areas[wp.return_room_id]
                  ? `回 ${escapeHtml(areaDisplayName(snap.map.areas[wp.return_room_id]))}`
                  : ""
              }</span>`
            : "";
          return `
            <button class="plan-waypoint-row" type="button" data-wp-area="${escapeHtml(wp.area_id)}" data-wp-tile="${wp.tile_index}">
              <span class="plan-wp-num ${isQuestStop ? "is-quest" : ""}">${wp.order}</span>
              <div class="plan-wp-main">
                <div class="plan-wp-title-line">
                  ${roleBadge}
                  <span class="plan-wp-title">${escapeHtml(wp.title)}</span>
                  <span class="plan-wp-loc">${escapeHtml(locText)}</span>
                </div>
                <div class="plan-wp-sub">
                  <span>${escapeHtml(wp.detail)}</span>
                  ${backTag}
                </div>
              </div>
              <span class="target-row-arrow">定位 ›</span>
            </button>
          `;
        })
        .join("");
      bodyParts.push(`<div class="plan-waypoint-list">${rows}</div>`);
    } else if (!plan.completed) {
      bodyParts.push(`<div class="empty-hint">${escapeHtml(plan.summary)}</div>`);
    }

    el.planBody.innerHTML = bodyParts.join("");
    const hasBody = bodyParts.length > 0;
    el.planToggleSteps.classList.toggle("hidden", !hasBody);
    el.planBody.classList.toggle("hidden", !state.planExpanded || !hasBody);
    el.planToggleSteps.textContent = state.planExpanded ? "收起 ▴" : `步骤 (${plan.waypoints.length}) ▾`;
    el.planToggleSteps.setAttribute("aria-expanded", String(state.planExpanded));

    el.planBody.querySelectorAll(".plan-waypoint-row").forEach((btn) => {
      btn.addEventListener("click", () => {
        const areaId = btn.dataset.wpArea;
        const tileIdx = Number(btn.dataset.wpTile || 0);
        const area = snap.map.areas[areaId];
        if (area && area.tiles[tileIdx]) {
          const p = tileWorldCenter(area.tiles[tileIdx]);
          focusWorldPoint(p.x, p.y, Math.max(state.cam.targetScale, 1.25));
        }
      });
    });

    if (!state.selectedAreaId) {
      el.planCard.classList.remove("hidden");
    }
  }

  // =========================================================================
  // Pointer / Multi-Touch Pan & Pinch-Zoom (Butter-Smooth on vivo X100 Ultra)
  // =========================================================================

  function setupCanvasGestures() {
    const canvas = el.canvas;

    canvas.addEventListener("pointerdown", (ev) => {
      canvas.setPointerCapture(ev.pointerId);
      state.pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });

      if (state.pointers.size === 1) {
        state.dragStart = {
          x: ev.clientX,
          y: ev.clientY,
          camX: state.cam.targetX,
          camY: state.cam.targetY,
        };
        state.dragMoved = false;
      } else if (state.pointers.size === 2) {
        const [a, b] = Array.from(state.pointers.values());
        state.pinchStartDist = Math.hypot(b.x - a.x, b.y - a.y) || 1;
        state.pinchStartScale = state.cam.targetScale;
        state.pinchCenter = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
        state.dragMoved = true;
      }
    });

    canvas.addEventListener("pointermove", (ev) => {
      if (!state.pointers.has(ev.pointerId)) return;
      state.pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });

      if (state.pointers.size === 1 && state.dragStart) {
        const dx = ev.clientX - state.dragStart.x;
        const dy = ev.clientY - state.dragStart.y;
        if (Math.hypot(dx, dy) > 6) {
          state.dragMoved = true;
          state.cam.userMoved = true;
        }
        state.cam.targetX = state.dragStart.camX - dx / state.cam.scale;
        state.cam.targetY = state.dragStart.camY - dy / state.cam.scale;
        state.cam.x = state.cam.targetX;
        state.cam.y = state.cam.targetY;
      } else if (state.pointers.size === 2) {
        const [a, b] = Array.from(state.pointers.values());
        const dist = Math.hypot(b.x - a.x, b.y - a.y) || 1;
        const midX = (a.x + b.x) / 2;
        const midY = (a.y + b.y) / 2;

        const rect = canvas.getBoundingClientRect();
        const prevWorld = screenToWorld(midX - rect.left, midY - rect.top);

        const nextScale = Math.max(
          0.3,
          Math.min(3.2, state.pinchStartScale * (dist / state.pinchStartDist))
        );
        state.cam.scale = nextScale;
        state.cam.targetScale = nextScale;
        state.cam.userMoved = true;

        // Keep pinch focal point anchored under fingers
        const cx = rect.width / 2;
        const cy = rect.height / 2;
        state.cam.x = prevWorld.x - (midX - rect.left - cx) / nextScale;
        state.cam.y = prevWorld.y - (midY - rect.top - cy) / nextScale;
        state.cam.targetX = state.cam.x;
        state.cam.targetY = state.cam.y;
      }
    });

    function onPointerEnd(ev) {
      const wasSingleTap =
        state.pointers.size === 1 && !state.dragMoved && ev.type === "pointerup";
      state.pointers.delete(ev.pointerId);

      if (state.pointers.size === 1) {
        const remaining = Array.from(state.pointers.values())[0];
        state.dragStart = {
          x: remaining.x,
          y: remaining.y,
          camX: state.cam.targetX,
          camY: state.cam.targetY,
        };
      } else {
        state.dragStart = null;
      }

      if (wasSingleTap) {
        const now = performance.now();
        const rect = canvas.getBoundingClientRect();
        const sx = ev.clientX - rect.left;
        const sy = ev.clientY - rect.top;
        const world = screenToWorld(sx, sy);
        const hit = hitTestWorld(world.x, world.y);

        if (hit) {
          selectLocation(hit.areaId, hit.tileIndex, false);
        } else if (now - state.lastTapTime < 280) {
          fitMapToView(false);
        } else {
          clearSelection();
        }
        state.lastTapTime = now;
      }
    }

    canvas.addEventListener("pointerup", onPointerEnd);
    canvas.addEventListener("pointercancel", onPointerEnd);

    // Desktop mouse wheel zoom anchored at cursor
    canvas.addEventListener(
      "wheel",
      (ev) => {
        ev.preventDefault();
        const rect = canvas.getBoundingClientRect();
        const sx = ev.clientX - rect.left;
        const sy = ev.clientY - rect.top;
        const before = screenToWorld(sx, sy);
        const factor = ev.deltaY < 0 ? 1.15 : 0.87;
        const nextScale = Math.max(0.3, Math.min(3.2, state.cam.targetScale * factor));
        state.cam.userMoved = true;
        state.cam.targetScale = nextScale;
        const cx = rect.width / 2;
        const cy = rect.height / 2;
        state.cam.targetX = before.x - (sx - cx) / nextScale;
        state.cam.targetY = before.y - (sy - cy) / nextScale;
      },
      { passive: false }
    );
  }

  // =========================================================================
  // UI Rendering (HUD, Inspect Card, Drawers, Standby)
  // =========================================================================

  function applyEnvelope(envelope) {
    state.envelope = envelope;
    const view = envelope.state;

    // Update top-right source badge
    if (envelope.active_source.mode === "demo") {
      el.sourceLabel.textContent = "DEMO";
      el.syncDot.className = "sync-dot demo";
    } else if (envelope.active_source.mode === "profile") {
      const shortLabel = envelope.active_source.label.split(" ")[0] || "存档";
      el.sourceLabel.textContent = shortLabel;
      el.syncDot.className = state.wsConnected ? "sync-dot live" : "sync-dot connecting";
    } else {
      el.sourceLabel.textContent = "无存档";
      el.syncDot.className = "sync-dot offline";
    }

    if (view.status === "active") {
      const snap = view.snapshot;
      state.snapshot = snap;
      el.standbyOverlay.classList.add("hidden");
      el.planBar.classList.remove("hidden");

      // Atmospheric background matching dungeon area
      el.bgBackdrop.style.backgroundImage = `url("/assets/bg/${encodeURIComponent(snap.dungeon_id)}")`;

      // Refit map when switching dungeon/save
      const dungeonKey = `${snap.profile_label}|${snap.dungeon_id}|${snap.entrance_id}|${snap.map.width}x${snap.map.height}`;
      if (state.cam.lastDungeonKey !== dungeonKey) {
        state.cam.lastDungeonKey = dungeonKey;
        state.partyPos.initialized = false;
        clearSelection();
        clearAutoPlan();
        requestAnimationFrame(() => fitMapToView(true));
      } else {
        if (state.selectedAreaId) {
          // Keep inspect card & route fresh when save updates
          selectLocation(state.selectedAreaId, state.selectedTileIndex, false);
        }
        if (state.autoPlanMode) {
          // Dynamically recompute optimal route as the party moves through the dungeon!
          loadAutoPlan(state.autoPlanMode, false);
        }
      }

      renderTopHud(snap);
      renderAlerts(snap);
      renderTargetsPanel(snap);
      renderSuppliesPanel(snap);
      renderPartyPanel(snap, envelope);
    } else {
      state.snapshot = null;
      clearSelection();
      clearAutoPlan();
      el.planBar.classList.add("hidden");
      el.standbyOverlay.classList.remove("hidden");
      el.alertStrip.classList.add("hidden");
      el.bgBackdrop.style.backgroundImage = `url("/assets/bg/town")`;

      if (view.status === "in_town") {
        el.dungeonName.textContent = "哈姆雷特 · Hamlet";
        el.difficultyBadge.textContent = "城镇休整";
        el.questType.textContent = "静默监听中";
        el.roomProgress.textContent = view.profile_label;
        el.standbyTitle.textContent = "队伍正在城镇休整";
        el.standbySubtitle.textContent =
          "已在后台实时监听存档变化。整顿好补给并开启远征后，本页将瞬间切入全图透视。";
        el.standbyMeta.textContent = `监听存档: ${view.profile_label}`;
      } else if (view.status === "sync_error") {
        el.dungeonName.textContent = "存档同步异常";
        el.difficultyBadge.textContent = "重试中";
        el.standbyTitle.textContent = "存档解析遇到异常";
        el.standbySubtitle.textContent = view.message || "存档可能正在写入，稍后会自动重试。";
        el.standbyMeta.textContent = view.profile_label || "";
      } else {
        el.dungeonName.textContent = "暗黑地牢 · 地图透视";
        el.difficultyBadge.textContent = "待命";
        el.questType.textContent = "等待检测存档";
        el.roomProgress.textContent = "";
        el.standbyTitle.textContent = "暂未检测到远征存档";
        el.standbySubtitle.textContent = view.message;
        el.standbyMeta.textContent = "";
      }

      renderPartyPanel(null, envelope);
    }

    renderSourceModal(envelope);
  }

  function renderTopHud(snap) {
    el.dungeonName.textContent = snap.dungeon_name;
    el.difficultyBadge.textContent = `${snap.difficulty_name} · ${snap.length_name}`;
    el.battleBadge.classList.toggle("hidden", !snap.in_battle);
    el.questType.textContent = snap.quest_type_name;
    el.roomProgress.textContent = `已探房间 ${snap.stats.visited_rooms}/${snap.stats.total_rooms}`;

    // Dock badges
    const keyTargetCount =
      snap.stats.quest_objectives.length + snap.stats.secret_locations.length;
    updateBadge(el.badgeTargets, keyTargetCount);
    updateBadge(el.badgeSupplies, Object.keys(snap.supplies || {}).length);
    updateBadge(el.badgeParty, snap.party.length);
  }

  function updateBadge(node, count) {
    if (!node) return;
    if (count > 0) {
      node.textContent = String(count);
      node.classList.remove("hidden");
    } else {
      node.classList.add("hidden");
    }
  }

  function renderAlerts(snap) {
    if (!snap.alerts || snap.alerts.length === 0) {
      el.alertStrip.classList.add("hidden");
      el.alertStrip.innerHTML = "";
      return;
    }

    el.alertStrip.classList.remove("hidden");
    el.alertStrip.innerHTML = snap.alerts
      .map((a, idx) => {
        const prefix = a.severity === "critical" ? "⚠" : a.severity === "warning" ? "!" : "★";
        return `<button class="alert-chip ${a.severity}" type="button" data-alert-idx="${idx}"><span>${prefix}</span><span>${escapeHtml(a.message)}</span></button>`;
      })
      .join("");

    el.alertStrip.querySelectorAll(".alert-chip").forEach((btn) => {
      btn.addEventListener("click", () => {
        const alert = snap.alerts[Number(btn.dataset.alertIdx)];
        if (alert && alert.target_area) {
          selectLocation(alert.target_area, 0, true);
        }
      });
    });
  }

  function renderInspectCard() {
    const snap = state.snapshot;
    if (!snap || !state.selectedAreaId) {
      el.inspectCard.classList.add("hidden");
      return;
    }

    const area = snap.map.areas[state.selectedAreaId];
    if (!area) {
      el.inspectCard.classList.add("hidden");
      return;
    }

    const tile = area.tiles[state.selectedTileIndex] || area.tiles[0];
    el.inspectCard.classList.remove("hidden");

    // Icon thumbnail using original game asset
    if (area.kind === "room") {
      const spec = resolveRoomSprites(area, snap.dungeon_id);
      el.inspectIcon.innerHTML = `<img src="/assets/map/${spec.base}" alt="" />`;
    } else {
      const marker = tile ? resolveCorridorMarker(tile) : null;
      const tileKnow = (tile && tile.knowledge) || area.knowledge;
      const iconName = marker || (tileKnow === "visited" ? "hall_clear" : "hall_dim");
      el.inspectIcon.innerHTML = `<img src="/assets/map/${iconName}" alt="" />`;
    }

    el.inspectTitle.textContent = areaDisplayName(area);

    // Status pill (exact tile granularity for corridors)
    const partyVecIdx =
      snap.in_area === area.id ? resolvePartyTileVecIndex(snap, area) : -1;
    const isPartyHere =
      area.kind === "room"
        ? snap.in_area === area.id
        : snap.in_area === area.id && state.selectedTileIndex === partyVecIdx;
    if (isPartyHere) {
      el.inspectStatus.textContent = "队伍所在";
      el.inspectStatus.className = "status-tag party";
    } else if (area.is_secret) {
      el.inspectStatus.textContent = "隐藏房";
      el.inspectStatus.className = "status-tag secret";
    } else {
      const effKnow =
        area.kind === "corridor" && tile && tile.knowledge
          ? tile.knowledge
          : area.knowledge;
      el.inspectStatus.textContent = KNOWLEDGE_LABELS[effKnow] || effKnow;
      el.inspectStatus.className = `status-tag ${effKnow}`;
    }

    // Subtitle
    if (area.kind === "room") {
      el.inspectSub.textContent = tile ? contentLabel(tile.content) : "";
    } else {
      el.inspectSub.textContent = tile
        ? `第 ${state.selectedTileIndex + 1}/${area.tiles.length} 格 · ${contentLabel(tile.content)}`
        : "";
    }

    renderInspectRoute();

    // Body content
    const parts = [];

    // Corridor visual tile strip so player sees the full sequence of events in the hallway
    if (area.kind === "corridor" && area.tiles.length > 0) {
      const chips = area.tiles
        .map((t, idx) => {
          const marker = resolveCorridorMarker(t);
          const imgName = marker || (t.knowledge === "visited" ? "hall_clear" : "hall_dim");
          const sel = idx === state.selectedTileIndex ? "selected" : "";
          const isPartyTile = idx === partyVecIdx;
          const partyCls = isPartyTile ? "party" : "";
          const baseLabel = t.door_to && !marker
            ? `→${shortRoomId(t.door_to)}`
            : marker
              ? shortContentLabel(t)
              : `${idx + 1}`;
          const label = isPartyTile ? `⚑ ${baseLabel}` : baseLabel;
          return `<button class="tile-chip ${sel} ${partyCls}" type="button" data-tile-idx="${idx}"><img src="/assets/map/${imgName}" alt="" /><span>${escapeHtml(label)}</span></button>`;
        })
        .join("");
      parts.push(`<div class="corridor-strip">${chips}</div>`);
    }

    // Selected tile battle lineup (shown for both pure battles and battle+curio/treasure rooms)
    const isBattleTile = Boolean(tile && hasBattleContent(tile.content));
    if (isBattleTile) {
      parts.push(renderEncounterCardHtml(tile, area));
    }

    // Selected tile Curio or non-battle event card
    if (tile && tile.curio) {
      parts.push(renderCurioCardHtml(tile.curio));
    } else if (tile && tile.content === "obstacle") {
      const shovels = supplyStock("shovel");
      const shovelName = supplyLabel("shovel", "铁铲");
      parts.push(`
        <div class="curio-card">
          <div class="curio-supply-thumb"><img src="/assets/supply/shovel" alt="${escapeHtml(shovelName)}" /></div>
          <div class="curio-info">
            <div class="curio-name-row"><span class="curio-name">障碍物</span><span class="risk-badge caution">需${escapeHtml(shovelName)}</span></div>
            <div class="curio-tip">使用${escapeHtml(shovelName)}直接清理；徒手清理会承受巨额压力与生命损失。</div>
            <div class="supply-match-row">
              <span class="supply-match-pill ${shovels > 0 ? "have" : "missing"}">
                ${shovels > 0 ? `✓ 背包${escapeHtml(shovelName)} ×${shovels}` : `✗ 背包无${escapeHtml(shovelName)}！`}
              </span>
            </div>
          </div>
        </div>
      `);
    } else if (tile && tile.content === "hunger_check") {
      const food = supplyStock("food");
      const foodName = supplyLabel("food", "食物");
      parts.push(`
        <div class="curio-card">
          <div class="curio-supply-thumb"><img src="/assets/supply/food" alt="${escapeHtml(foodName)}" /></div>
          <div class="curio-info">
            <div class="curio-name-row"><span class="curio-name">饥饿检定</span><span class="risk-badge caution">需 4 份${escapeHtml(foodName)}</span></div>
            <div class="curio-tip">经过此格大概率触发全队进食，建议提前预留至少 4 份${escapeHtml(foodName)}。</div>
            <div class="supply-match-row">
              <span class="supply-match-pill ${food >= 4 ? "have" : "missing"}">
                ${food >= 4 ? `✓ 背包${escapeHtml(foodName)} ×${food}` : `✗ ${escapeHtml(foodName)}不足 (仅剩 ${food})`}
              </span>
            </div>
          </div>
        </div>
      `);
    } else if (tile && tile.content === "secret_entrance") {
      const keys = supplyStock("skeleton_key");
      const keyName = supplyLabel("skeleton_key", "万能钥匙");
      const secId = tile.door_to || "";
      parts.push(`
        <div class="curio-card risk-quest">
          <div class="curio-supply-thumb"><img src="/assets/supply/skeleton_key" alt="${escapeHtml(keyName)}" /></div>
          <div class="curio-info">
            <div class="curio-name-row"><span class="curio-name">隐藏房间入口</span><span class="risk-badge quest">★ 密门</span></div>
            <div class="curio-tip">走到此格时按 W / ↑ 键进入隐藏房间！内部宝箱务必使用${escapeHtml(keyName)}开启。</div>
            <div class="supply-match-row">
              <span class="supply-match-pill ${keys > 0 ? "have" : "missing"}">
                ${keys > 0 ? `✓ ${escapeHtml(keyName)} ×${keys}` : `✗ 缺少${escapeHtml(keyName)}`}
              </span>
              ${secId ? `<button class="dd-btn" style="height:26px;font-size:11.5px;padding:0 8px" type="button" data-jump-area="${escapeHtml(secId)}">查看隐藏房</button>` : ""}
            </div>
          </div>
        </div>
      `);
    } else if (tile && tile.content === "trap") {
      parts.push(`
        <div class="curio-card">
          <div class="curio-supply-thumb hand-only"><img src="/assets/map/marker_trap" alt="" style="width:24px;height:24px" /></div>
          <div class="curio-info">
            <div class="curio-name-row"><span class="curio-name">走廊陷阱</span><span class="risk-badge caution">可解除</span></div>
            <div class="curio-tip">可选择高拆陷阱抗性英雄上前拆除，成功还能恢复压力。</div>
          </div>
        </div>
      `);
    } else if (!isBattleTile) {
      parts.push(`<div class="empty-hint">此处当前无额外事件或奇物。</div>`);
    }

    el.inspectBody.innerHTML = parts.join("");

    // Wire corridor tile chips
    el.inspectBody.querySelectorAll(".tile-chip").forEach((btn) => {
      btn.addEventListener("click", () => {
        selectLocation(area.id, Number(btn.dataset.tileIdx), false);
      });
    });

    // Wire secret room jump button
    el.inspectBody.querySelectorAll("[data-jump-area]").forEach((btn) => {
      btn.addEventListener("click", () => {
        selectLocation(btn.dataset.jumpArea, 0, true);
      });
    });
  }

  function renderInspectRoute() {
    const route = state.activeRoute;
    const hasSteps =
      route &&
      (Array.isArray(route.tiles)
        ? route.tiles.length > 1
        : route.from_area !== route.to_area);
    if (!hasSteps) {
      el.inspectRoute.classList.add("hidden");
      return;
    }
    const shovels = supplyStock("shovel");
    const shovelClass = route.obstacles > shovels ? "danger" : "ok";
    const pills = [
      `<span class="route-label">最短路线</span>`,
      `<span class="route-pill">${route.rooms_crossed} 房 · ${route.corridor_tiles} 格</span>`,
    ];
    if (route.battles > 0) {
      pills.push(`<span class="route-pill danger">⚔ ${route.battles} 战</span>`);
    }
    if (route.obstacles > 0) {
      pills.push(`<span class="route-pill ${shovelClass}">⛏ ${route.obstacles} 障 (剩${shovels}铲)</span>`);
    }
    if (route.traps > 0) {
      pills.push(`<span class="route-pill">☠ ${route.traps} 陷阱</span>`);
    }
    if (route.hunger_checks > 0) {
      pills.push(`<span class="route-pill">🍖 ${route.hunger_checks} 饥饿</span>`);
    }
    if (route.battles === 0 && route.obstacles === 0 && route.traps === 0 && route.hunger_checks === 0) {
      pills.push(`<span class="route-pill ok">✓ 沿途安全</span>`);
    }
    el.inspectRoute.innerHTML = pills.join("");
    el.inspectRoute.classList.remove("hidden");
  }

  function renderEncounterCardHtml(tile, area) {
    const isBoss = tile.content === "boss_battle";
    const enc = tile.encounter;
    const iconName = isBoss
      ? "room_boss"
      : area && area.kind === "room"
        ? "room_battle"
        : "marker_battle";
    const typeLabel = encounterTypeLabel(enc, area, isBoss);
    const totalEnemies =
      enc && Array.isArray(enc.monster_ids) && enc.monster_ids.length > 0
        ? enc.monster_ids.length
        : enc && Array.isArray(enc.enemies)
          ? enc.enemies.reduce((sum, g) => sum + (g.count || 1), 0)
          : 0;

    let bodyHtml;
    if (enc && Array.isArray(enc.enemies) && enc.enemies.length > 0) {
      const chips = enc.enemies
        .map((g) => {
          const countHtml =
            g.count > 1 ? `<span class="enemy-count">×${g.count}</span>` : "";
          return `<span class="enemy-chip"><span class="enemy-name">${escapeHtml(g.name)}</span>${countHtml}</span>`;
        })
        .join("");
      bodyHtml = `<div class="enemy-chip-row">${chips}</div>`;
    } else {
      const noMash =
        state.envelope &&
        !state.envelope.mash_tables_loaded &&
        !(state.snapshot && state.snapshot.is_demo);
      const hint = noMash
        ? "未检测到本地游戏目录遭遇表，暂无法匹配敌方阵容（可用 --game-dir 指定游戏目录）。"
        : "暂未匹配到固定阵容，进入前请检查队伍站位与技能配置。";
      bodyHtml = `<div class="curio-tip">${escapeHtml(hint)}</div>`;
    }

    const countPill =
      totalEnemies > 0
        ? `<span class="encounter-count-pill">${totalEnemies} 敌</span>`
        : "";

    return `
      <div class="curio-card risk-danger encounter-card">
        <div class="curio-supply-thumb hand-only"><img src="/assets/map/${iconName}" alt="" style="width:28px;height:28px" /></div>
        <div class="curio-info">
          <div class="curio-name-row">
            <span class="curio-name">${isBoss ? "区域 Boss 战阵容" : "预计敌方阵容"}</span>
            <span class="risk-badge danger">${escapeHtml(typeLabel)}</span>
            ${countPill}
          </div>
          ${bodyHtml}
        </div>
      </div>
    `;
  }

  function renderCurioCardHtml(curio) {
    const rec = curio.recommended_supply;
    const alt = curio.alt_supply;
    const recStock = supplyStock(rec);
    const altStock = supplyStock(alt);

    const thumbHtml = rec
      ? `<div class="curio-supply-thumb"><img src="/assets/supply/${encodeURIComponent(rec)}" alt="${escapeHtml(curio.recommended_supply_name || rec)}" /></div>`
      : `<div class="curio-supply-thumb hand-only"><img src="/assets/map/marker_curio" alt="" style="width:24px;height:24px" /></div>`;

    const pills = [];
    if (rec) {
      const label = curio.recommended_supply_name || rec;
      pills.push(
        `<span class="supply-match-pill ${recStock > 0 ? "have" : "missing"}">${
          recStock > 0 ? `✓ 推荐 ${escapeHtml(label)} (剩×${recStock})` : `✗ 缺 ${escapeHtml(label)}`
        }</span>`
      );
    } else if (curio.risk === "safe") {
      pills.push(`<span class="supply-match-pill have">✓ 徒手安全</span>`);
    }
    if (alt) {
      const altLabel = curio.alt_supply_name || alt;
      pills.push(
        `<span class="supply-match-pill ${altStock > 0 ? "have" : "missing"}">${
          altStock > 0 ? `备选 ${escapeHtml(altLabel)} (剩×${altStock})` : `无备选 ${escapeHtml(altLabel)}`
        }</span>`
      );
    }

    const descHtml = curio.description
      ? `<div class="curio-desc">${escapeHtml(curio.description)}</div>`
      : "";

    return `
      <div class="curio-card risk-${curio.risk}">
        ${thumbHtml}
        <div class="curio-info">
          <div class="curio-name-row">
            <span class="curio-name">${escapeHtml(curio.name)}</span>
            <span class="risk-badge ${curio.risk}">${RISK_LABELS[curio.risk] || curio.risk}</span>
          </div>
          ${descHtml}
          <div class="curio-tip">${escapeHtml(curio.tip)}</div>
          <div class="supply-match-row">${pills.join("")}</div>
        </div>
      </div>
    `;
  }

  function shortContentLabel(tile) {
    if (tile.curio && tile.curio.is_quest) return "★任务";
    switch (tile.content) {
      case "battle":
        return "战斗";
      case "curio":
        return tile.curio ? tile.curio.name.slice(0, 3) : "奇物";
      case "trap":
        return "陷阱";
      case "obstacle":
        return "障碍";
      case "hunger_check":
        return "饥饿";
      case "secret_entrance":
        return "密门";
      default:
        return "空";
    }
  }

  function renderTargetsPanel(snap) {
    const groups = [
      {
        title: "★ 任务目标与 Boss",
        icon: "room_boss",
        items: snap.stats.quest_objectives,
      },
      {
        title: "✦ 隐藏房间与密门",
        icon: "marker_secret",
        items: snap.stats.secret_locations,
      },
      {
        title: "⚔ 敌方阵容透视",
        icon: "marker_battle",
        isBattleGroup: true,
        items: snap.stats.battles_list,
      },
      {
        title: "⚠ 高危奇物预警",
        icon: "marker_curio",
        items: snap.stats.danger_curios,
      },
      {
        title: "⛏ 障碍物 (需铲子)",
        icon: "marker_obstacle",
        items: snap.stats.obstacles_list,
      },
      {
        title: "🍖 饥饿检定",
        icon: "marker_hunger",
        items: snap.stats.hunger_list,
      },
      {
        title: "☠ 走廊陷阱",
        icon: "marker_trap",
        items: snap.stats.traps_list,
      },
    ];

    const sections = [
      `
        <div>
          <div class="section-heading">
            <span>✦ 最优路径自动规划</span>
            <span class="section-count">支持走廊中途折返</span>
          </div>
          <div class="drawer-plan-box">
            <button class="plan-mode-btn fastest ${state.autoPlanMode === "fastest_quest" ? "active" : ""}" type="button" data-plan-mode="fastest_quest">
              <span class="plan-mode-ico">⚡</span>
              <span>最快任务返回</span>
            </button>
            <button class="plan-mode-btn profit ${state.autoPlanMode === "safe_max_profit" ? "active" : ""}" type="button" data-plan-mode="safe_max_profit">
              <span class="plan-mode-ico">🛡</span>
              <span>避战最大利益</span>
            </button>
          </div>
        </div>
      `,
    ];
    for (const grp of groups) {
      if (!grp.items || grp.items.length === 0) continue;
      const rows = grp.items
        .map((item) => {
          const area = snap.map.areas[item.area_id];
          const tileIdx = findTileIndexByKey(area, item.tile_key);
          const tile = area && area.tiles ? area.tiles[tileIdx] : null;
          const icon =
            item.category === "quest"
              ? "marker_secret"
              : item.category === "boss"
                ? "room_boss"
                : item.category === "battle"
                  ? area && area.kind === "room"
                    ? "room_battle"
                    : "marker_battle"
                  : grp.icon;
          const cleanTitle = grp.isBattleGroup
            ? formatBattleTargetTitle(item, tile)
            : formatTargetTitle(item, area, tile);
          const cleanSub = grp.isBattleGroup
            ? formatBattleTargetSubtitle(area, tile, tileIdx)
            : formatTargetSubtitle(area, tileIdx);
          const titleClass = grp.isBattleGroup
            ? "target-row-title wrap-lineup"
            : "target-row-title";
          return `
            <button class="target-row" type="button" data-area="${escapeHtml(item.area_id)}" data-tile="${tileIdx}">
              <img src="/assets/map/${icon}" alt="" />
              <div class="target-row-main">
                <div class="${titleClass}">${escapeHtml(cleanTitle)}</div>
                <div class="target-row-sub">${escapeHtml(cleanSub)}</div>
              </div>
              <span class="target-row-arrow">定位 ›</span>
            </button>
          `;
        })
        .join("");

      sections.push(`
        <div>
          <div class="section-heading">
            <span>${grp.title}</span>
            <span class="section-count">${grp.items.length}</span>
          </div>
          <div class="target-list">${rows}</div>
        </div>
      `);
    }

    el.panelTargets.innerHTML = sections.join("");

    el.panelTargets.querySelectorAll("[data-plan-mode]").forEach((btn) => {
      btn.addEventListener("click", () => {
        closeDrawer();
        toggleAutoPlan(btn.dataset.planMode);
      });
    });

    wireJumpButtons(el.panelTargets);
  }

  function renderSuppliesPanel(snap) {
    const supplies = Object.values(snap.supplies || {});
    const supplyGrid = supplies.length
      ? `<div class="supply-grid">${supplies
          .map(
            (s) => `
          <div class="supply-slot">
            <div class="supply-slot-img-wrap">
              <img src="/assets/supply/${encodeURIComponent(s.id)}" alt="${escapeHtml(s.name_zh)}" />
              <span class="supply-qty">${s.amount}</span>
            </div>
            <div class="supply-name">${escapeHtml(s.name_zh)}</div>
          </div>`
          )
          .join("")}</div>`
      : `<div class="empty-hint">背包当前无可用补给品。</div>`;

    // Loot summary if any
    let lootSection = "";
    if (snap.extra_loot && snap.extra_loot.length > 0) {
      const lootCards = snap.extra_loot
        .map(
          (l) => `
          <div class="supply-slot">
            <div class="supply-slot-img-wrap">
              <img src="/assets/loot/${encodeURIComponent(l.item_type)}/${encodeURIComponent(l.id || l.item_type)}" alt="${escapeHtml(l.name_zh || l.id || l.item_type)}" />
              <span class="supply-qty">${l.amount}</span>
            </div>
            <div class="supply-name">${escapeHtml(l.name_zh || l.id || l.item_type)}</div>
          </div>`
        )
        .join("");
      lootSection = `
        <div>
          <div class="section-heading"><span>战利品</span><span class="section-count">${snap.extra_loot.length}</span></div>
          <div class="supply-grid">${lootCards}</div>
        </div>
      `;
    }

    // All curios on map with instant backpack supply match
    const curioEntries = [];
    for (const area of Object.values(snap.map.areas)) {
      area.tiles.forEach((tile, idx) => {
        if (tile.curio) {
          curioEntries.push({ area, tile, idx });
        }
      });
    }

    const curioRows = curioEntries.length
      ? curioEntries
          .map(({ area, tile, idx }) => {
            const c = tile.curio;
            const rec = c.recommended_supply;
            const stock = supplyStock(rec);
            const matchText = rec
              ? stock > 0
                ? `✓ ${c.recommended_supply_name || rec} ×${stock}`
                : `✗ 缺 ${c.recommended_supply_name || rec}`
              : c.risk === "safe"
                ? "✓ 徒手安全"
                : c.tip;
            const iconSrc = rec
              ? `/assets/supply/${encodeURIComponent(rec)}`
              : `/assets/map/marker_curio`;
            return `
              <button class="target-row" type="button" data-area="${escapeHtml(area.id)}" data-tile="${idx}">
                <img src="${iconSrc}" alt="" />
                <div class="target-row-main">
                  <div class="target-row-title">${escapeHtml(c.name)} · ${escapeHtml(areaDisplayName(area))}</div>
                  <div class="target-row-sub">${escapeHtml(matchText)}</div>
                </div>
                <span class="target-row-arrow">定位 ›</span>
              </button>
            `;
          })
          .join("")
      : `<div class="empty-hint">地图上暂无剩余奇物。</div>`;

    el.panelSupplies.innerHTML = `
      <div>
        <div class="section-heading"><span>当前背包补给</span><span class="section-count">${supplies.length} 种</span></div>
        ${supplyGrid}
      </div>
      ${lootSection}
      <div>
        <div class="section-heading"><span>全图奇物与补给对照</span><span class="section-count">${curioEntries.length}</span></div>
        <div class="target-list">${curioRows}</div>
      </div>
    `;

    wireJumpButtons(el.panelSupplies);
  }

  function renderPartyPanel(snap, envelope) {
    let partyHtml = "";
    if (snap && snap.party && snap.party.length > 0) {
      const heroCards = snap.party
        .map((h) => {
          const hp = h.hp != null ? Math.round(h.hp) : null;
          const stress = h.stress != null ? Math.round(h.stress) : 0;
          const stressPct = Math.max(0, Math.min(100, (stress / 200) * 100));
          const hpPct = hp != null ? Math.max(8, Math.min(100, (hp / 60) * 100)) : 100;
          return `
            <div class="hero-card">
              <img class="hero-portrait" src="/assets/hero/${encodeURIComponent(h.class_id)}/${h.colour_variation ?? 0}" alt="${escapeHtml(h.class_zh)}" />
              <div class="hero-info">
                <div class="hero-name-row">
                  <span class="hero-name">${escapeHtml(h.name)}</span>
                  <span class="hero-class">${escapeHtml(h.class_zh)}</span>
                </div>
                <div class="hero-bars">
                  <div class="stat-bar-row">
                    <span class="stat-bar-label">生命</span>
                    <div class="stat-bar-track"><div class="stat-bar-fill hp" style="width:${hpPct}%"></div></div>
                    <span class="stat-bar-val">${hp != null ? hp : "--"}</span>
                  </div>
                  <div class="stat-bar-row">
                    <span class="stat-bar-label">压力</span>
                    <div class="stat-bar-track">
                      <div class="stat-bar-fill stress ${stress >= 100 ? "high" : ""}" style="width:${stressPct}%"></div>
                      <div class="stat-bar-midline" title="折磨阈值 100"></div>
                    </div>
                    <span class="stat-bar-val">${stress}/200</span>
                  </div>
                </div>
              </div>
            </div>
          `;
        })
        .join("");
      partyHtml = `
        <div>
          <div class="section-heading"><span>远征小队</span><span class="section-count">${snap.party.length} 名英雄</span></div>
          <div class="party-list">${heroCards}</div>
        </div>
      `;
    }

    const assetStatus = envelope.assets_original
      ? envelope.localization_official && envelope.mash_tables_loaded
        ? "✓ 原版素材 · 官方汉化 · 遭遇表"
        : envelope.localization_official
          ? "✓ 原版素材 + 官方简中词库"
          : "✓ 原版素材 · 内置词典回退"
      : "ℹ 内置矢量素材与词典回退";

    const profileRows = buildSourceListHtml(envelope);

    el.panelParty.innerHTML = `
      ${partyHtml}
      <div>
        <div class="section-heading"><span>存档源与模式</span><span class="section-count">${escapeHtml(assetStatus)}</span></div>
        <div class="target-list">${profileRows}</div>
      </div>
    `;

    wireSourceButtons(el.panelParty);
  }

  function buildSourceListHtml(envelope) {
    const items = [];
    const active = envelope.active_source;

    for (const p of envelope.profiles || []) {
      const isAct = active.mode === "profile" && active.dir === p.dir;
      const badge = p.in_expedition ? "远征进行中" : "城镇休整";
      items.push(`
        <button class="source-item ${isAct ? "active" : ""}" type="button" data-switch-mode="profile" data-dir="${escapeHtml(p.dir)}">
          <div>
            <div class="source-item-title">${escapeHtml(p.label)}</div>
            <div class="source-item-sub">${badge} · ${escapeHtml(p.dir)}</div>
          </div>
          <span class="status-tag ${p.in_expedition ? "visited" : ""}">${isAct ? "当前" : badge}</span>
        </button>
      `);
    }

    const demoActive = active.mode === "demo";
    items.push(`
      <button class="source-item ${demoActive ? "active" : ""}" type="button" data-switch-mode="demo">
        <div>
          <div class="source-item-title">DEMO · 内置演示远征</div>
          <div class="source-item-sub">遗迹 Lv.3 中型收集任务（含隐藏房、蹒跚者祭坛与完整 4 人小队）</div>
        </div>
        <span class="status-tag ${demoActive ? "visited" : ""}">${demoActive ? "当前" : "体验"}</span>
      </button>
    `);

    return items.join("");
  }

  function renderSourceModal(envelope) {
    el.sourceList.innerHTML = buildSourceListHtml(envelope);
    wireSourceButtons(el.sourceList);
  }

  function wireSourceButtons(container) {
    container.querySelectorAll("[data-switch-mode]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const mode = btn.dataset.switchMode;
        const body =
          mode === "demo"
            ? { mode: "demo" }
            : { mode: "profile", dir: btn.dataset.dir };
        await switchSource(body);
        el.sourceModal.classList.add("hidden");
        closeDrawer();
      });
    });
  }

  function wireJumpButtons(container) {
    container.querySelectorAll(".target-row[data-area]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const areaId = btn.dataset.area;
        const tileIdx = Number(btn.dataset.tile || 0);
        closeDrawer();
        selectLocation(areaId, tileIdx, true);
      });
    });
  }

  function formatBattleTargetTitle(item, tile) {
    if (tile && tile.encounter && tile.encounter.summary) {
      return tile.encounter.summary;
    }
    return item.category === "boss" ? "区域 Boss 战" : "敌方遭遇战";
  }

  function formatBattleTargetSubtitle(area, tile, tileIdx) {
    if (!area) return "";
    const loc =
      area.kind === "corridor"
        ? `${areaDisplayName(area)} · 第 ${tileIdx + 1}/${area.tiles.length} 格`
        : areaDisplayName(area);
    const parts = [loc];
    if (tile && tile.content && tile.content !== "battle") {
      parts.push(contentLabel(tile.content));
    }
    const knowledge = (tile && tile.knowledge) || area.knowledge;
    if (knowledge && KNOWLEDGE_LABELS[knowledge]) {
      parts.push(KNOWLEDGE_LABELS[knowledge]);
    }
    return parts.join(" · ");
  }

  function formatTargetTitle(item, area, tile) {
    if (tile && tile.curio) {
      return tile.curio.name;
    }
    switch (item.category) {
      case "boss":
        return tile && tile.encounter && tile.encounter.summary
          ? `Boss · ${tile.encounter.summary}`
          : "区域 Boss 战";
      case "battle":
        return formatBattleTargetTitle(item, tile);
      case "quest":
        return "任务目标房间";
      case "secret":
        return area && area.is_secret ? "隐藏宝箱 (务必使用万能钥匙)" : "隐藏房间密门入口";
      case "obstacle":
        return "走廊障碍物 (需要铲子)";
      case "hunger":
        return "饥饿检定 (需 4 份食物)";
      case "trap":
        return "走廊陷阱";
      case "danger_curio":
        return "高危奇物";
      default:
        return item.summary;
    }
  }

  function formatTargetSubtitle(area, tileIdx) {
    if (!area) return "";
    if (area.kind === "corridor") {
      return `${areaDisplayName(area)} · 第 ${tileIdx + 1}/${area.tiles.length} 格`;
    }
    return areaDisplayName(area);
  }

  function findTileIndexByKey(area, key) {
    if (!area || !key) return 0;
    const idx = area.tiles.findIndex((t) => t.key === key);
    return idx >= 0 ? idx : 0;
  }

  // =========================================================================
  // Drawer & Controls Wiring
  // =========================================================================

  function openDrawer(panelName) {
    state.activePanel = panelName;
    state.drawerOpen = true;
    syncDrawerPanels();
    el.sideDrawer.classList.add("open");
    el.drawerBackdrop.classList.remove("hidden");
  }

  function closeDrawer() {
    state.drawerOpen = false;
    el.sideDrawer.classList.remove("open");
    el.drawerBackdrop.classList.add("hidden");
    document.querySelectorAll(".dock-btn").forEach((b) => b.classList.remove("active"));
  }

  function syncDrawerPanels() {
    const p = state.activePanel;
    document.querySelectorAll(".drawer-tab").forEach((t) => {
      t.classList.toggle("active", t.dataset.panel === p);
    });
    document.querySelectorAll(".dock-btn").forEach((b) => {
      b.classList.toggle("active", state.drawerOpen && b.dataset.panel === p);
    });
    el.panelTargets.classList.toggle("active", p === "targets");
    el.panelSupplies.classList.toggle("active", p === "supplies");
    el.panelParty.classList.toggle("active", p === "party");
  }

  function setupUiControls() {
    document.querySelectorAll(".dock-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const panel = btn.dataset.panel;
        if (state.drawerOpen && state.activePanel === panel) {
          closeDrawer();
        } else {
          openDrawer(panel);
        }
      });
    });

    document.querySelectorAll(".drawer-tab").forEach((tab) => {
      tab.addEventListener("click", () => {
        state.activePanel = tab.dataset.panel;
        syncDrawerPanels();
      });
    });

    el.drawerClose.addEventListener("click", closeDrawer);
    el.drawerBackdrop.addEventListener("click", closeDrawer);
    el.inspectClose.addEventListener("click", clearSelection);

    el.btnPlanFastest.addEventListener("click", () => toggleAutoPlan("fastest_quest"));
    el.btnPlanProfit.addEventListener("click", () => toggleAutoPlan("safe_max_profit"));
    el.planClose.addEventListener("click", clearAutoPlan);
    el.planToggleSteps.addEventListener("click", () => {
      state.planExpanded = !state.planExpanded;
      renderAutoPlanCard();
    });

    el.btnCenterParty.addEventListener("click", () => {
      const p = getPartyWorldPos(state.snapshot);
      if (p) focusWorldPoint(p.x, p.y, 1.35);
    });

    el.btnFitMap.addEventListener("click", () => fitMapToView(false));

    el.btnZoomIn.addEventListener("click", () => {
      state.cam.userMoved = true;
      state.cam.targetScale = Math.min(3.2, state.cam.targetScale * 1.28);
    });

    el.btnZoomOut.addEventListener("click", () => {
      state.cam.userMoved = true;
      state.cam.targetScale = Math.max(0.28, state.cam.targetScale * 0.78);
    });

    el.btnLegend.addEventListener("click", () => {
      el.legendModal.classList.remove("hidden");
    });
    el.legendClose.addEventListener("click", () => {
      el.legendModal.classList.add("hidden");
    });
    el.legendModal.addEventListener("click", (ev) => {
      if (ev.target === el.legendModal) el.legendModal.classList.add("hidden");
    });

    el.sourceBtn.addEventListener("click", () => {
      el.sourceModal.classList.remove("hidden");
    });
    el.sourceClose.addEventListener("click", () => {
      el.sourceModal.classList.add("hidden");
    });
    el.sourceModal.addEventListener("click", (ev) => {
      if (ev.target === el.sourceModal) el.sourceModal.classList.add("hidden");
    });

    el.standbyDemoBtn.addEventListener("click", () => switchSource({ mode: "demo" }));
    el.standbyRefreshBtn.addEventListener("click", () => switchSource({ mode: "refresh" }));

    const onViewportResize = () => {
      resizeCanvas();
      if (state.snapshot && !state.cam.userMoved) {
        fitMapToView(true);
      }
    };
    window.addEventListener("resize", onViewportResize);
    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver(onViewportResize);
      ro.observe(el.canvas);
      if (el.topHud) ro.observe(el.topHud);
    }
  }

  // =========================================================================
  // Live WebSocket Sync + Initial HTTP Fetch
  // =========================================================================

  async function switchSource(payload) {
    try {
      const res = await fetch("/api/source", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      if (res.ok) {
        const envelope = await res.json();
        applyEnvelope(envelope);
      }
    } catch {
      // Handled by WS reconnect
    }
  }

  async function fetchInitialState() {
    try {
      const res = await fetch("/api/state", { cache: "no-store" });
      if (res.ok) {
        const envelope = await res.json();
        applyEnvelope(envelope);
      }
    } catch {
      // WebSocket loop will retry
    }
  }

  function connectWebSocket() {
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    const wsUrl = `${proto}//${location.host}/ws`;
    let ws;
    try {
      ws = new WebSocket(wsUrl);
    } catch {
      setTimeout(connectWebSocket, 2000);
      return;
    }

    ws.addEventListener("open", () => {
      state.wsConnected = true;
      if (state.envelope && state.envelope.active_source.mode === "profile") {
        el.syncDot.className = "sync-dot live";
      }
    });

    ws.addEventListener("message", (ev) => {
      try {
        const envelope = JSON.parse(ev.data);
        applyEnvelope(envelope);
      } catch {
        // Ignore malformed messages
      }
    });

    ws.addEventListener("close", () => {
      state.wsConnected = false;
      el.syncDot.className = "sync-dot connecting";
      setTimeout(connectWebSocket, 1800);
    });

    ws.addEventListener("error", () => {
      ws.close();
    });
  }

  // =========================================================================
  // Bootstrap
  // =========================================================================

  preloadSprites();
  setupCanvasGestures();
  setupUiControls();
  fetchInitialState();
  connectWebSocket();
  requestAnimationFrame(renderFrame);
})();
