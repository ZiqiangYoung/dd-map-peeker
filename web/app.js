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
      followLocked: false,
      followOffsetX: 0,
      followOffsetY: 0,
      followOffsetInitialized: false,
    },
    followParty: false,

    // Smooth party indicator animation
    partyPos: {
      x: 0,
      y: 0,
      initialized: false,
    },

    // Selection & point-to-point route
    selectedAreaId: null,
    selectedTileIndex: 0,
    activeRoute: null,

    // Optimal auto-planning route
    autoPlanMode: null, // "fastest_quest" | "safe_max_profit" | "bounty_raid" | null
    autoPlan: null,
    autoPlanVersion: null,
    planExpanded: false,
    planMinimized: false,
    planMenuOpen: false,
    planFetchSeq: 0,

    // Active drawer panel on mobile / desktop
    activePanel: "targets",
    drawerOpen: false,

    // Multi-touch & pointer tracking
    pointers: new Map(),
    dragStart: null,
    dragMoved: false,
    hadMultiTouch: false,
    pinchStartDist: 1,
    pinchStartScale: 1,
    pinchAnchorWorld: { x: 0, y: 0 },
    lastTapTime: 0,
    lastTapX: 0,
    lastTapY: 0,

    // Power-aware frame scheduler
    needsImmediateDraw: true,
    lastDrawMs: 0,
  };

  // =========================================================================
  // DOM References
  // =========================================================================

  const el = {
    bgBackdrop: document.getElementById("bgBackdrop"),
    mapStage: document.getElementById("mapStage"),
    canvas: document.getElementById("mapCanvas"),
    topHud: document.getElementById("topHud"),
    dungeonName: document.getElementById("dungeonName"),
    difficultyBadge: document.getElementById("difficultyBadge"),
    battleBadge: document.getElementById("battleBadge"),
    questType: document.getElementById("questType"),
    roomProgress: document.getElementById("roomProgress"),
    hungerBufferSep: document.getElementById("hungerBufferSep"),
    hungerBufferStatus: document.getElementById("hungerBufferStatus"),
    hungerBufferTip: document.getElementById("hungerBufferTip"),
    sourceBtn: document.getElementById("sourceBtn"),
    syncDot: document.getElementById("syncDot"),
    sourceLabel: document.getElementById("sourceLabel"),
    alertStripWrap: document.getElementById("alertStripWrap"),
    alertStrip: document.getElementById("alertStrip"),

    mapControls: document.getElementById("mapControls"),
    btnCenterParty: document.getElementById("btnCenterParty"),
    btnFitMap: document.getElementById("btnFitMap"),
    btnZoomIn: document.getElementById("btnZoomIn"),
    btnZoomOut: document.getElementById("btnZoomOut"),
    btnLegend: document.getElementById("btnLegend"),

    planWidget: document.getElementById("planWidget"),
    planLauncherBtn: document.getElementById("planLauncherBtn"),
    planLauncherLabel: document.getElementById("planLauncherLabel"),
    planMenuBackdrop: document.getElementById("planMenuBackdrop"),
    planMenu: document.getElementById("planMenu"),
    planMenuClose: document.getElementById("planMenuClose"),
    planMenuFooter: document.getElementById("planMenuFooter"),
    planMenuDisable: document.getElementById("planMenuDisable"),

    standbyOverlay: document.getElementById("standbyOverlay"),
    standbyTitle: document.getElementById("standbyTitle"),
    standbySubtitle: document.getElementById("standbySubtitle"),
    standbyMeta: document.getElementById("standbyMeta"),
    standbyDemoBtn: document.getElementById("standbyDemoBtn"),
    standbyRefreshBtn: document.getElementById("standbyRefreshBtn"),

    inspectCard: document.getElementById("inspectCard"),
    inspectDragHandle: document.getElementById("inspectDragHandle"),
    inspectHeader: document.getElementById("inspectHeader"),
    inspectIcon: document.getElementById("inspectIcon"),
    inspectTitle: document.getElementById("inspectTitle"),
    inspectStatus: document.getElementById("inspectStatus"),
    inspectSub: document.getElementById("inspectSub"),
    inspectBackToPlan: document.getElementById("inspectBackToPlan"),
    inspectRoute: document.getElementById("inspectRoute"),
    inspectBody: document.getElementById("inspectBody"),
    inspectClose: document.getElementById("inspectClose"),

    planCard: document.getElementById("planCard"),
    planDragHandle: document.getElementById("planDragHandle"),
    planHeader: document.getElementById("planHeader"),
    planStrategyTrigger: document.getElementById("planStrategyTrigger"),
    planStrategyIcon: document.getElementById("planStrategyIcon"),
    planStrategyName: document.getElementById("planStrategyName"),
    planMinSummary: document.getElementById("planMinSummary"),
    planMetrics: document.getElementById("planMetrics"),
    planSupplies: document.getElementById("planSupplies"),
    planBody: document.getElementById("planBody"),
    planToggleSteps: document.getElementById("planToggleSteps"),
    planMinimize: document.getElementById("planMinimize"),
    planClose: document.getElementById("planClose"),

    bottomDock: document.getElementById("bottomDock"),
    badgeTargets: document.getElementById("badgeTargets"),
    badgeSupplies: document.getElementById("badgeSupplies"),
    badgeParty: document.getElementById("badgeParty"),

    drawerBackdrop: document.getElementById("drawerBackdrop"),
    sideDrawer: document.getElementById("sideDrawer"),
    drawerDragZone: document.getElementById("drawerDragZone"),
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

  // Alpha-enabled 2D context so the atmospheric dungeon artwork in #bgBackdrop shines through
  const ctx = el.canvas.getContext("2d", { alpha: true });

  function wakeRenderer() {
    state.needsImmediateDraw = true;
  }

  function setupFollowParty() {
    const button = document.getElementById("btnFollowParty");
    const status = document.getElementById("followPartyStatus");
    const key = "dd_map_peeker_follow_party_v1";
    let messageTimer;

    function showStatus(message) {
      clearTimeout(messageTimer);
      status.textContent = message;
      if (message) {
        messageTimer = setTimeout(() => { status.textContent = ""; }, 2200);
      }
    }

    function setFollowParty(enabled, { persist = true, silent = false, message } = {}) {
      const next = Boolean(enabled);
      const changed = state.followParty !== next;
      state.followParty = next;
      state.cam.followLocked = false;
      button.setAttribute("aria-pressed", String(next));
      button.classList.toggle("active", next);
      if (persist) {
        try {
          localStorage.setItem(key, next ? "1" : "0");
        } catch {
          // Keep the in-memory preference.
        }
      }
      if (silent) {
        if (changed) showStatus("");
      } else if (changed || message !== undefined) {
        showStatus(message ?? (next ? "视角追随已开启" : "视角追随已关闭"));
      }
      if (next || changed) {
        wakeRenderer();
      }
    }

    let preferred = false;
    try {
      preferred = localStorage.getItem(key) === "1";
    } catch {
      // The toggle still works for this session without storage.
    }
    setFollowParty(preferred, { persist: false, silent: true });

    button.addEventListener("click", () => {
      setFollowParty(!state.followParty);
    });

    return setFollowParty;
  }

  function setupKeepAwake() {
    const button = document.getElementById("btnKeepAwake");
    const status = document.getElementById("keepAwakeStatus");
    const key = "dd_map_peeker_keep_awake_v1";
    let preferred = false;
    try {
      preferred = localStorage.getItem(key) === "1";
    } catch {
      // The toggle still works for this session without storage.
    }
    button.setAttribute("aria-pressed", String(preferred));

    let noSleep;
    let messageTimer;
    let starting = false;
    const shouldPlay = () => preferred && state.snapshot && !document.hidden;

    function showStatus(message, sticky = false) {
      clearTimeout(messageTimer);
      status.textContent = message;
      if (message && !sticky) {
        messageTimer = setTimeout(() => { status.textContent = ""; }, 2200);
      }
    }

    function setPreference(value) {
      preferred = value;
      button.setAttribute("aria-pressed", String(value));
      try {
        localStorage.setItem(key, value ? "1" : "0");
      } catch {
        // Keep the in-memory preference.
      }
    }

    function pause() {
      noSleep?.disable();
      button.classList.remove("active");
      showStatus("");
    }

    function onInterrupted() {
      if (!shouldPlay() || !noSleep.noSleepVideo.paused) return;
      button.classList.remove("active");
      showStatus("常亮已暂停，轻点地图恢复", true);
    }

    async function sync() {
      if (!shouldPlay()) {
        pause();
        return;
      }
      if (starting || button.classList.contains("active")) return;
      starting = true;
      try {
        if (!noSleep) {
          noSleep = new window.NoSleep();
          noSleep.noSleepVideo?.addEventListener("pause", onInterrupted);
        }
        // Call play synchronously within the tap when Chrome requires a gesture.
        await noSleep.enable();
        if (!shouldPlay()) {
          pause();
          return;
        }
        button.classList.add("active");
        showStatus("远征常亮已开启");
      } catch (err) {
        if (!shouldPlay()) return;
        if (err.name === "NotAllowedError" || err.name === "AbortError") {
          showStatus("轻点地图恢复常亮", true);
        } else {
          setPreference(false);
          showStatus("常亮开启失败，请重试");
        }
      } finally {
        starting = false;
      }
    }

    button.addEventListener("click", () => {
      setPreference(!preferred);
      sync();
      if (!preferred) showStatus("远征常亮已关闭");
      else if (!state.snapshot) showStatus("进入远征后自动常亮");
    });
    el.canvas.addEventListener("pointerup", () => {
      if (shouldPlay()) sync();
    });
    document.addEventListener("visibilitychange", sync);
    return sync;
  }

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
        wakeRenderer();
      };
      img.src = `/assets/map/${name}`;
    }
  }

  // =========================================================================
  // Helpers & Grid Coordinates
  // =========================================================================

  function escapeHtml(str) {
    return String(str ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function gridToWorld(mx, my) {
    return {
      x: mx * TILE_SIZE,
      y: my * TILE_SIZE,
    };
  }

  function tileWorldCenter(tile) {
    return gridToWorld(tile.mx, tile.my);
  }

  function worldToScreen(wx, wy) {
    const rect = el.canvas.getBoundingClientRect();
    return {
      x: (wx - state.cam.x) * state.cam.scale + rect.width / 2,
      y: (wy - state.cam.y) * state.cam.scale + rect.height / 2,
    };
  }

  function areaDisplayName(area) {
    if (!area) return "";
    if (area.is_secret) return "隐藏房间";
    if (area.kind === "room") {
      const badge = shortRoomId(area.id);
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
    if (id.startsWith("sec")) return "★";
    return id.length >= 4 ? id[3].toUpperCase() : id.toUpperCase();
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

  function isBossTile(tile) {
    return Boolean(
      tile &&
        hasBattleContent(tile.content) &&
        (tile.is_boss || tile.content === "boss_battle" || tile.encounter?.mash_type === "boss")
    );
  }

  function encounterTypeLabel(encounter, area, isBoss) {
    if (isBoss) return "Boss 战";
    if (encounter && encounter.mash_type === "named") return "固定战";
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

    const isBoss = isBossTile(tile);
    if (!isBoss && area.is_entrance) {
      return { base: "room_entrance", inset: null };
    }
    if (!isBoss && (area.is_secret || tile.content === "secret_treasure")) {
      return { base: "room_treasure", inset: null, secretBadge: true };
    }
    const battleBase = isBoss
      ? dungeonId === "courtyard" ? "cc_boss" : "room_boss"
      : "room_battle";
    switch (tile.content) {
      case "boss_battle":
      case "battle":
        return { base: battleBase, inset: null };
      case "battle_and_treasure":
        return { base: battleBase, inset: "room_treasure" };
      case "battle_and_curio":
        return {
          base: battleBase,
          inset:
            tile.curio && TREASURE_CURIO_IDS.has(tile.curio.id)
              ? "room_treasure"
              : "room_curio",
        };
      case "battle_and_quest_curio":
        return { base: battleBase, inset: "room_curio", questBadge: true };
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
    if (isBossTile(tile) || tile.content === "battle") return "marker_battle";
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

  function isBufferedHungerTile(tile) {
    return tile?.content === "hunger_check" && tile.hunger_risk?.status === "buffered";
  }

  function resolveCorridorSemanticStroke(tile) {
    if (tile.curio && tile.curio.is_quest) return "rgba(255, 222, 102, 0.92)";
    if (tile.curio && tile.curio.risk === "danger") return "rgba(255, 62, 44, 0.94)";
    if (isBossTile(tile) || tile.content === "battle") return "rgba(238, 66, 48, 0.84)";
    switch (tile.content) {
      case "secret_entrance":
        return "rgba(248, 206, 84, 0.94)";
      case "obstacle":
        return "rgba(102, 186, 248, 0.88)";
      case "trap":
        return "rgba(186, 132, 248, 0.84)";
      case "hunger_check":
        return isBufferedHungerTile(tile)
          ? "rgba(164, 178, 136, 0.58)"
          : "rgba(176, 216, 82, 0.84)";
      case "curio":
        return "rgba(92, 214, 198, 0.72)";
      default:
        return tile.curio ? "rgba(92, 214, 198, 0.72)" : null;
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
  // Dynamic Layout Occlusion & Camera Framing
  // =========================================================================

  function syncBottomSheetVisibility() {
    const hasSnap = Boolean(state.snapshot);
    const showInspect = Boolean(hasSnap && state.selectedAreaId);
    const showPlanCard = Boolean(hasSnap && state.autoPlan && !showInspect);
    const showMenu = Boolean(hasSnap && state.planMenuOpen && !showInspect);

    el.inspectCard.classList.toggle("hidden", !showInspect);
    el.planCard.classList.toggle("hidden", !showPlanCard);
    el.planWidget.classList.toggle("hidden", !hasSnap);
    el.planWidget.classList.toggle("suppressed", showInspect || showPlanCard || showMenu);
    el.planMenu.classList.toggle("hidden", !showMenu);
    el.planMenuBackdrop.classList.toggle("hidden", !showMenu);
    el.planLauncherBtn.setAttribute("aria-expanded", String(showMenu));
    el.planStrategyTrigger.setAttribute("aria-expanded", String(showMenu));
    el.inspectBackToPlan.classList.toggle("hidden", !(showInspect && state.autoPlan));

    syncFloatingControlsAndInsets();
    wakeRenderer();
  }

  function measureBottomOcclusionPx() {
    const stageRect = el.mapStage.getBoundingClientRect();
    if (stageRect.height <= 0) return 124;

    const isDesktop = window.innerWidth >= 920;
    if (isDesktop) return 28;

    let minTop = stageRect.height;
    const candidates = [el.bottomDock, el.inspectCard, el.planMenu, el.planCard];
    if (
      !el.planWidget.classList.contains("hidden") &&
      !el.planWidget.classList.contains("suppressed")
    ) {
      // Only count the compact left-aligned launcher pill if the screen is ultra-narrow
      // enough for it to horizontally collide with the right-edge map control rail.
      const wr = el.planWidget.getBoundingClientRect();
      if (wr.right + 8 > stageRect.right - 56) {
        candidates.push(el.planWidget);
      }
    }

    // All sheets are positioned relative to the stage. Ignore their slide-in transforms.
    for (const node of candidates) {
      if (node && node.offsetHeight) minTop = Math.min(minTop, node.offsetTop);
    }

    return Math.max(72, Math.round(stageRect.height - minTop));
  }

  function syncFloatingControlsAndInsets() {
    if (!el.mapStage || !el.mapControls) return;
    const isDesktop = window.innerWidth >= 920;
    if (isDesktop) {
      el.mapControls.style.bottom = "";
      return;
    }

    const stageRect = el.mapStage.getBoundingClientRect();
    const topHudH = el.topHud ? el.topHud.offsetHeight : 82;
    const desiredBottom = measureBottomOcclusionPx() + 10;
    const availableHeight = stageRect.height - topHudH - 8;

    // Wrap the controls above the detail sheet when they share its width.
    el.mapControls.style.setProperty("--space-above-sheet", `${availableHeight - desiredBottom}px`);
    const controlsH = el.mapControls.offsetHeight || 190;
    const maxBottom = Math.max(82, availableHeight - controlsH);
    const finalBottom = Math.min(desiredBottom, maxBottom);
    el.mapControls.style.bottom = `${Math.round(finalBottom)}px`;
  }

  function clipViewport(rect, obstacle) {
    if (
      obstacle.right <= rect.left || obstacle.left >= rect.right ||
      obstacle.bottom <= rect.top || obstacle.top >= rect.bottom
    ) return [rect];

    // Keep overlapping alternatives: a tall card can leave more room beside it
    // than above it. Don't pick a winner until every overlay has been applied.
    const parts = [];
    if (obstacle.top > rect.top) parts.push({ ...rect, bottom: obstacle.top });
    if (obstacle.bottom < rect.bottom) parts.push({ ...rect, top: obstacle.bottom });
    if (obstacle.left > rect.left) parts.push({ ...rect, right: obstacle.left });
    if (obstacle.right < rect.right) parts.push({ ...rect, left: obstacle.right });
    return parts;
  }

  function getVisibleViewportRect({ forFit = false } = {}) {
    const { width: viewW, height: viewH } = el.canvas.getBoundingClientRect();
    const mobile = window.innerWidth < 920;
    // The HUD includes the alert strip. The desktop drawer already shrinks the stage.
    const top = Math.min(viewH, el.topHud.offsetTop + el.topHud.offsetHeight);
    const bottom = mobile && el.bottomDock.offsetHeight
      ? Math.max(top, Math.min(viewH, el.bottomDock.offsetTop))
      : viewH;
    let candidates = [{ left: 0, top, right: viewW, bottom }];
    const overlays = [el.inspectCard, el.planCard, el.planMenu];
    if (mobile && state.drawerOpen) overlays.push(el.sideDrawer);
    // A single column only needs to be kept clear when fitting the full bounds.
    if (forFit || (mobile && el.mapControls.offsetWidth > 60)) overlays.push(el.mapControls);

    for (const node of overlays) {
      const { offsetLeft: left, offsetWidth: width, offsetHeight: height } = node;
      if (!width || !height) continue;
      // Layout offsets ignore slide-in transforms. The fixed mobile drawer and
      // stage share an origin. Use the rail's final bottom during its transition.
      const y = node === el.mapControls && mobile && node.style.bottom
        ? viewH - parseFloat(node.style.bottom) - height
        : node.offsetTop;
      const obstacle = { left, top: y, right: left + width, bottom: y + height };
      candidates = candidates.flatMap((rect) => clipViewport(rect, obstacle));
    }

    // Prefer a usable rectangle, falling back to the largest sliver on tiny screens.
    let best = { left: 0, top, right: viewW, bottom: top };
    let bestArea = 0;
    let bestUsable = false;
    for (const rect of candidates) {
      const width = rect.right - rect.left;
      const height = rect.bottom - rect.top;
      const usable = width >= 120 && height >= 96;
      const area = width * height;
      if ((usable && !bestUsable) || (usable === bestUsable && area > bestArea)) {
        best = rect;
        bestArea = area;
        bestUsable = usable;
      }
    }
    return {
      ...best,
      width: best.right - best.left,
      height: best.bottom - best.top,
      centerX: (best.left + best.right) / 2,
      centerY: (best.top + best.bottom) / 2,
      viewW,
      viewH,
    };
  }

  function setCameraTarget(wx, wy, scale, viewport) {
    state.cam.targetScale = scale;
    state.cam.targetX = wx + (viewport.viewW / 2 - viewport.centerX) / scale;
    state.cam.targetY = wy + (viewport.viewH / 2 - viewport.centerY) / scale;
  }

  function getFollowTargetOffset() {
    const viewport = getVisibleViewportRect();
    if (viewport.width > 0 && viewport.height > 0) {
      return {
        x: viewport.centerX - viewport.viewW / 2,
        y: viewport.centerY - viewport.viewH / 2,
        valid: true,
      };
    }
    return {
      x: state.cam.followOffsetX,
      y: state.cam.followOffsetY,
      valid: false,
    };
  }

  function resolveFollowEntryScale() {
    if (!state.cam.initialized) return 1.15;
    return Math.max(0.6, Math.min(2.4, state.cam.targetScale));
  }

  function alignFollowOffsetImmediate() {
    const offset = getFollowTargetOffset();
    if (!offset.valid) return;
    const cam = state.cam;
    cam.followOffsetX = offset.x;
    cam.followOffsetY = offset.y;
    cam.followOffsetInitialized = true;
    const party = state.partyPos.initialized
      ? state.partyPos
      : getPartyWorldPos(state.snapshot);
    if (party) {
      cam.x = party.x - cam.followOffsetX / cam.scale;
      cam.y = party.y - cam.followOffsetY / cam.scale;
      cam.targetX = cam.x;
      cam.targetY = cam.y;
    }
  }

  function lockFollowCameraImmediate(scale = resolveFollowEntryScale()) {
    const party = getPartyWorldPos(state.snapshot);
    if (!party) return false;

    syncFloatingControlsAndInsets();
    const offset = getFollowTargetOffset();
    state.partyPos.x = party.x;
    state.partyPos.y = party.y;
    state.partyPos.initialized = true;

    const cam = state.cam;
    if (offset.valid) {
      cam.followOffsetX = offset.x;
      cam.followOffsetY = offset.y;
      cam.followOffsetInitialized = true;
    }
    cam.scale = scale;
    cam.targetScale = scale;
    cam.x = party.x - cam.followOffsetX / scale;
    cam.y = party.y - cam.followOffsetY / scale;
    cam.targetX = cam.x;
    cam.targetY = cam.y;
    cam.initialized = true;
    cam.userMoved = false;
    cam.followLocked = true;
    wakeRenderer();
    return true;
  }

  function viewportFitScale(viewport, worldW, worldH, maxScale) {
    const padX = Math.min(window.innerWidth < 920 ? 10 : 28, viewport.width / 4);
    const padY = Math.min(10, viewport.height / 4);
    return Math.min(
      maxScale,
      (viewport.width - 2 * padX) / worldW,
      (viewport.height - 2 * padY) / worldH
    );
  }

  function manualZoomScale(startScale, factor) {
    // Fitting large bounds can go below the manual minimum. Don't zoom in on zoom-out.
    return Math.max(Math.min(0.28, startScale), Math.min(3.4, startScale * factor));
  }

  function computeExactMapBounds(snap) {
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const area of Object.values(snap.map.areas)) {
      const half = area.kind === "room" ? ROOM_SIZE / 2 + 8 : TILE_SIZE / 2 + 6;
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

  function fitMapToView(immediate = false, smartInitialFocus = false) {
    const snap = state.snapshot;
    if (!snap || !snap.map) return;

    syncFloatingControlsAndInsets();
    const viewport = getVisibleViewportRect({ forFit: true });
    if (viewport.width <= 0 || viewport.height <= 0) return;

    const bounds = computeExactMapBounds(snap);
    const worldW = Math.max(ROOM_SIZE, bounds.maxX - bounds.minX);
    const worldH = Math.max(ROOM_SIZE, bounds.maxY - bounds.minY);
    const centerX = (bounds.minX + bounds.maxX) / 2;
    const centerY = (bounds.minY + bounds.maxY) / 2;

    const scale = viewportFitScale(viewport, worldW, worldH, 2.2);

    // On narrow screens, start near the party if fitting the full map makes tiles too small.
    const party = smartInitialFocus && window.innerWidth < 920 && scale < 0.52
      ? getPartyWorldPos(snap)
      : null;
    if (party) {
      setCameraTarget(party.x, party.y, 0.72, getVisibleViewportRect());
    } else {
      setCameraTarget(centerX, centerY, scale, viewport);
    }
    state.cam.userMoved = false;

    if (immediate || !state.cam.initialized) {
      state.cam.x = state.cam.targetX;
      state.cam.y = state.cam.targetY;
      state.cam.scale = state.cam.targetScale;
      state.cam.initialized = true;
    }
    wakeRenderer();
  }

  function focusWorldPoint(wx, wy, desiredScale = null) {
    syncFloatingControlsAndInsets();
    const viewport = getVisibleViewportRect();
    if (viewport.width <= 0 || viewport.height <= 0) return;
    const scale = desiredScale
      ? Math.max(0.4, Math.min(2.8, desiredScale))
      : Math.max(state.cam.targetScale, 1.08);
    if (state.followParty) {
      const party = getPartyWorldPos(state.snapshot);
      if (party && Math.hypot(wx - party.x, wy - party.y) <= 1) {
        state.cam.targetScale = scale;
        wakeRenderer();
        return;
      }
      setFollowParty(false);
    }
    state.cam.userMoved = true;
    setCameraTarget(wx, wy, scale, viewport);
    wakeRenderer();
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
    // Support full native 1:1 physical pixels on 3200x1440 WQHD+ displays (DPR 3.5 / 3.75 / 4.0)
    const dpr = Math.min(window.devicePixelRatio || 1, 4.5);
    const targetW = Math.max(1, Math.round(rect.width * dpr));
    const targetH = Math.max(1, Math.round(rect.height * dpr));
    if (el.canvas.width !== targetW || el.canvas.height !== targetH) {
      el.canvas.width = targetW;
      el.canvas.height = targetH;
      state.needsImmediateDraw = true;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
  }

  // =========================================================================
  // Authentic High-DPI Darkest Dungeon Canvas Renderer (Power-Aware)
  // =========================================================================

  function renderFrame(nowMs) {
    if (document.hidden) {
      requestAnimationFrame(renderFrame);
      return;
    }

    resizeCanvas();

    const cam = state.cam;
    const camDx = cam.targetX - cam.x;
    const camDy = cam.targetY - cam.y;
    const camDs = cam.targetScale - cam.scale;
    const camMoving =
      Math.abs(camDx) > 0.06 ||
      Math.abs(camDy) > 0.06 ||
      Math.abs(camDs) > 0.0006;

    const snap = state.snapshot;
    const partyTarget = snap ? getPartyWorldPos(snap) : null;
    const partyMoving = Boolean(
      partyTarget &&
        (!state.partyPos.initialized ||
          Math.abs(partyTarget.x - state.partyPos.x) > 0.08 ||
          Math.abs(partyTarget.y - state.partyPos.y) > 0.08)
    );

    const followActive = Boolean(state.followParty && partyTarget);
    let followTargetOffset = null;
    let followOffsetMoving = false;
    let followFlyIn = false;
    if (followActive) {
      followTargetOffset = getFollowTargetOffset();
      if (cam.followLocked) {
        if (cam.followOffsetInitialized) {
          followOffsetMoving =
            Math.abs(followTargetOffset.x - cam.followOffsetX) > 0.25 ||
            Math.abs(followTargetOffset.y - cam.followOffsetY) > 0.25;
        } else if (followTargetOffset.valid) {
          followOffsetMoving = true;
        }
      } else {
        followFlyIn = true;
      }
    }

    const activeInteraction =
      state.needsImmediateDraw ||
      state.pointers.size > 0 ||
      camMoving ||
      partyMoving ||
      followOffsetMoving ||
      followFlyIn;

    // Skip ambient map pulses behind the mobile drawer. Camera movement and
    // incoming map changes still draw immediately under the blurred backdrop.
    const covered = state.drawerOpen && window.innerWidth < 920;
    if (!activeInteraction && (covered || nowMs - state.lastDrawMs < 40)) {
      requestAnimationFrame(renderFrame);
      return;
    }

    state.needsImmediateDraw = false;
    state.lastDrawMs = nowMs;

    const rect = el.canvas.getBoundingClientRect();
    const viewW = rect.width;
    const viewH = rect.height;

    // Advance party indicator position before camera calculation to avoid 1-frame lag.
    if (partyTarget) {
      if (!state.partyPos.initialized) {
        state.partyPos.x = partyTarget.x;
        state.partyPos.y = partyTarget.y;
        state.partyPos.initialized = true;
      } else {
        const pdx = partyTarget.x - state.partyPos.x;
        const pdy = partyTarget.y - state.partyPos.y;
        if (Math.abs(pdx) > 0.08 || Math.abs(pdy) > 0.08) {
          state.partyPos.x += pdx * 0.24;
          state.partyPos.y += pdy * 0.24;
        }
        if (
          Math.abs(partyTarget.x - state.partyPos.x) <= 0.08 &&
          Math.abs(partyTarget.y - state.partyPos.y) <= 0.08
        ) {
          state.partyPos.x = partyTarget.x;
          state.partyPos.y = partyTarget.y;
        }
      }
    }

    // Smooth camera interpolation (or same-frame locked party follow)
    const ease = 0.2;
    if (followActive) {
      if (Math.abs(camDs) > 0.0006) {
        cam.scale += camDs * ease;
      }
      if (Math.abs(cam.targetScale - cam.scale) <= 0.0006) {
        cam.scale = cam.targetScale;
      }

      if (!cam.initialized) {
        const scale = resolveFollowEntryScale();
        if (followTargetOffset.valid) {
          cam.followOffsetX = followTargetOffset.x;
          cam.followOffsetY = followTargetOffset.y;
          cam.followOffsetInitialized = true;
        }
        cam.scale = scale;
        cam.targetScale = scale;
        cam.x = state.partyPos.x - cam.followOffsetX / cam.scale;
        cam.y = state.partyPos.y - cam.followOffsetY / cam.scale;
        cam.targetX = cam.x;
        cam.targetY = cam.y;
        cam.initialized = true;
        cam.followLocked = true;
      } else if (cam.followLocked) {
        if (!cam.followOffsetInitialized) {
          if (followTargetOffset.valid) {
            cam.followOffsetX = followTargetOffset.x;
            cam.followOffsetY = followTargetOffset.y;
            cam.followOffsetInitialized = true;
          }
        } else {
          const odx = followTargetOffset.x - cam.followOffsetX;
          const ody = followTargetOffset.y - cam.followOffsetY;
          if (Math.abs(odx) > 0.25 || Math.abs(ody) > 0.25) {
            cam.followOffsetX += odx * ease;
            cam.followOffsetY += ody * ease;
          }
          if (
            Math.abs(followTargetOffset.x - cam.followOffsetX) <= 0.25 &&
            Math.abs(followTargetOffset.y - cam.followOffsetY) <= 0.25
          ) {
            cam.followOffsetX = followTargetOffset.x;
            cam.followOffsetY = followTargetOffset.y;
          }
        }
        cam.x = state.partyPos.x - cam.followOffsetX / cam.scale;
        cam.y = state.partyPos.y - cam.followOffsetY / cam.scale;
        cam.targetX = cam.x;
        cam.targetY = cam.y;
      } else {
        cam.targetX = state.partyPos.x - followTargetOffset.x / cam.targetScale;
        cam.targetY = state.partyPos.y - followTargetOffset.y / cam.targetScale;
        cam.x += (cam.targetX - cam.x) * ease;
        cam.y += (cam.targetY - cam.y) * ease;

        const screenDx = (state.partyPos.x - cam.x) * cam.scale - followTargetOffset.x;
        const screenDy = (state.partyPos.y - cam.y) * cam.scale - followTargetOffset.y;
        if (
          Math.hypot(screenDx, screenDy) < 0.75 &&
          Math.abs(cam.targetScale - cam.scale) <= 0.0006
        ) {
          cam.scale = cam.targetScale;
          cam.followLocked = true;
          cam.followOffsetX = followTargetOffset.x;
          cam.followOffsetY = followTargetOffset.y;
          if (followTargetOffset.valid) {
            cam.followOffsetInitialized = true;
          }
          cam.x = state.partyPos.x - cam.followOffsetX / cam.scale;
          cam.y = state.partyPos.y - cam.followOffsetY / cam.scale;
          cam.targetX = cam.x;
          cam.targetY = cam.y;
        }
      }
    } else if (camMoving) {
      cam.x += camDx * ease;
      cam.y += camDy * ease;
      cam.scale += camDs * ease;
    } else {
      cam.x = cam.targetX;
      cam.y = cam.targetY;
      cam.scale = cam.targetScale;
    }

    // Clear transparently so #bgBackdrop regional artwork lends atmospheric depth in outer 20:9 bands
    ctx.clearRect(0, 0, viewW, viewH);

    if (!snap || !snap.map) {
      requestAnimationFrame(renderFrame);
      return;
    }

    ctx.save();
    ctx.translate(viewW / 2, viewH / 2);
    ctx.scale(cam.scale, cam.scale);
    ctx.translate(-cam.x, -cam.y);

    // 0. High-contrast obsidian dungeon stage backing behind the map bounds
    const bounds = computeExactMapBounds(snap);
    drawDungeonStagePlate(bounds, cam);

    const areas = Object.values(snap.map.areas);
    const corridors = [];
    const rooms = [];
    for (const a of areas) {
      if (a.kind === "room") rooms.push(a);
      else corridors.push(a);
    }

    // 1. Secret passage dashed golden connector beneath tiles
    drawSecretLinks(corridors, snap.map.areas, nowMs);

    // 2. Corridor tiles (24x24) — drawn BEFORE rooms so doorway tiles tuck seamlessly under 64x64 rooms
    for (const corr of corridors) {
      for (const tile of corr.tiles) {
        drawCorridorTile(corr, tile, nowMs, cam.scale);
      }
    }

    // 3. Tactical route overlay (Auto-Planned optimal route takes priority over point-to-point)
    if (state.autoPlan && state.autoPlan.steps && state.autoPlan.steps.length > 1) {
      drawAutoPlanOverlay(state.autoPlan, nowMs, cam.scale);
    } else if (
      state.activeRoute &&
      ((Array.isArray(state.activeRoute.tiles) && state.activeRoute.tiles.length > 1) ||
        state.activeRoute.areas.length > 1)
    ) {
      drawRouteOverlay(snap, state.activeRoute, nowMs, cam.scale);
    }

    // 4. Room tiles (64x64) — drawn ABOVE corridor doorway tiles with clear room ID badges (A, B, C...)
    for (const room of rooms) {
      drawRoomTile(room, snap.dungeon_id, nowMs, cam.scale);
    }

    // 5. Selected Corridor Tile Bracket (drawn above rooms if a corridor tile is selected)
    if (state.selectedAreaId) {
      const selArea = snap.map.areas[state.selectedAreaId];
      if (selArea && selArea.kind === "corridor") {
        const selTile = selArea.tiles[state.selectedTileIndex];
        if (selTile) {
          const p = tileWorldCenter(selTile);
          drawSelectionBrackets(
            p.x - TILE_SIZE / 2 - 3,
            p.y - TILE_SIZE / 2 - 3,
            TILE_SIZE + 6,
            TILE_SIZE + 6,
            7,
            cam.scale
          );
        }
      }
    }

    // 6. Auto-Plan Turnaround & Numbered Waypoint Badges (scale-compensated so always readable)
    if (state.autoPlan) {
      drawAutoPlanMarkers(snap, state.autoPlan, nowMs, cam.scale);
    }

    // 7. Party Location Indicator (original indicator.png, 51x48, exact panel.map.darkest bounce)
    if (partyTarget) {
      drawPartyIndicator(state.partyPos.x, state.partyPos.y, nowMs);
    }

    ctx.restore();

    requestAnimationFrame(renderFrame);
  }

  function drawDungeonStagePlate(bounds, cam) {
    const pad = 34;
    const x = Math.floor((bounds.minX - pad) / TILE_SIZE) * TILE_SIZE;
    const y = Math.floor((bounds.minY - pad) / TILE_SIZE) * TILE_SIZE;
    const maxX = Math.ceil((bounds.maxX + pad) / TILE_SIZE) * TILE_SIZE;
    const maxY = Math.ceil((bounds.maxY + pad) / TILE_SIZE) * TILE_SIZE;
    const w = maxX - x;
    const h = maxY - y;

    // Deep obsidian stage plate guaranteeing high contrast for dark corridor tiles over #bgBackdrop
    ctx.save();
    ctx.beginPath();
    if (typeof ctx.roundRect === "function") {
      ctx.roundRect(x, y, w, h, 18);
    } else {
      ctx.rect(x, y, w, h);
    }
    ctx.fillStyle = "rgba(6, 6, 7, 0.82)";
    ctx.fill();
    ctx.strokeStyle = "rgba(200, 180, 110, 0.12)";
    ctx.lineWidth = Math.max(1, 1.2 / cam.scale);
    ctx.stroke();

    // Subtle 24x24 stone grid strictly inside the dungeon stage plate
    ctx.beginPath();
    ctx.strokeStyle = "rgba(186, 178, 158, 0.055)";
    ctx.lineWidth = Math.max(0.6, 0.9 / cam.scale);
    for (let gx = x + TILE_SIZE; gx < maxX; gx += TILE_SIZE) {
      ctx.moveTo(gx - TILE_SIZE / 2, y);
      ctx.lineTo(gx - TILE_SIZE / 2, maxY);
    }
    for (let gy = y + TILE_SIZE; gy < maxY; gy += TILE_SIZE) {
      ctx.moveTo(x, gy - TILE_SIZE / 2);
      ctx.lineTo(maxX, gy - TILE_SIZE / 2);
    }
    ctx.stroke();
    ctx.restore();
  }

  function drawSecretLinks(corridors, areasMap, nowMs) {
    const pulse = 0.58 + 0.34 * Math.sin(nowMs * 0.003);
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
          ctx.strokeStyle = `rgba(248, 204, 80, ${pulse.toFixed(3)})`;
          ctx.lineWidth = 2.4;
          ctx.moveTo(a.x, a.y);
          ctx.lineTo(b.x, b.y);
          ctx.stroke();
          ctx.restore();
        }
      }
    }
  }

  function drawCorridorTile(corr, tile, nowMs, camScale) {
    const p = tileWorldCenter(tile);
    const x = p.x - TILE_SIZE / 2;
    const y = p.y - TILE_SIZE / 2;

    const isVisited = tile.knowledge === "visited";
    const baseName = isVisited ? "hall_clear" : "hall_dim";
    const baseImg = state.sprites.get(baseName);
    if (baseImg) {
      ctx.drawImage(baseImg, x, y, TILE_SIZE, TILE_SIZE);
    } else {
      ctx.fillStyle = isVisited ? "#68645c" : "#2e2d29";
      ctx.fillRect(x, y, TILE_SIZE, TILE_SIZE);
    }

    const markerName = resolveCorridorMarker(tile);
    const buffered = isBufferedHungerTile(tile);
    if (markerName) {
      const markerImg = state.sprites.get(markerName);
      if (markerImg) {
        if (buffered) {
          ctx.save();
          ctx.globalAlpha = 0.34;
        }
        ctx.drawImage(markerImg, x, y, TILE_SIZE, TILE_SIZE);
        if (buffered) ctx.restore();
      }
    }

    // Highlight quest / danger curios with animated aura, and give notable corridor events
    // a crisp semantic color rim when zoomed out so small tiles remain distinguishable at a glance.
    if (tile.curio && tile.curio.is_quest) {
      const glow = 0.65 + 0.35 * Math.sin(nowMs * 0.0045);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 224, 112, ${glow.toFixed(3)})`;
      ctx.lineWidth = 2.2;
      ctx.strokeRect(x + 0.8, y + 0.8, TILE_SIZE - 1.6, TILE_SIZE - 1.6);
      drawQuestStar(x + TILE_SIZE - 4, y + 4, 5.8);
      ctx.restore();
    } else if (tile.curio && tile.curio.risk === "danger") {
      const glow = 0.6 + 0.4 * Math.sin(nowMs * 0.006);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 58, 42, ${glow.toFixed(3)})`;
      ctx.lineWidth = 2.2;
      ctx.strokeRect(x + 0.8, y + 0.8, TILE_SIZE - 1.6, TILE_SIZE - 1.6);
      ctx.restore();
    } else if (camScale < 0.9 || tile.content === "hunger_check") {
      const rim = resolveCorridorSemanticStroke(tile);
      if (rim) {
        ctx.save();
        if (buffered) ctx.setLineDash([3, 2.5]);
        ctx.strokeStyle = rim;
        ctx.lineWidth = Math.max(1, Math.min(2.2, 1.35 / camScale));
        ctx.strokeRect(x + 0.8, y + 0.8, TILE_SIZE - 1.6, TILE_SIZE - 1.6);
        ctx.restore();
      }
    }
  }

  function drawRoomTile(room, dungeonId, nowMs, camScale) {
    const tile = room.tiles[0];
    if (!tile) return;
    const p = tileWorldCenter(tile);
    const x = p.x - ROOM_SIZE / 2;
    const y = p.y - ROOM_SIZE / 2;

    const spec = resolveRoomSprites(room, dungeonId);
    const visited = room.knowledge === "visited";

    // Fast crisp dark separation plate (replaces expensive per-room Gaussian shadowBlur)
    ctx.fillStyle = "rgba(0, 0, 0, 0.78)";
    ctx.fillRect(x - 2, y - 1, ROOM_SIZE + 4, ROOM_SIZE + 5);

    const baseImg = state.sprites.get(spec.base);
    if (baseImg) {
      ctx.drawImage(baseImg, x, y, ROOM_SIZE, ROOM_SIZE);
    } else {
      ctx.fillStyle = "#2b2a27";
      ctx.fillRect(x, y, ROOM_SIZE, ROOM_SIZE);
    }

    // Authentic visited room overlay (marker_room_visited.png: golden border + checkmark)
    if (visited) {
      const visitedImg = state.sprites.get("marker_room_visited");
      if (visitedImg) {
        ctx.drawImage(visitedImg, x, y, ROOM_SIZE, ROOM_SIZE);
      }
    }

    // Dedicated Bottom-Right Corner: compact 22x22 secondary inset icon for combined rooms
    if (spec.inset) {
      const insetImg = state.sprites.get(spec.inset);
      if (insetImg) {
        const size = 22;
        const ix = x + ROOM_SIZE - size - 3;
        const iy = y + ROOM_SIZE - size - 3;
        ctx.save();
        ctx.fillStyle = "rgba(5, 5, 6, 0.94)";
        ctx.fillRect(ix - 2, iy - 2, size + 4, size + 4);
        ctx.drawImage(insetImg, ix, iy, size, size);
        ctx.strokeStyle = spec.questBadge ? "#f5cf64" : "#9c937e";
        ctx.lineWidth = 1.3;
        ctx.strokeRect(ix - 1, iy - 1, size + 2, size + 2);
        ctx.restore();
      }
    }

    // Dedicated Top-Right Corner: Secret emblem or Quest Star
    if (spec.secretBadge) {
      const pulse = 0.65 + 0.35 * Math.sin(nowMs * 0.0035);
      ctx.save();
      ctx.strokeStyle = `rgba(248, 206, 84, ${pulse.toFixed(3)})`;
      ctx.lineWidth = 2.4;
      ctx.strokeRect(x - 1, y - 1, ROOM_SIZE + 2, ROOM_SIZE + 2);
      const starImg = state.sprites.get("marker_secret");
      if (starImg) {
        ctx.drawImage(starImg, x + ROOM_SIZE - 19, y - 5, 22, 22);
      }
      ctx.restore();
    }

    const questRoom = Boolean(spec.questBadge || isQuestRoom(room));
    if (questRoom) {
      const pulse = 0.6 + 0.4 * Math.sin(nowMs * 0.0045);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 220, 102, ${pulse.toFixed(3)})`;
      ctx.lineWidth = 2.5;
      ctx.strokeRect(x - 2, y - 2, ROOM_SIZE + 4, ROOM_SIZE + 4);
      drawQuestStar(x + ROOM_SIZE - 3, y + 3, 8.5);
      ctx.restore();
    } else if (isDangerArea(room)) {
      const pulse = 0.55 + 0.45 * Math.sin(nowMs * 0.006);
      ctx.save();
      ctx.strokeStyle = `rgba(255, 58, 42, ${pulse.toFixed(3)})`;
      ctx.lineWidth = 2.4;
      ctx.strokeRect(x - 2, y - 2, ROOM_SIZE + 4, ROOM_SIZE + 4);
      ctx.restore();
    }

    // Dedicated Bottom-Left Corner: Scale-compensated Room ID tag (A, B, C... / ★)
    drawRoomIdTag(room, x, y, visited, questRoom, camScale);

    // Selected room corner brackets
    if (state.selectedAreaId === room.id) {
      drawSelectionBrackets(x - 5, y - 5, ROOM_SIZE + 10, ROOM_SIZE + 10, 13, camScale);
    }
  }

  function drawRoomIdTag(room, roomX, roomY, visited, isQuest, camScale) {
    const label = shortRoomId(room.id);
    const s = Math.max(0.95, Math.min(1.65, 0.82 / Math.max(0.32, camScale)));
    const tagH = 15 * s;
    const tagW = Math.max(15 * s, (label.length > 1 ? 20 : 16) * s);
    const bx = roomX + 2;
    const by = roomY + ROOM_SIZE - tagH - 2;

    ctx.save();
    ctx.fillStyle = room.is_entrance
      ? "rgba(24, 44, 22, 0.92)"
      : room.is_secret
        ? "rgba(56, 40, 10, 0.94)"
        : "rgba(8, 7, 6, 0.88)";
    ctx.fillRect(bx, by, tagW, tagH);

    ctx.strokeStyle = room.is_entrance
      ? "rgba(134, 198, 92, 0.82)"
      : isQuest || room.is_secret
        ? "rgba(245, 204, 88, 0.85)"
        : visited
          ? "rgba(200, 180, 110, 0.62)"
          : "rgba(130, 122, 106, 0.52)";
    ctx.lineWidth = Math.max(1, 1.1 * s);
    ctx.strokeRect(bx, by, tagW, tagH);

    ctx.fillStyle = room.is_entrance
      ? "#c9f2a8"
      : isQuest || room.is_secret
        ? "#ffe694"
        : visited
          ? "#ebd694"
          : "#ede7d8";
    ctx.font = `700 ${(10.5 * s).toFixed(1)}px system-ui, -apple-system, sans-serif`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(label, bx + tagW / 2, by + tagH / 2 + 0.4 * s);
    ctx.restore();
  }

  function drawRouteOverlay(snap, route, nowMs, camScale) {
    const pts = buildRoutePolyline(snap, route);
    if (pts.length < 2) return;

    const strokeScale = Math.max(0.95, Math.min(1.55, 0.85 / Math.max(0.32, camScale)));
    ctx.save();
    ctx.lineCap = "round";
    ctx.lineJoin = "round";

    ctx.beginPath();
    ctx.moveTo(pts[0].x, pts[0].y);
    for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
    ctx.strokeStyle = "rgba(0, 0, 0, 0.82)";
    ctx.lineWidth = 7 * strokeScale;
    ctx.stroke();

    ctx.beginPath();
    ctx.moveTo(pts[0].x, pts[0].y);
    for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
    ctx.strokeStyle = "rgba(248, 206, 92, 0.94)";
    ctx.lineWidth = 3.3 * strokeScale;
    ctx.setLineDash([8 * strokeScale, 6 * strokeScale]);
    ctx.lineDashOffset = -(nowMs * 0.025);
    ctx.stroke();
    ctx.restore();
  }

  function drawAutoPlanOverlay(plan, nowMs, camScale) {
    const steps = plan.steps;
    if (!steps || steps.length < 2) return;

    const meta = getPlanModeMeta(plan.mode);
    const forwardColor = meta.forwardStroke;
    const backtrackColor = meta.backtrackStroke;
    const strokeScale = Math.max(0.95, Math.min(1.55, 0.85 / Math.max(0.32, camScale)));

    const runs = [];
    for (let i = 1; i < steps.length; i++) {
      const a = steps[i - 1];
      const b = steps[i];
      const isBack = Boolean(b.is_backtrack);
      const pa = gridToWorld(a.mx, a.my);
      const pb = gridToWorld(b.mx, b.my);

      let p1 = pa;
      let p2 = pb;

      if (isBack) {
        const dx = pb.x - pa.x;
        const dy = pb.y - pa.y;
        const len = Math.hypot(dx, dy) || 1;
        const offset = 5.5;
        const nx = (-dy / len) * offset;
        const ny = (dx / len) * offset;
        p1 = { x: pa.x + nx, y: pa.y + ny };
        p2 = { x: pb.x + nx, y: pb.y + ny };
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

    for (const passBack of [false, true]) {
      for (const run of runs) {
        if (run.isBack !== passBack || run.pts.length < 2) continue;

        ctx.beginPath();
        ctx.moveTo(run.pts[0].x, run.pts[0].y);
        for (let i = 1; i < run.pts.length; i++) {
          ctx.lineTo(run.pts[i].x, run.pts[i].y);
        }
        ctx.setLineDash([]);
        ctx.strokeStyle = "rgba(0, 0, 0, 0.85)";
        ctx.lineWidth = (run.isBack ? 6.2 : 7.4) * strokeScale;
        ctx.stroke();

        ctx.beginPath();
        ctx.moveTo(run.pts[0].x, run.pts[0].y);
        for (let i = 1; i < run.pts.length; i++) {
          ctx.lineTo(run.pts[i].x, run.pts[i].y);
        }
        ctx.strokeStyle = run.isBack ? backtrackColor : forwardColor;
        ctx.lineWidth = (run.isBack ? 3.0 : 3.7) * strokeScale;
        ctx.setLineDash(
          run.isBack
            ? [5 * strokeScale, 5 * strokeScale]
            : [9 * strokeScale, 6 * strokeScale]
        );
        ctx.lineDashOffset = -(nowMs * (run.isBack ? 0.032 : 0.026));
        ctx.stroke();
      }
    }

    ctx.restore();
  }

  function drawAutoPlanMarkers(snap, plan, nowMs, camScale) {
    const meta = getPlanModeMeta(plan.mode);
    const steps = plan.steps || [];
    const pulse = 0.72 + 0.28 * Math.sin(nowMs * 0.005);
    const ms = Math.max(0.95, Math.min(1.75, 0.86 / Math.max(0.32, camScale)));

    // 1. Mid-corridor turnaround badges (↩)
    for (let i = 0; i < steps.length; i++) {
      const s = steps[i];
      if (!s.is_turnaround) continue;
      const p = gridToWorld(s.mx, s.my);
      const bx = p.x - 11;
      const by = p.y + 11;
      const r = 9 * ms;

      ctx.save();
      ctx.beginPath();
      ctx.arc(bx, by, r, 0, Math.PI * 2);
      ctx.fillStyle = meta.turnFill;
      ctx.fill();
      ctx.lineWidth = 1.8 * ms;
      ctx.strokeStyle = `rgba(${meta.turnStrokeRgb}, ${pulse.toFixed(3)})`;
      ctx.stroke();

      ctx.fillStyle = meta.turnGlyph;
      ctx.font = `700 ${(11 * ms).toFixed(1)}px system-ui, sans-serif`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText("↩", bx, by + 0.5 * ms);
      ctx.restore();
    }

    // 2. Numbered Waypoint Badges (Dedicated Top-Left corner on rooms)
    for (const wp of plan.waypoints || []) {
      const area = snap.map.areas[wp.area_id];
      const p = gridToWorld(wp.mx, wp.my);
      const isRoom = area && area.kind === "room";
      const bx = isRoom ? p.x - ROOM_SIZE / 2 + 7 : p.x + 10;
      const by = isRoom ? p.y - ROOM_SIZE / 2 + 7 : p.y - 10;
      const radius = (isRoom ? 11 : 9.6) * ms;
      const isQuestStop =
        wp.kind === "quest" ||
        wp.kind === "boss" ||
        wp.kind === "explore_room" ||
        wp.kind === "cleanse_battle";

      ctx.save();
      ctx.beginPath();
      ctx.arc(bx, by, radius + 1.5 * ms, 0, Math.PI * 2);
      ctx.fillStyle = "rgba(4, 4, 5, 0.92)";
      ctx.fill();

      ctx.beginPath();
      ctx.arc(bx, by, radius, 0, Math.PI * 2);
      ctx.fillStyle = isQuestStop ? "#f5cc58" : meta.badgeFill;
      ctx.fill();

      ctx.fillStyle = "#080706";
      ctx.font = `800 ${((isRoom ? 11.8 : 10.5) * ms).toFixed(1)}px system-ui, sans-serif`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(String(wp.order), bx, by + 0.5 * ms);
      ctx.restore();
    }
  }

  function buildRoutePolyline(snap, route) {
    if (route && Array.isArray(route.tiles) && route.tiles.length > 0) {
      return route.tiles.map((t) => gridToWorld(t.mx, t.my));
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
        if (prev && area.endpoints) {
          if (area.endpoints[1] === prev.id) {
            orderedTiles.reverse();
          }
        } else if (next && area.endpoints) {
          if (area.endpoints[0] === next.id) {
            orderedTiles.reverse();
          }
        }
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
    const phase = (nowMs % 1000) / 1000;
    const wave = Math.sin(phase * Math.PI * 2);
    const bounceY = -wave * 4.5 - 6;
    const scale = 1.0 + wave * 0.05;

    const haloRadius = 40;
    const grad = ctx.createRadialGradient(wx, wy, 2, wx, wy, haloRadius);
    grad.addColorStop(0, "rgba(255, 168, 42, 0.3)");
    grad.addColorStop(0.55, "rgba(255, 92, 12, 0.12)");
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

  function drawSelectionBrackets(x, y, w, h, arm, camScale) {
    const lw = Math.max(2.4, Math.min(4.2, 2.2 / Math.max(0.35, camScale)));
    ctx.save();
    ctx.strokeStyle = "rgba(0, 0, 0, 0.85)";
    ctx.lineWidth = lw + 2;
    traceCorners(x, y, w, h, arm);
    ctx.stroke();

    ctx.strokeStyle = "#ffe58c";
    ctx.lineWidth = lw;
    traceCorners(x, y, w, h, arm);
    ctx.stroke();
    ctx.restore();
  }

  function traceCorners(x, y, w, h, arm) {
    ctx.beginPath();
    ctx.moveTo(x, y + arm);
    ctx.lineTo(x, y);
    ctx.lineTo(x + arm, y);

    ctx.moveTo(x + w - arm, y);
    ctx.lineTo(x + w, y);
    ctx.lineTo(x + w, y + arm);

    ctx.moveTo(x + w, y + h - arm);
    ctx.lineTo(x + w, y + h);
    ctx.lineTo(x + w - arm, y + h);

    ctx.moveTo(x + arm, y + h);
    ctx.lineTo(x, y + h);
    ctx.lineTo(x, y + h - arm);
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

  // =========================================================================
  // Screen-Space Adaptive Hit Testing & Map Selection
  // =========================================================================

  function hitTestWorld(wx, wy) {
    const snap = state.snapshot;
    if (!snap || !snap.map) return null;

    // Guarantee at least ~22 CSS px (~44x44 touch box) even when zoomed out on mobile
    const minScreenTouchWorld = 22 / Math.max(0.28, state.cam.scale);
    const areas = Object.values(snap.map.areas);

    // 1. Check rooms first (higher visual z-order)
    const roomHalf = Math.max(ROOM_SIZE / 2 + 4, minScreenTouchWorld * 0.95);
    let bestRoom = null;
    let bestRoomDist = Infinity;
    for (const area of areas) {
      if (area.kind !== "room" || !area.tiles[0]) continue;
      const p = tileWorldCenter(area.tiles[0]);
      const dx = wx - p.x;
      const dy = wy - p.y;
      if (Math.abs(dx) <= roomHalf && Math.abs(dy) <= roomHalf) {
        const d = dx * dx + dy * dy;
        if (d < bestRoomDist) {
          bestRoomDist = d;
          bestRoom = { areaId: area.id, tileIndex: 0 };
        }
      }
    }
    if (bestRoom) return bestRoom;

    // 2. Check corridor tiles (skipping hidden doorway endpoints tile0/tileN when beyond strict tile box)
    const tileReach = Math.max(TILE_SIZE / 2 + 5, minScreenTouchWorld);
    let best = null;
    let bestScore = Infinity;
    for (const area of areas) {
      if (area.kind !== "corridor") continue;
      for (let i = 0; i < area.tiles.length; i++) {
        const tile = area.tiles[i];
        const p = tileWorldCenter(tile);
        const dx = wx - p.x;
        const dy = wy - p.y;
        if (Math.abs(dx) <= tileReach && Math.abs(dy) <= tileReach) {
          let distSq = dx * dx + dy * dy;
          // Slightly favor notable event tiles over adjacent empty tiles under a wide thumb touch
          const isNotable = tile.content !== "empty" || Boolean(tile.curio);
          if (isNotable) distSq *= 0.78;
          if (distSq < bestScore) {
            bestScore = distSq;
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
    if (state.selectedAreaId !== areaId || state.selectedTileIndex !== clampedIdx) {
      el.inspectBody.scrollTop = 0;
    }
    state.planMenuOpen = false;
    state.selectedAreaId = areaId;
    state.selectedTileIndex = clampedIdx;
    state.activeRoute = null;

    renderInspectCard();
    syncBottomSheetVisibility();

    // Measure after the card is visible so focus uses the remaining map area.
    if (shouldFocus && area.tiles[clampedIdx]) {
      requestAnimationFrame(() => {
        if (state.selectedAreaId !== areaId) return;
        const p = tileWorldCenter(area.tiles[clampedIdx]);
        focusWorldPoint(p.x, p.y, Math.max(state.cam.targetScale, 1.15));
      });
    } else {
      wakeRenderer();
    }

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
        if (!res.ok) return;
        const route = await res.json();
        if (
          state.snapshot === snap &&
          state.selectedAreaId === areaId &&
          state.selectedTileIndex === clampedIdx
        ) {
          state.activeRoute = route;
          renderInspectRoute();
          syncFloatingControlsAndInsets();
          wakeRenderer();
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
    syncBottomSheetVisibility();
    wakeRenderer();
  }

  // =========================================================================
  // Auto-Route Strategy Metadata & Controller (速通撤离 / 潜行搜刮 / 赏金攻坚)
  // =========================================================================

  const PLAN_MODE_META = {
    fastest_quest: {
      icon: "⚡",
      name: "速通撤离",
      tagline: "直奔任务目标，沿途只搜刮无副作用的祖产与金币宝石",
      forwardStroke: "rgba(248, 206, 86, 0.96)",
      backtrackStroke: "rgba(255, 162, 74, 0.95)",
      turnFill: "rgba(56, 30, 10, 0.96)",
      turnStrokeRgb: "255, 168, 82",
      turnGlyph: "#ffe0b2",
      badgeFill: "#f5cc58",
    },
    safe_max_profit: {
      icon: "🛡",
      name: "潜行搜刮",
      tagline: "不增加战斗与未侦查陷阱，只搜刮无副作用的祖产与金币宝石，优先祖产",
      forwardStroke: "rgba(86, 224, 170, 0.96)",
      backtrackStroke: "rgba(116, 208, 255, 0.95)",
      turnFill: "rgba(18, 46, 58, 0.96)",
      turnStrokeRgb: "116, 208, 255",
      turnGlyph: "#c8eeff",
      badgeFill: "#56d9a8",
    },
    bounty_raid: {
      icon: "⚔",
      name: "赏金攻坚",
      tagline: "只搜刮无副作用的祖产与金币宝石（祖产优先），每多遇 1 场战斗或未侦查陷阱至少多拿 1 处房间或 2 处走廊战利品",
      forwardStroke: "rgba(255, 120, 74, 0.97)",
      backtrackStroke: "rgba(244, 170, 255, 0.95)",
      turnFill: "rgba(54, 20, 38, 0.96)",
      turnStrokeRgb: "244, 170, 255",
      turnGlyph: "#f8dcff",
      badgeFill: "#ff7d52",
    },
  };

  function getPlanModeMeta(mode) {
    return PLAN_MODE_META[mode] || PLAN_MODE_META.fastest_quest;
  }

  function drawerPlanCaptionText(mode) {
    if (!mode || !PLAN_MODE_META[mode]) {
      return "未启用 · 点击任一代号由系统按当前位置自动规划最优路线（支持中途折返）";
    }
    const meta = PLAN_MODE_META[mode];
    return `已启用「${meta.name}」：${meta.tagline}（再次点击可关闭）`;
  }

  function togglePlanMenu() {
    if (!state.snapshot) return;
    state.planMenuOpen = !state.planMenuOpen;
    syncPlanModeButtons();
    syncBottomSheetVisibility();
  }

  function closePlanMenu() {
    if (!state.planMenuOpen) return;
    state.planMenuOpen = false;
    syncBottomSheetVisibility();
  }

  function syncPlanModeButtons() {
    const mode = state.autoPlanMode;
    document.querySelectorAll("[data-plan-mode]").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.planMode === mode);
    });
    document.querySelectorAll("[data-plan-option]").forEach((btn) => {
      const isAct = btn.dataset.planOption === mode;
      btn.classList.toggle("active", isAct);
      btn.setAttribute("aria-checked", String(isAct));
    });
    if (el.planMenuFooter) {
      el.planMenuFooter.classList.toggle("hidden", !mode);
    }
    if (el.planLauncherLabel) {
      el.planLauncherLabel.textContent =
        mode && PLAN_MODE_META[mode]
          ? `${PLAN_MODE_META[mode].icon} ${PLAN_MODE_META[mode].name}`
          : "选择策略";
    }
    const drawerCap = document.getElementById("drawerPlanCaption");
    if (drawerCap) {
      drawerCap.textContent = drawerPlanCaptionText(mode);
    }
  }

  async function toggleAutoPlan(mode) {
    closePlanMenu();
    if (state.autoPlanMode === mode && !state.selectedAreaId) {
      clearAutoPlan();
      return;
    }
    await loadAutoPlan(mode, true);
  }

  async function loadAutoPlan(mode, shouldFrame = false) {
    if (!state.snapshot) return;
    closePlanMenu();
    state.autoPlanMode = mode;
    syncPlanModeButtons();

    const seq = ++state.planFetchSeq;
    const { selectedAreaId, selectedTileIndex } = state;
    try {
      const res = await fetch(`/api/plan?mode=${encodeURIComponent(mode)}`, {
        cache: "no-store",
      });
      if (!res.ok) return;
      const plan = await res.json();
      if (seq !== state.planFetchSeq || state.autoPlanMode !== mode) return;
      state.autoPlan = plan;
      state.autoPlanVersion = state.envelope.version;

      // Keep a tile opened while the plan request was in flight.
      const frame =
        shouldFrame &&
        state.selectedAreaId === selectedAreaId &&
        state.selectedTileIndex === selectedTileIndex;
      if (frame) {
        state.selectedAreaId = null;
        state.activeRoute = null;
        state.planMinimized = false;
        state.planExpanded =
          plan.waypoints && plan.waypoints.length > 0 && window.innerWidth >= 920;
      }

      if (state.selectedAreaId) renderInspectCard();
      renderAutoPlanCard(); // Syncs sheet visibility and floating controls after layout.

      if (frame && !state.followParty) {
        requestAnimationFrame(() => {
          if (state.autoPlan === plan && !state.selectedAreaId && !state.followParty) {
            frameAutoPlan(plan);
          }
        });
      } else {
        wakeRenderer();
      }
    } catch {
      // Ignore transient network hiccups
    }
  }

  function clearAutoPlan() {
    state.planFetchSeq++;
    state.autoPlanMode = null;
    state.autoPlan = null;
    state.autoPlanVersion = null;
    state.planExpanded = false;
    state.planMinimized = false;
    state.planMenuOpen = false;
    syncPlanModeButtons();
    if (state.selectedAreaId) renderInspectCard();
    syncBottomSheetVisibility();
    wakeRenderer();
  }

  function frameAutoPlan(plan) {
    if (!plan || !plan.steps || plan.steps.length <= 1) {
      wakeRenderer();
      return;
    }
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const s of plan.steps) {
      const p = gridToWorld(s.mx, s.my);
      const pad = s.is_room ? ROOM_SIZE / 2 + 18 : TILE_SIZE / 2 + 16;
      if (p.x - pad < minX) minX = p.x - pad;
      if (p.x + pad > maxX) maxX = p.x + pad;
      if (p.y - pad < minY) minY = p.y - pad;
      if (p.y + pad > maxY) maxY = p.y + pad;
    }
    if (!Number.isFinite(minX)) return;

    syncFloatingControlsAndInsets();
    const viewport = getVisibleViewportRect({ forFit: true });
    if (viewport.width <= 0 || viewport.height <= 0) return;
    const worldW = Math.max(ROOM_SIZE * 2, maxX - minX);
    const worldH = Math.max(ROOM_SIZE * 2, maxY - minY);
    const scale = viewportFitScale(viewport, worldW, worldH, 1.85);

    state.cam.userMoved = true;
    setCameraTarget((minX + maxX) / 2, (minY + maxY) / 2, scale, viewport);
    wakeRenderer();
  }

  const LOOT_EXPECTATION_CATEGORIES = [
    { key: "heirloom", label: "祖产", cls: "heirloom" },
    { key: "wealth", label: "金币宝石", cls: "wealth" },
  ];

  function formatExpectedQty(val) {
    if (!Number.isFinite(val) || val <= 0) return null;
    const rounded = Math.round(val * 100) / 100;
    return rounded > 0 ? String(rounded) : null;
  }

  function getLootExpectationItems(expectedLoot) {
    if (!expectedLoot) return [];
    const items = [];
    for (const cat of LOOT_EXPECTATION_CATEGORIES) {
      const text = formatExpectedQty(expectedLoot[cat.key]);
      if (text) {
        items.push({ ...cat, text });
      }
    }
    return items;
  }

  function renderAutoPlanCard() {
    const plan = state.autoPlan;
    const snap = state.snapshot;
    if (!plan || !snap) {
      syncBottomSheetVisibility();
      return;
    }

    const isProfit = plan.mode === "safe_max_profit";
    const isBounty = plan.mode === "bounty_raid";
    const meta = getPlanModeMeta(plan.mode);

    el.planCard.classList.toggle("mode-profit", isProfit);
    el.planCard.classList.toggle("mode-bounty", isBounty);
    el.planCard.classList.toggle("minimized", state.planMinimized);
    syncPlanModeButtons();

    el.planStrategyIcon.textContent = meta.icon;
    el.planStrategyName.textContent = plan.mode_name || meta.name;

    const totalLootItems = getLootExpectationItems(plan.expected_loot);
    const unscoutedTraps = plan.unscouted_traps || 0;
    const scoutedTraps = Math.max(0, (plan.traps || 0) - unscoutedTraps);

    // Concise 1-line summary when minimized into a slim floating bar
    const minParts = [`${plan.total_steps}步`, `${plan.battles}战`];
    if (unscoutedTraps > 0) {
      minParts.push(`${unscoutedTraps}未侦查陷阱`);
    }
    for (const item of totalLootItems) {
      minParts.push(`${item.label}${item.text}`);
    }
    if (plan.backtrack_steps > 0) {
      minParts.push(`折返${plan.backtrack_steps}步`);
    }
    el.planMinSummary.textContent = minParts.join(" · ");
    el.planMinSummary.classList.toggle("hidden", !state.planMinimized);
    el.planMinimize.textContent = state.planMinimized ? "展开 ▴" : "仅看图";

    const metrics = [];
    if (plan.completed && plan.total_steps === 0) {
      metrics.push(`<span class="route-pill ok">可回城</span>`);
    } else if (!plan.feasible) {
      metrics.push(`<span class="route-pill danger">无可行路线</span>`);
    } else {
      if (plan.completed) {
        metrics.push(`<span class="route-pill ok">已完成</span>`);
      }
      metrics.push(`<span class="route-pill">${plan.total_steps} 步</span>`);
      const hazardCls =
        isProfit || isBounty
          ? plan.extra_battles > 0
            ? "bounty"
            : "mandatory"
          : "danger";
      const battleCls = plan.battles === 0 ? "ok" : hazardCls;
      metrics.push(`<span class="route-pill ${battleCls}">${plan.battles} 战</span>`);
      if (unscoutedTraps > 0) {
        metrics.push(`<span class="route-pill ${hazardCls}">${unscoutedTraps} 未侦查陷阱</span>`);
      }
      if (scoutedTraps > 0) {
        metrics.push(`<span class="route-pill ok">${scoutedTraps} 已侦查陷阱</span>`);
      }
      for (const item of totalLootItems) {
        metrics.push(
          `<span class="route-pill loot-${item.cls}">${item.label} ${item.text}</span>`
        );
      }
      if (plan.backtrack_steps > 0) {
        metrics.push(`<span class="route-pill backtrack">折返 ${plan.backtrack_steps} 步</span>`);
      }
      if (plan.obstacles > 0) {
        const shovels = supplyStock("shovel");
        const cls = plan.obstacles > shovels ? "danger" : "ok";
        metrics.push(`<span class="route-pill ${cls}">${plan.obstacles} 障碍</span>`);
      }
      appendHungerPills(metrics, plan);
    }
    el.planMetrics.innerHTML = metrics.join("");

    const hasSupplies =
      Array.isArray(plan.supplies_needed) && plan.supplies_needed.length > 0;
    if (hasSupplies) {
      el.planSupplies.innerHTML = plan.supplies_needed
        .map((s) => {
          const ok = s.in_stock >= s.needed;
          const deficit = s.needed - s.in_stock;
          const text = ok
            ? `${escapeHtml(s.name_zh)} ×${s.needed}`
            : `${escapeHtml(s.name_zh)} ×${s.needed} 缺${deficit}`;
          return `<span class="supply-match-pill plan-supply-pill ${ok ? "have" : "missing"}" title="需求 ${s.needed} · 背包 ${s.in_stock}"><img class="plan-supply-ico" src="/assets/supply/${encodeURIComponent(s.id)}" alt="" /><span>${text}</span></span>`;
        })
        .join("");
    } else {
      el.planSupplies.innerHTML = "";
    }
    el.planSupplies.classList.toggle("hidden", !hasSupplies || state.planMinimized);

    const bodyParts = [];
    if (plan.warnings && plan.warnings.length > 0) {
      for (const w of plan.warnings) {
        bodyParts.push(`<div class="plan-warning-box">${escapeHtml(w)}</div>`);
      }
    }

    if (plan.waypoints && plan.waypoints.length > 0) {
      const rows = plan.waypoints
        .map((wp) => {
          const area = snap.map.areas[wp.area_id];
          const locText = area
            ? area.kind === "corridor"
              ? area.endpoints && area.endpoints.length === 2
                ? `${shortRoomId(area.endpoints[0])}↔${shortRoomId(area.endpoints[1])} · ${wp.tile_index + 1}格`
                : `${areaDisplayName(area)} · ${wp.tile_index + 1}格`
              : area.is_secret
                ? "隐藏房"
                : `房间 ${shortRoomId(area.id)}`
            : wp.area_id;
          const isQuestStop =
            wp.kind === "quest" ||
            wp.kind === "boss" ||
            wp.kind === "explore_room" ||
            wp.kind === "cleanse_battle";
          const roleTags = [];
          if (isQuestStop) {
            roleTags.push(`<span class="plan-role-tag quest">任务</span>`);
          } else if (wp.has_battle) {
            roleTags.push(`<span class="plan-role-tag bounty">战斗</span>`);
          }
          for (const item of getLootExpectationItems(wp.expected_loot)) {
            roleTags.push(
              `<span class="plan-role-tag loot-${item.cls}">${item.label} ${item.text}</span>`
            );
          }
          const roleBadge = roleTags.join("");
          const retRoom =
            wp.return_room_id && snap.map.areas[wp.return_room_id]
              ? `房${shortRoomId(wp.return_room_id)}`
              : "";
          const backTag = wp.will_backtrack_after
            ? `<span class="plan-backtrack-tag">折返${escapeHtml(retRoom)}</span>`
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
    } else if (!plan.feasible && !plan.completed) {
      bodyParts.push(`<div class="empty-hint">${escapeHtml(plan.summary)}</div>`);
    }

    el.planBody.innerHTML = bodyParts.join("");
    const hasBody = bodyParts.length > 0;
    el.planToggleSteps.classList.toggle("hidden", !hasBody || state.planMinimized);
    el.planBody.classList.toggle("hidden", !state.planExpanded || state.planMinimized || !hasBody);
    el.planToggleSteps.textContent = state.planExpanded
      ? "收起 ▴"
      : `步骤 ${plan.waypoints.length} ▾`;
    el.planToggleSteps.setAttribute("aria-expanded", String(state.planExpanded));

    el.planBody.querySelectorAll(".plan-waypoint-row").forEach((btn) => {
      btn.addEventListener("click", () => {
        const areaId = btn.dataset.wpArea;
        const tileIdx = Number(btn.dataset.wpTile || 0);
        const area = snap.map.areas[areaId];
        // Auto-collapse the tall step list on mobile so the focused waypoint is clearly visible!
        if (window.innerWidth < 920 && state.planExpanded) {
          state.planExpanded = false;
          renderAutoPlanCard();
        }
        syncBottomSheetVisibility();
        if (area && area.tiles[tileIdx]) {
          requestAnimationFrame(() => {
            const p = tileWorldCenter(area.tiles[tileIdx]);
            focusWorldPoint(p.x, p.y, Math.max(state.cam.targetScale, 1.25));
          });
        }
      });
    });

    syncBottomSheetVisibility();
  }

  // =========================================================================
  // Multi-Touch Pan, Simultaneous 2-Finger Pinch+Pan, & Double-Tap Zoom
  // =========================================================================

  function setupCanvasGestures() {
    const canvas = el.canvas;

    function reanchorPinch() {
      const pts = Array.from(state.pointers.values());
      if (pts.length < 2) return;
      const [a, b] = pts;
      const rect = canvas.getBoundingClientRect();
      const midX = (a.x + b.x) / 2 - rect.left;
      const midY = (a.y + b.y) / 2 - rect.top;
      state.pinchStartDist = Math.hypot(b.x - a.x, b.y - a.y) || 1;
      state.pinchStartScale = state.cam.scale;
      state.pinchAnchorWorld = screenToWorld(midX, midY);
    }

    canvas.addEventListener("pointerdown", (ev) => {
      canvas.setPointerCapture(ev.pointerId);
      state.pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });
      wakeRenderer();

      if (state.pointers.size === 1) {
        state.hadMultiTouch = false;
        state.dragStart = {
          x: ev.clientX,
          y: ev.clientY,
          camX: state.cam.x,
          camY: state.cam.y,
        };
        state.dragMoved = false;
      } else if (state.pointers.size === 2) {
        state.hadMultiTouch = true;
        state.dragStart = null;
        reanchorPinch();
        state.dragMoved = true;
      } else if (state.pointers.size > 2) {
        state.hadMultiTouch = true;
        state.dragStart = null;
        state.dragMoved = true;
      }
    });

    canvas.addEventListener("pointermove", (ev) => {
      if (!state.pointers.has(ev.pointerId)) return;
      state.pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });

      if (state.pointers.size === 1 && !state.hadMultiTouch && state.dragStart) {
        let dx = ev.clientX - state.dragStart.x;
        let dy = ev.clientY - state.dragStart.y;
        if (!state.dragMoved && Math.hypot(dx, dy) > 6) {
          if (state.followParty) {
            state.dragStart = {
              x: ev.clientX,
              y: ev.clientY,
              camX: state.cam.x,
              camY: state.cam.y,
            };
            dx = 0;
            dy = 0;
            setFollowParty(false);
          }
          state.dragMoved = true;
          state.cam.userMoved = true;
        }
        if (state.dragMoved) {
          state.cam.targetX = state.dragStart.camX - dx / state.cam.scale;
          state.cam.targetY = state.dragStart.camY - dy / state.cam.scale;
          state.cam.x = state.cam.targetX;
          state.cam.y = state.cam.targetY;
          wakeRenderer();
        }
      } else if (state.pointers.size === 2) {
        const [a, b] = Array.from(state.pointers.values());
        const dist = Math.hypot(b.x - a.x, b.y - a.y) || 1;
        const nextScale = manualZoomScale(state.pinchStartScale, dist / state.pinchStartDist);
        state.cam.scale = nextScale;
        state.cam.targetScale = nextScale;

        if (state.followParty) {
          if (state.cam.followLocked) {
            const party = state.partyPos.initialized
              ? state.partyPos
              : getPartyWorldPos(state.snapshot);
            if (party) {
              state.cam.x = party.x - state.cam.followOffsetX / nextScale;
              state.cam.y = party.y - state.cam.followOffsetY / nextScale;
              state.cam.targetX = state.cam.x;
              state.cam.targetY = state.cam.y;
            }
          }
          wakeRenderer();
          return;
        }

        const rect = canvas.getBoundingClientRect();
        const midX = (a.x + b.x) / 2 - rect.left;
        const midY = (a.y + b.y) / 2 - rect.top;
        state.cam.userMoved = true;

        // Keep initial world anchor locked 1:1 under the live 2-finger midpoint (pan + zoom!)
        state.cam.x = state.pinchAnchorWorld.x - (midX - rect.width / 2) / nextScale;
        state.cam.y = state.pinchAnchorWorld.y - (midY - rect.height / 2) / nextScale;
        state.cam.targetX = state.cam.x;
        state.cam.targetY = state.cam.y;
        wakeRenderer();
      }
    });

    function onPointerEnd(ev) {
      if (!state.pointers.has(ev.pointerId)) return;
      const wasSingleTap =
        state.pointers.size === 1 &&
        !state.dragMoved &&
        !state.hadMultiTouch &&
        ev.type === "pointerup";
      state.pointers.delete(ev.pointerId);

      if (state.pointers.size === 2) {
        // Recover cleanly without camera jump if a 3rd palm/edge touch lifts
        reanchorPinch();
      } else if (state.pointers.size === 1) {
        if (state.hadMultiTouch) {
          state.dragStart = null;
        } else {
          const remaining = Array.from(state.pointers.values())[0];
          state.dragStart = {
            x: remaining.x,
            y: remaining.y,
            camX: state.cam.x,
            camY: state.cam.y,
          };
        }
      } else {
        state.dragStart = null;
        state.hadMultiTouch = false;
      }

      if (wasSingleTap) {
        const now = performance.now();
        const rect = canvas.getBoundingClientRect();
        const sx = ev.clientX - rect.left;
        const sy = ev.clientY - rect.top;
        const world = screenToWorld(sx, sy);
        const hit = hitTestWorld(world.x, world.y);

        const isDoubleTap =
          now - state.lastTapTime < 300 &&
          Math.hypot(sx - state.lastTapX, sy - state.lastTapY) < 32;

        if (hit) {
          selectLocation(hit.areaId, hit.tileIndex, false);
        } else if (isDoubleTap) {
          if (state.followParty) {
            state.cam.targetScale =
              state.cam.targetScale < 1.35
                ? Math.min(2.2, state.cam.targetScale * 1.65)
                : 0.95;
            wakeRenderer();
          } else if (state.cam.targetScale < 1.15) {
            // Standard mobile map double-tap: zoom in to tapped spot if zoomed out, otherwise reset fit
            focusWorldPoint(world.x, world.y, Math.min(2.0, state.cam.targetScale * 1.9));
          } else {
            fitMapToView(false);
          }
          state.lastTapTime = 0;
          return;
        } else {
          clearSelection();
        }
        state.lastTapTime = now;
        state.lastTapX = sx;
        state.lastTapY = sy;
      }
    }

    canvas.addEventListener("pointerup", onPointerEnd);
    canvas.addEventListener("pointercancel", onPointerEnd);

    // Desktop mouse wheel zoom anchored at cursor (or party when follow is active)
    canvas.addEventListener(
      "wheel",
      (ev) => {
        ev.preventDefault();
        const factor = ev.deltaY < 0 ? 1.15 : 0.87;
        const nextScale = manualZoomScale(state.cam.targetScale, factor);
        if (state.followParty) {
          state.cam.targetScale = nextScale;
          wakeRenderer();
          return;
        }
        const rect = canvas.getBoundingClientRect();
        const sx = ev.clientX - rect.left;
        const sy = ev.clientY - rect.top;
        const before = screenToWorld(sx, sy);
        state.cam.userMoved = true;
        state.cam.targetScale = nextScale;
        const cx = rect.width / 2;
        const cy = rect.height / 2;
        state.cam.targetX = before.x - (sx - cx) / nextScale;
        state.cam.targetY = before.y - (sy - cy) / nextScale;
        wakeRenderer();
      },
      { passive: false }
    );
  }

  // =========================================================================
  // Touch Swipe-Down Dismissal for Mobile Drawer & Bottom Sheets
  // =========================================================================

  function attachSwipeDownSheet(dragNodes, sheetEl, onSwipeDown) {
    let startY = 0;
    let startX = 0;
    let startTime = 0;
    let activePointer = null;
    let dragging = false;
    let currentDy = 0;

    function onDown(ev) {
      if (window.innerWidth >= 920) return;
      if (activePointer !== null) return;
      activePointer = ev.pointerId;
      startY = ev.clientY;
      startX = ev.clientX;
      startTime = performance.now();
      dragging = false;
      currentDy = 0;
    }

    function onMove(ev) {
      if (ev.pointerId !== activePointer) return;
      const dy = ev.clientY - startY;
      const dx = ev.clientX - startX;

      if (!dragging) {
        if (Math.abs(dx) > 12 && Math.abs(dx) > Math.abs(dy)) {
          activePointer = null;
          return;
        }
        if (dy > 10 && dy > Math.abs(dx) * 1.15) {
          dragging = true;
          try {
            ev.currentTarget.setPointerCapture(ev.pointerId);
          } catch {
            // Ignore capture errors
          }
          sheetEl.style.transition = "none";
        }
      }

      if (dragging) {
        currentDy = Math.max(0, dy);
        sheetEl.style.transform = `translateY(${currentDy}px)`;
      }
    }

    function onEnd(ev) {
      if (ev.pointerId !== activePointer) return;
      activePointer = null;
      if (!dragging) return;
      dragging = false;

      const elapsed = Math.max(1, performance.now() - startTime);
      const velocity = currentDy / elapsed; // px per ms
      sheetEl.style.transition = "";
      sheetEl.style.transform = "";

      if (currentDy > 56 || velocity > 0.48) {
        onSwipeDown();
      }
    }

    for (const node of dragNodes) {
      if (!node) continue;
      node.addEventListener("pointerdown", onDown);
      node.addEventListener("pointermove", onMove);
      node.addEventListener("pointerup", onEnd);
      node.addEventListener("pointercancel", onEnd);
    }
  }

  // =========================================================================
  // UI Rendering (HUD, Alerts, Inspect Card, Drawers, Standby)
  // =========================================================================

  function applyEnvelope(envelope) {
    const wasActive = !!state.snapshot;
    state.envelope = envelope;
    const view = envelope.state;
    const active = view.status === "active";
    el.hungerBufferSep.classList.toggle("hidden", !active);
    el.hungerBufferStatus.classList.toggle("hidden", !active);
    if (!active) el.hungerBufferTip.hidePopover?.();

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

      el.bgBackdrop.style.backgroundImage = `url("/assets/bg/${encodeURIComponent(snap.dungeon_id)}")`;

      renderTopHud(snap);
      renderAlerts(snap);
      renderTargetsPanel(snap);
      renderSuppliesPanel(snap);
      renderPartyPanel(snap, envelope);

      const source = envelope.active_source;
      const dungeonKey = `${source.mode}|${source.dir || ""}|${snap.profile_label}|${snap.dungeon_id}|${snap.entrance_id}|${snap.map.width}x${snap.map.height}`;
      if (state.cam.lastDungeonKey !== dungeonKey) {
        state.cam.lastDungeonKey = dungeonKey;
        state.partyPos.initialized = false;
        state.cam.followLocked = false;
        clearSelection();
        clearAutoPlan();
        if (state.followParty) {
          const locked = lockFollowCameraImmediate();
          requestAnimationFrame(() => {
            if (state.cam.lastDungeonKey !== dungeonKey || !state.snapshot) return;
            if (state.followParty) {
              const scale = locked ? state.cam.targetScale : resolveFollowEntryScale();
              if (!lockFollowCameraImmediate(scale)) fitMapToView(true, true);
            } else if (!locked) {
              fitMapToView(true, true);
            }
          });
        } else {
          requestAnimationFrame(() => {
            if (state.cam.lastDungeonKey !== dungeonKey || !state.snapshot) return;
            if (state.followParty) {
              if (!lockFollowCameraImmediate()) fitMapToView(true, true);
            } else {
              fitMapToView(true, true);
            }
          });
        }
      } else {
        if (state.selectedAreaId) {
          selectLocation(state.selectedAreaId, state.selectedTileIndex, false);
        }
        if (state.autoPlanMode) {
          loadAutoPlan(state.autoPlanMode, false);
        }
        syncBottomSheetVisibility();
      }
    } else {
      state.snapshot = null;
      state.cam.followLocked = false;
      clearSelection();
      clearAutoPlan();
      el.standbyOverlay.classList.remove("hidden");
      el.alertStripWrap.classList.add("hidden");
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

    if (wasActive !== !!state.snapshot) syncKeepAwake();
    renderSourceModal(envelope);
    wakeRenderer();
  }

  function renderTopHud(snap) {
    el.dungeonName.textContent = snap.dungeon_name;
    el.difficultyBadge.textContent = `${snap.difficulty_name}·${snap.length_name}`;
    el.battleBadge.classList.toggle("hidden", !snap.in_battle);
    el.questType.textContent = snap.quest_type_name;
    el.roomProgress.textContent = `已探 ${snap.stats.visited_rooms}/${snap.stats.total_rooms} 房`;
    const buf = snap.hunger_room_buffer ?? 0;
    el.hungerBufferStatus.classList.toggle("buffered-hunger", buf > 0);
    el.hungerBufferStatus.textContent = buf > 0 ? `${buf} 房内不饿` : "踩到会饿";
    const tip = buf > 0
      ? `再进 ${buf} 个不同房间前，踩到饥饿点不会触发（中途折返原房不算）。`
      : "再踩到饥饿点会触发进食（4 份食物），触发后 2 房内不再饿。";
    el.hungerBufferStatus.title = tip;
    el.hungerBufferTip.textContent = tip;

    // Semantic dock badges: warm gold for key targets (crimson only on critical shortage), subtle grey for counts
    const keyTargetCount =
      snap.stats.quest_objectives.length + snap.stats.secret_locations.length;
    const hasCriticalAlert =
      Array.isArray(snap.alerts) && snap.alerts.some((a) => a.severity === "critical");
    updateBadge(el.badgeTargets, keyTargetCount);
    el.badgeTargets.classList.toggle("critical", hasCriticalAlert);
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

  function updateAlertStripOverflowCue() {
    if (!el.alertStrip || !el.alertStripWrap) return;
    const hasMoreRight =
      el.alertStrip.scrollWidth - el.alertStrip.clientWidth - el.alertStrip.scrollLeft > 6;
    el.alertStripWrap.classList.toggle("has-overflow-right", hasMoreRight);
  }

  function resolveAlertTileIndex(snap, alert) {
    if (!alert || !alert.target_area) return 0;
    const area = snap.map.areas[alert.target_area];
    if (!area || !area.tiles || area.tiles.length === 0) return 0;

    if (alert.target_tile_key) {
      return findTileIndexByKey(area, alert.target_tile_key);
    }
    // Fallback if target_tile_key is absent: find first notable non-doorway tile in corridor
    if (area.kind === "corridor") {
      const notableIdx = area.tiles.findIndex(
        (t) => t.content !== "empty" || Boolean(t.curio)
      );
      if (notableIdx >= 0) return notableIdx;
    }
    return 0;
  }

  function renderAlerts(snap) {
    if (!snap.alerts || snap.alerts.length === 0) {
      el.alertStripWrap.classList.add("hidden");
      el.alertStrip.innerHTML = "";
      return;
    }

    el.alertStripWrap.classList.remove("hidden");
    el.alertStrip.innerHTML = snap.alerts
      .map((a, idx) => {
        const prefix = a.severity === "critical" ? "⚠" : a.severity === "warning" ? "!" : "★";
        const chipLabel = a.short_message || a.message;
        return `<button class="alert-chip ${a.severity}" type="button" data-alert-idx="${idx}" title="${escapeHtml(a.message)}"><span>${prefix}</span><span>${escapeHtml(chipLabel)}</span></button>`;
      })
      .join("");

    el.alertStrip.querySelectorAll(".alert-chip").forEach((btn) => {
      btn.addEventListener("click", () => {
        const alert = snap.alerts[Number(btn.dataset.alertIdx)];
        if (alert && alert.target_area) {
          const tileIdx = resolveAlertTileIndex(snap, alert);
          selectLocation(alert.target_area, tileIdx, true);
        }
      });
    });

    requestAnimationFrame(updateAlertStripOverflowCue);
  }

  function renderInspectCard() {
    const snap = state.snapshot;
    if (!snap || !state.selectedAreaId) {
      syncBottomSheetVisibility();
      return;
    }

    const area = snap.map.areas[state.selectedAreaId];
    if (!area) {
      state.selectedAreaId = null;
      syncBottomSheetVisibility();
      return;
    }

    const tile = area.tiles[state.selectedTileIndex] || area.tiles[0];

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

    if (area.kind === "room") {
      el.inspectSub.textContent = tile ? contentLabel(tile.content) : "";
    } else {
      const label = isBufferedHungerTile(tile) ? "饥饿点 (暂不触发)" : contentLabel(tile?.content);
      el.inspectSub.textContent = tile
        ? `第 ${state.selectedTileIndex + 1}/${area.tiles.length} 格 · ${label}`
        : "";
    }

    renderInspectRoute();

    const parts = [];

    // Screen-direction-aware corridor tile strip + clickable endpoint room pills
    if (area.kind === "corridor" && area.tiles.length > 0) {
      const firstScreen = worldToScreen(
        tileWorldCenter(area.tiles[0]).x,
        tileWorldCenter(area.tiles[0]).y
      );
      const lastScreen = worldToScreen(
        tileWorldCenter(area.tiles[area.tiles.length - 1]).x,
        tileWorldCenter(area.tiles[area.tiles.length - 1]).y
      );
      const reverseVisualOrder = lastScreen.x < firstScreen.x - 8;

      const indices = area.tiles.map((_, idx) => idx);
      if (reverseVisualOrder) indices.reverse();

      const endA = area.endpoints ? area.endpoints[0] : null;
      const endB = area.endpoints ? area.endpoints[1] : null;
      const leftRoomId = reverseVisualOrder ? endB : endA;
      const rightRoomId = reverseVisualOrder ? endA : endB;

      const leftTag =
        leftRoomId && snap.map.areas[leftRoomId]
          ? `<button class="corridor-end-tag" type="button" data-jump-area="${escapeHtml(leftRoomId)}">房${escapeHtml(shortRoomId(leftRoomId))}</button>`
          : "";
      const rightTag =
        rightRoomId && snap.map.areas[rightRoomId]
          ? `<button class="corridor-end-tag" type="button" data-jump-area="${escapeHtml(rightRoomId)}">房${escapeHtml(shortRoomId(rightRoomId))}</button>`
          : "";

      const chips = indices
        .map((idx) => {
          const t = area.tiles[idx];
          const marker = resolveCorridorMarker(t);
          const imgName = marker || (t.knowledge === "visited" ? "hall_clear" : "hall_dim");
          const sel = idx === state.selectedTileIndex ? "selected" : "";
          const isPartyTile = idx === partyVecIdx;
          const partyCls = isPartyTile ? "party" : "";
          const hungerCls = isBufferedHungerTile(t) ? "buffered-hunger" : "";
          const baseLabel =
            t.door_to && !marker
              ? `门→${shortRoomId(t.door_to)}`
              : marker
                ? shortContentLabel(t)
                : `${idx + 1}`;
          const label = isPartyTile ? `⚑ ${baseLabel}` : baseLabel;
          return `<button class="tile-chip ${sel} ${partyCls} ${hungerCls}" type="button" data-tile-idx="${idx}"><img src="/assets/map/${imgName}" alt="" /><span>${escapeHtml(label)}</span></button>`;
        })
        .join("");
      parts.push(`<div class="corridor-strip">${leftTag}${chips}${rightTag}</div>`);
    }

    const isBattleTile = Boolean(tile && hasBattleContent(tile.content));
    if (isBattleTile) {
      parts.push(renderEncounterCardHtml(tile, area));
    }

    if (tile && tile.curio) {
      parts.push(renderCurioCardHtml(tile.curio, area.id, state.selectedTileIndex));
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
      const risk = tile.hunger_risk;
      const buffered = isBufferedHungerTile(tile);
      const buf = snap.hunger_room_buffer ?? 0;
      const badge = buffered ? "暂不触发" : `会触发 · 4 份${foodName}`;
      const tone = buffered ? "ok" : food >= 4 ? "caution" : "danger";
      let tip;
      if (buffered) {
        tip = "现在直接走过去不会触发；但此点不会消失，后面多过几个房间再回来仍会触发。";
      } else if (buf > 0 && risk) {
        tip = `走到这里要过 ${risk.min_rooms_to_reach} 个房间，到时已过免饿期，踩中会触发进食（4 份${foodName}）。`;
      } else {
        tip = `踩中会触发全队进食（需 4 份${foodName}）；触发后 2 房内不再触发，但此点不会消失。`;
      }
      parts.push(`
        <div class="curio-card">
          <div class="curio-supply-thumb"><img src="/assets/supply/food" alt="${escapeHtml(foodName)}" /></div>
          <div class="curio-info">
            <div class="curio-name-row"><span class="curio-name">${buffered ? "饥饿点" : "饥饿检定"}</span><span class="risk-badge ${tone}">${escapeHtml(badge)}</span></div>
            <div class="curio-tip">${escapeHtml(tip)}</div>
            <div class="supply-match-row">
              <span class="supply-match-pill ${food >= 4 ? "have" : "missing"}">
                ${food >= 4 ? `✓ 背包${escapeHtml(foodName)} ×${food}` : `✗ ${escapeHtml(foodName)}不足 (仅剩 ${food})`}
              </span>
            </div>
          </div>
        </div>
      `);
    } else if (tile && tile.content === "secret_entrance") {
      const secId = tile.door_to || "";
      parts.push(`
        <div class="curio-card risk-quest">
          <div class="curio-info">
            <div class="curio-name-row"><span class="curio-name">隐藏房间入口</span><span class="risk-badge quest">★ 密门</span></div>
            <div class="curio-tip">抵达此格按 W / ↑ 键可进入隐藏房间。</div>
            <div class="supply-match-row">
              ${secId ? `<button class="dd-btn" style="height:30px;font-size:12px;padding:0 10px" type="button" data-jump-area="${escapeHtml(secId)}">查看隐藏房 ›</button>` : ""}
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

    el.inspectBody.querySelectorAll(".tile-chip").forEach((btn) => {
      btn.addEventListener("click", () => {
        selectLocation(area.id, Number(btn.dataset.tileIdx), false);
      });
    });

    el.inspectBody.querySelectorAll("[data-jump-area]").forEach((btn) => {
      btn.addEventListener("click", () => {
        selectLocation(btn.dataset.jumpArea, 0, true);
      });
    });

    // Auto-scroll selected corridor tile chip to center of horizontal strip
    const strip = el.inspectBody.querySelector(".corridor-strip");
    const activeChip = strip ? strip.querySelector(".tile-chip.selected") : null;
    if (strip && activeChip) {
      requestAnimationFrame(() => {
        const targetLeft =
          activeChip.offsetLeft - strip.clientWidth / 2 + activeChip.offsetWidth / 2;
        strip.scrollLeft = Math.max(0, targetLeft);
      });
    }
  }

  function appendHungerPills(pills, route) {
    const checks = route.hunger_checks ?? 0;
    const skipped = route.buffered_hunger_passes ?? 0;
    if (checks > 0) {
      const tone = checks * 4 > supplyStock("food") ? "danger" : "";
      pills.push(`<span class="route-pill ${tone}">饥饿 ${checks} 次</span>`);
    }
    if (skipped > 0) {
      pills.push(`<span class="route-pill ok">免饿跳过 ${skipped} 处</span>`);
    }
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
    appendHungerPills(pills, route);
    if (route.battles === 0 && route.obstacles === 0 && route.traps === 0 &&
        route.hunger_checks === 0 && !route.buffered_hunger_passes) {
      pills.push(`<span class="route-pill ok">✓ 沿途安全</span>`);
    }
    el.inspectRoute.innerHTML = pills.join("");
    el.inspectRoute.classList.remove("hidden");
  }

  function encounterFormation(enc) {
    if (Array.isArray(enc?.formation) && enc.formation.length) return enc.formation;

    // Older snapshots only grouped enemies by name, without rank sizes.
    const formation = [];
    for (const group of enc?.enemies || []) {
      for (let i = 0; i < (group.count ?? 1) && formation.length < 4; i++) {
        const rank = formation.length + 1;
        formation.push({ ...group, rank_start: rank, rank_end: rank, size: 1 });
      }
    }
    return formation;
  }

  function renderFormationHtml(formation) {
    const slots = [];
    for (let rank = 1; rank <= 4; rank++) {
      const enemy = formation.find((entry) => entry.rank_start === rank);
      if (
        !enemy ||
        !Number.isInteger(enemy.size) ||
        enemy.size < 1 ||
        enemy.rank_end !== rank + enemy.size - 1 ||
        enemy.rank_end > 4
      ) {
        slots.push(`
          <span class="formation-slot formation-empty">
            <span class="formation-rank">${rank}</span>
            <span>空位</span>
          </span>`);
        continue;
      }
      const { size, rank_end: end } = enemy;
      const badge = size === 1 ? rank : `${rank}-${end}`;
      const spriteId = enemy.sprite_id || enemy.id;
      const name = escapeHtml(enemy.name || spriteId);
      slots.push(`
        <span class="formation-slot" style="grid-column: span ${size}">
          <span class="formation-rank">${badge}</span>
          <dd-monster class="formation-sprite" data-phase="${rank}">
            <img src="/assets/monster/${encodeURIComponent(spriteId)}" alt="${name}" loading="lazy" />
          </dd-monster>
          <span class="formation-name" title="${name}">${name}</span>
        </span>`);
      rank = end;
    }
    return `<span class="formation-grid">${slots.join("")}</span>`;
  }

  function renderEnemyCount(formation) {
    return formation.length
      ? `<span class="encounter-count-pill">${formation.length} 敌</span>`
      : "";
  }

  function renderEncounterCardHtml(tile, area) {
    const isBoss = isBossTile(tile);
    const enc = tile.encounter;
    const iconName = isBoss
      ? "room_boss"
      : area && area.kind === "room"
        ? "room_battle"
        : "marker_battle";
    const typeLabel = encounterTypeLabel(enc, area, isBoss);
    const formation = encounterFormation(enc);

    let bodyHtml;
    if (formation.length) {
      bodyHtml = renderFormationHtml(formation);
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

    return `
      <div class="curio-card risk-danger encounter-card">
        <div class="curio-name-row encounter-header">
          <img src="/assets/map/${iconName}" alt="" />
          <span class="curio-name">${isBoss ? "区域 Boss 战阵容" : "预计敌方阵容"}</span>
          <span class="risk-badge danger">${escapeHtml(typeLabel)}</span>
          ${renderEnemyCount(formation)}
          ${formation.length ? '<span class="formation-direction">前排 1 → 4 后排</span>' : ""}
        </div>
        ${bodyHtml}
      </div>
    `;
  }

  function findPlannedCurioAction(areaId, tileIndex) {
    // A new snapshot can arrive while the replacement plan is still loading.
    if (state.autoPlanVersion !== state.envelope?.version) return null;
    const waypoint = state.autoPlan?.waypoints.find(
      (wp) => wp.area_id === areaId && wp.tile_index === tileIndex && wp.planned_curio_action
    );
    return waypoint?.planned_curio_action;
  }

  function isBareTrigger(opt) {
    return !opt.supply_id && !opt.supply_name;
  }

  function curioTriggerLabel(opt) {
    return opt.supply_name || opt.supply_id || "徒手";
  }

  function matchesPlannedAction(opt, action, isQuest, hasExplicitBare) {
    if (action?.type === "supply") return opt.supply_id === action.supply_id;
    if (action?.type === "bare") {
      return isBareTrigger(opt) || (isQuest && !hasExplicitBare && !opt.supply_id);
    }
    return false;
  }

  function renderCurioCardHtml(curio, areaId, tileIndex) {
    const options = curio.interactions;
    const action = findPlannedCurioAction(areaId, tileIndex);
    const hasExplicitBare = options.some(isBareTrigger);
    const plannedIndex = options.findIndex((opt) =>
      matchesPlannedAction(opt, action, curio.is_quest, hasExplicitBare)
    );
    const rows = options.map((opt, index) => {
      const icon = opt.supply_id
        ? `<img class="curio-opt-ico" src="/assets/supply/${encodeURIComponent(opt.supply_id)}" alt="" />`
        : "";
      const outcomes = opt.outcomes
        .map(({ text, tone }) => `<div class="curio-outcome ${escapeHtml(tone)}">${escapeHtml(text)}</div>`)
        .join("");
      return `
        <tr class="curio-option${index === plannedIndex ? " plan-highlighted" : ""}">
          <th scope="row" class="curio-opt-trigger">${icon}<span>${escapeHtml(curioTriggerLabel(opt))}</span></th>
          <td class="curio-opt-outcomes">${outcomes}</td>
        </tr>`;
    });
    const accent = getPlanModeMeta(state.autoPlan?.mode).badgeFill;
    const note = curio.note || (options.length ? "" : "暂无交互记录");

    return `
      <div class="curio-card">
        <div class="curio-info">
          <div class="curio-name-row">
            <span class="curio-name">${escapeHtml(curio.name)}</span>
            ${curio.is_quest ? '<span class="risk-badge quest">任务</span>' : ""}
          </div>
          ${curio.description ? `<div class="curio-desc">${escapeHtml(curio.description)}</div>` : ""}
          ${rows.length ? `<table class="curio-interactions" style="--plan-accent: ${accent}"><tbody>${rows.join("")}</tbody></table>` : ""}
          ${note ? `<div class="curio-note">${escapeHtml(note)}</div>` : ""}
        </div>
      </div>
    `;
  }

  function shortContentLabel(tile) {
    if (isBossTile(tile)) return "Boss 战";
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
        return isBufferedHungerTile(tile) ? "饥饿(免)" : "饥饿";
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
            <span>✦ 自动寻路策略</span>
            <span class="section-count">按实时位置自动规划</span>
          </div>
          <div class="drawer-plan-card">
            <div class="drawer-plan-seg" role="group" aria-label="自动选择寻路逻辑">
              <button class="drawer-seg-btn fastest ${state.autoPlanMode === "fastest_quest" ? "active" : ""}" type="button" data-plan-mode="fastest_quest">
                <span>⚡</span><span>速通撤离</span>
              </button>
              <button class="drawer-seg-btn profit ${state.autoPlanMode === "safe_max_profit" ? "active" : ""}" type="button" data-plan-mode="safe_max_profit">
                <span>🛡</span><span>潜行搜刮</span>
              </button>
              <button class="drawer-seg-btn bounty ${state.autoPlanMode === "bounty_raid" ? "active" : ""}" type="button" data-plan-mode="bounty_raid">
                <span>⚔</span><span>赏金攻坚</span>
              </button>
            </div>
            <div id="drawerPlanCaption" class="drawer-plan-caption">${escapeHtml(drawerPlanCaptionText(state.autoPlanMode))}</div>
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
          const formation = grp.isBattleGroup || item.category === "boss"
            ? encounterFormation(tile?.encounter)
            : [];
          if (formation.length) {
            const location = formatBattleTargetSubtitle(area, tile, tileIdx);
            return `
              <button class="target-row encounter-target" type="button" data-area="${escapeHtml(item.area_id)}" data-tile="${tileIdx}">
                <img class="target-row-icon" src="/assets/map/${icon}" alt="" />
                <span class="target-row-title wrap-lineup">${escapeHtml(location)}</span>
                ${renderEnemyCount(formation)}
                <span class="target-row-arrow">定位 ›</span>
                ${renderFormationHtml(formation)}
              </button>
            `;
          }
          const cleanTitle = grp.isBattleGroup
            ? formatBattleTargetTitle(item, tile)
            : formatTargetTitle(item, area, tile);
          const cleanSub = grp.isBattleGroup
            ? formatBattleTargetSubtitle(area, tile, tileIdx)
            : formatTargetSubtitle(area, tileIdx);
          const hungerCls = isBufferedHungerTile(tile) ? " buffered-hunger" : "";
          const titleClass = grp.isBattleGroup || item.category === "hunger"
            ? "target-row-title wrap-lineup"
            : "target-row-title";
          return `
            <button class="target-row${hungerCls}" type="button" data-area="${escapeHtml(item.area_id)}" data-tile="${tileIdx}">
              <img class="target-row-icon" src="/assets/map/${icon}" alt="" />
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
            const triggers = c.interactions.map(curioTriggerLabel).join(" / ") || "暂无交互记录";
            const icon = c.is_quest ? "marker_secret" : "marker_curio";
            const locLabel =
              area.kind === "corridor"
                ? `${areaDisplayName(area)} · 第${idx + 1}格`
                : areaDisplayName(area);
            return `
              <button class="target-row" type="button" data-area="${escapeHtml(area.id)}" data-tile="${idx}">
                <img class="target-row-icon" src="/assets/map/${icon}" alt="" />
                <div class="target-row-main">
                  <div class="target-row-title">${escapeHtml(c.name)} · ${escapeHtml(locLabel)}</div>
                  <div class="target-row-sub">${escapeHtml(triggers)}</div>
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
          const maxHp =
            h.max_hp != null
              ? Math.max(Math.round(h.max_hp), hp ?? 0, 1)
              : hp != null
                ? Math.max(hp, 32)
                : null;
          const stress = h.stress != null ? Math.round(h.stress) : 0;
          const stressPct = Math.max(0, Math.min(100, (stress / 200) * 100));
          const hpPct =
            hp != null && maxHp
              ? Math.max(4, Math.min(100, (hp / maxHp) * 100))
              : 100;
          const hpText =
            hp != null
              ? h.max_hp != null
                ? `${hp}/${maxHp}`
                : String(hp)
              : "--";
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
                    <span class="stat-bar-val">${hpText}</span>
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
          <div class="source-item-sub">遗迹 Lv.3 中型收集任务（含隐藏房、跛行者祭坛与完整 4 人小队）</div>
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
    if (item.category !== "boss" && tile && tile.curio) {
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
        return area && area.is_secret ? "隐藏宝箱" : "隐藏房间密门入口";
      case "obstacle":
        return "走廊障碍物 (需要铲子)";
      case "hunger":
        return isBufferedHungerTile(tile)
          ? "饥饿点 · 暂不触发"
          : "饥饿检定 · 会触发 (需 4 份食物)";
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
    closePlanMenu();
    state.activePanel = panelName;
    state.drawerOpen = true;
    syncDrawerPanels();
    el.sideDrawer.classList.add("open");
    el.drawerBackdrop.classList.remove("hidden");
    wakeRenderer();
  }

  function closeDrawer() {
    state.drawerOpen = false;
    el.sideDrawer.classList.remove("open");
    el.drawerBackdrop.classList.add("hidden");
    document.querySelectorAll(".dock-btn").forEach((b) => b.classList.remove("active"));
    wakeRenderer();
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
    el.inspectBackToPlan.addEventListener("click", clearSelection);

    el.planLauncherBtn.addEventListener("click", togglePlanMenu);
    el.planStrategyTrigger.addEventListener("click", togglePlanMenu);
    el.planMenuClose.addEventListener("click", closePlanMenu);
    el.planMenuBackdrop.addEventListener("click", closePlanMenu);
    el.planMenuDisable.addEventListener("click", clearAutoPlan);
    el.planMenu.querySelectorAll("[data-plan-option]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const mode = btn.dataset.planOption;
        closePlanMenu();
        loadAutoPlan(mode, true);
      });
    });
    document.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape" && state.planMenuOpen) {
        closePlanMenu();
      }
    });
    el.planClose.addEventListener("click", clearAutoPlan);
    el.planMinimize.addEventListener("click", () => {
      state.planMinimized = !state.planMinimized;
      if (state.planMinimized) state.planExpanded = false;
      renderAutoPlanCard();
    });
    el.planToggleSteps.addEventListener("click", () => {
      state.planMinimized = false;
      state.planExpanded = !state.planExpanded;
      renderAutoPlanCard();
    });

    el.btnCenterParty.addEventListener("click", () => {
      const p = getPartyWorldPos(state.snapshot);
      if (!p) return;
      if (state.followParty) {
        if (state.cam.targetScale < 1.15) {
          state.cam.targetScale = 1.35;
        }
        wakeRenderer();
        return;
      }
      focusWorldPoint(p.x, p.y, 1.35);
    });

    el.btnFitMap.addEventListener("click", () => {
      if (state.followParty) {
        setFollowParty(false);
      }
      fitMapToView(false);
    });

    el.btnZoomIn.addEventListener("click", () => {
      if (!state.followParty) state.cam.userMoved = true;
      state.cam.targetScale = manualZoomScale(state.cam.targetScale, 1.28);
      wakeRenderer();
    });

    el.btnZoomOut.addEventListener("click", () => {
      if (!state.followParty) state.cam.userMoved = true;
      state.cam.targetScale = manualZoomScale(state.cam.targetScale, 0.78);
      wakeRenderer();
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

    if (el.alertStrip) {
      el.alertStrip.addEventListener("scroll", updateAlertStripOverflowCue, {
        passive: true,
      });
    }

    // Touch swipe-down gestures on all mobile bottom sheets
    attachSwipeDownSheet([el.drawerDragZone], el.sideDrawer, closeDrawer);
    attachSwipeDownSheet(
      [el.inspectDragHandle, el.inspectHeader],
      el.inspectCard,
      clearSelection
    );
    attachSwipeDownSheet(
      [el.planDragHandle, el.planHeader],
      el.planCard,
      () => {
        if (state.planExpanded) {
          state.planExpanded = false;
        } else {
          state.planMinimized = true;
        }
        renderAutoPlanCard();
      }
    );

    document.addEventListener("visibilitychange", () => {
      if (!document.hidden) wakeRenderer();
    });

    const onViewportResize = () => {
      resizeCanvas();
      syncFloatingControlsAndInsets();
      updateAlertStripOverflowCue();
      if (state.followParty && state.snapshot) {
        if (state.cam.followLocked) {
          alignFollowOffsetImmediate();
        }
        wakeRenderer();
      } else if (state.snapshot && !state.cam.userMoved) {
        fitMapToView(true);
      } else {
        wakeRenderer();
      }
    };
    window.addEventListener("resize", onViewportResize);

    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver(() => {
        syncFloatingControlsAndInsets();
        updateAlertStripOverflowCue();
        wakeRenderer();
      });
      for (const node of [
        el.mapStage, el.canvas, el.topHud, el.alertStripWrap, el.bottomDock,
        el.inspectCard, el.planCard, el.planWidget, el.planMenu, el.sideDrawer, el.mapControls,
      ]) {
        ro.observe(node, { box: "border-box" });
      }
    }
  }

  // =========================================================================
  // Live WebSocket Sync + Initial HTTP Fetch
  // =========================================================================

  async function applyHttpEnvelope(res) {
    if (!res.ok) return;
    const envelope = await res.json();
    // The WebSocket may have already delivered a newer source or snapshot.
    if (!state.envelope || envelope.version > state.envelope.version) {
      applyEnvelope(envelope);
    }
  }

  async function switchSource(payload) {
    try {
      const res = await fetch("/api/source", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      await applyHttpEnvelope(res);
    } catch {
      // Handled by WS reconnect
    }
  }

  async function fetchInitialState() {
    try {
      const res = await fetch("/api/state", { cache: "no-store" });
      await applyHttpEnvelope(res);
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
  const setFollowParty = setupFollowParty();
  const syncKeepAwake = setupKeepAwake();
  setupCanvasGestures();
  setupUiControls();
  fetchInitialState();
  connectWebSocket();
  requestAnimationFrame(renderFrame);
})();
