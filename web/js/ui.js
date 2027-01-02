// Unified Tactical UI: Top HUD, 1-Tap Route Bars, Single Mobile Bottom Sheet /
// Docked Desktop Sidebar (Inspect, Route, Intel, Pack, Party), & Modals.

import { worldToScreen } from "./camera.js";
import {
  ENCOUNTER_KIND_LABELS,
  KNOWLEDGE_LABELS,
  PLAN_MODES,
  areaDisplayName,
  collectIntelGroups,
  contentLabel,
  encounterSummary,
  escapeHtml,
  formatTileLocation,
  getPlanView,
  hasBattleContent,
  hungerBuffer,
  isDesktopViewport,
  markerOpacity,
  resolveCorridorMarker,
  resolveRoomSprites,
  shortRoomId,
  store,
  supplyName,
  supplyStock,
  tileWorldCenter,
  wakeCanvas,
} from "./store.js";

export const els = {
  backdrop: document.getElementById("backdrop"),
  mapStage: document.getElementById("mapStage"),
  canvas: document.getElementById("mapCanvas"),
  topHud: document.getElementById("topHud"),
  dungeonName: document.getElementById("dungeonName"),
  difficultyPill: document.getElementById("difficultyPill"),
  battlePill: document.getElementById("battlePill"),
  questName: document.getElementById("questName"),
  roomProgress: document.getElementById("roomProgress"),
  sourceBtn: document.getElementById("sourceBtn"),
  syncDot: document.getElementById("syncDot"),
  sourceLabel: document.getElementById("sourceLabel"),
  alertStripWrap: document.getElementById("alertStripWrap"),
  alertStrip: document.getElementById("alertStrip"),

  toolRail: document.getElementById("toolRail"),
  btnLocate: document.getElementById("btnLocate"),
  btnFollow: document.getElementById("btnFollow"),
  btnFit: document.getElementById("btnFit"),
  btnAwake: document.getElementById("btnAwake"),
  btnLegend: document.getElementById("btnLegend"),
  toolToast: document.getElementById("toolToast"),

  standbyOverlay: document.getElementById("standbyOverlay"),
  standbyTitle: document.getElementById("standbyTitle"),
  standbyDesc: document.getElementById("standbyDesc"),
  standbyMeta: document.getElementById("standbyMeta"),
  standbyDemoBtn: document.getElementById("standbyDemoBtn"),
  standbyRefreshBtn: document.getElementById("standbyRefreshBtn"),

  mobileChrome: document.getElementById("mobileChrome"),
  mobileRouteBar: document.getElementById("mobileRouteBar"),
  mobileRouteSummary: document.getElementById("mobileRouteSummary"),
  mobileDock: document.getElementById("mobileDock"),
  badgeIntel: document.getElementById("badgeIntel"),
  badgePack: document.getElementById("badgePack"),
  badgeParty: document.getElementById("badgeParty"),

  sheetBackdrop: document.getElementById("sheetBackdrop"),
  sidePanel: document.getElementById("sidePanel"),
  desktopRouteBox: document.getElementById("desktopRouteBox"),
  desktopRouteHint: document.getElementById("desktopRouteHint"),
  desktopRouteOverview: document.getElementById("desktopRouteOverview"),
  panelDragZone: document.getElementById("panelDragZone"),
  sheetTitleGroup: document.getElementById("sheetTitleGroup"),
  sheetCloseBtn: document.getElementById("sheetCloseBtn"),
  tabInspectDot: document.getElementById("tabInspectDot"),
  tabRouteCount: document.getElementById("tabRouteCount"),
  panelBody: document.getElementById("panelBody"),

  legendModal: document.getElementById("legendModal"),
  legendClose: document.getElementById("legendClose"),
  sourceModal: document.getElementById("sourceModal"),
  sourceClose: document.getElementById("sourceClose"),
  sourceList: document.getElementById("sourceList"),
};

let toastTimer = 0;

export function showToolToast(message, sticky = false) {
  clearTimeout(toastTimer);
  if (!message) {
    els.toolToast.textContent = "";
    els.toolToast.classList.add("hidden");
    return;
  }
  els.toolToast.textContent = message;
  els.toolToast.classList.remove("hidden");
  if (!sticky) {
    toastTimer = setTimeout(() => {
      els.toolToast.classList.add("hidden");
    }, 2200);
  }
}

export function syncSyncBadge() {
  const src = store.frame?.source;
  if (!src) return;
  if (src.mode === "demo") {
    els.sourceLabel.textContent = "DEMO";
    els.syncDot.className = "sync-dot demo";
  } else if (src.mode === "profile") {
    els.sourceLabel.textContent = src.label.split(" ")[0] || "存档";
    els.syncDot.className = store.wsConnected ? "sync-dot live" : "sync-dot connecting";
  } else {
    els.sourceLabel.textContent = "无存档";
    els.syncDot.className = "sync-dot offline";
  }
}

export function renderHudAndStandby({ onJumpPos }) {
  syncSyncBadge();
  const frame = store.frame;
  if (!frame) return;
  const status = frame.status;

  if (status.kind === "active") {
    const exp = status.expedition;
    els.standbyOverlay.classList.add("hidden");
    els.mobileRouteBar.classList.remove("hidden");
    els.backdrop.style.backgroundImage = `url("/assets/backdrop/${encodeURIComponent(exp.dungeon.id)}")`;

    els.dungeonName.textContent = exp.dungeon.name;
    els.difficultyPill.textContent = `${exp.difficulty.name}·${exp.length.name}`;
    els.battlePill.classList.toggle("hidden", !exp.in_battle);
    els.questName.textContent = exp.quest.name;
    els.roomProgress.textContent = `已探 ${exp.progress.visited}/${exp.progress.total} 房`;

    const intel = collectIntelGroups(exp);
    const hasCritical = exp.alerts.some((a) => a.severity === "critical");
    setBadge(els.badgeIntel, intel.keyCount, hasCritical ? "crimson" : "gold");
    setBadge(els.badgePack, Object.keys(exp.supplies || {}).length, "muted");
    setBadge(els.badgeParty, exp.party.length, "muted");

    renderAlerts(exp, onJumpPos);
  } else {
    els.standbyOverlay.classList.remove("hidden");
    els.mobileRouteBar.classList.add("hidden");
    els.alertStripWrap.classList.add("hidden");
    els.battlePill.classList.add("hidden");
    els.backdrop.style.backgroundImage = `url("/assets/backdrop/town")`;

    setBadge(els.badgeIntel, 0);
    setBadge(els.badgePack, 0);
    setBadge(els.badgeParty, 0);

    if (status.kind === "in_town") {
      els.dungeonName.textContent = "哈姆雷特 · Hamlet";
      els.difficultyPill.textContent = "城镇休整";
      els.questName.textContent = "静默监听中";
      els.roomProgress.textContent = status.profile_label;
      els.standbyTitle.textContent = "队伍正在城镇休整";
      els.standbyDesc.textContent =
        "已在后台实时监听存档变化。整顿好补给并开启远征后，本页将瞬间切入全图透视。";
      els.standbyMeta.textContent = `监听存档: ${status.profile_label}`;
    } else if (status.kind === "sync_error") {
      els.dungeonName.textContent = "存档同步异常";
      els.difficultyPill.textContent = "重试中";
      els.questName.textContent = "等待重试";
      els.roomProgress.textContent = "";
      els.standbyTitle.textContent = "存档解析遇到异常";
      els.standbyDesc.textContent = status.message || "存档可能正在写入，稍后自动重试。";
      els.standbyMeta.textContent = status.profile_label || "";
    } else {
      els.dungeonName.textContent = "暗黑地牢 · 地图透视";
      els.difficultyPill.textContent = "待命";
      els.questName.textContent = "等待检测存档";
      els.roomProgress.textContent = "";
      els.standbyTitle.textContent = "暂未检测到远征存档";
      els.standbyDesc.textContent = status.message;
      els.standbyMeta.textContent = "";
    }
  }
}

function setBadge(node, count, tone = "muted") {
  if (!node) return;
  if (count > 0) {
    node.textContent = String(count);
    node.dataset.tone = tone;
    node.classList.remove("hidden");
  } else {
    node.classList.add("hidden");
  }
}

function renderAlerts(exp, onJumpPos) {
  if (!exp.alerts?.length) {
    els.alertStripWrap.classList.add("hidden");
    els.alertStrip.innerHTML = "";
    return;
  }
  els.alertStripWrap.classList.remove("hidden");
  els.alertStrip.innerHTML = exp.alerts
    .map((a, idx) => {
      const glyph = a.severity === "critical" ? "⚠" : a.severity === "warning" ? "!" : "★";
      const tone = a.severity === "critical" ? "crimson" : a.severity === "warning" ? "amber" : "gold";
      return `<button class="chip alert-chip" data-tone="${tone}" type="button" data-alert-idx="${idx}" title="${escapeHtml(a.detail)}"><span>${glyph}</span><span>${escapeHtml(a.chip)}</span></button>`;
    })
    .join("");

  els.alertStrip.querySelectorAll("[data-alert-idx]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const alert = exp.alerts[Number(btn.dataset.alertIdx)];
      if (alert?.target) onJumpPos(alert.target);
    });
  });

  requestAnimationFrame(updateAlertOverflowMask);
}

export function updateAlertOverflowMask() {
  if (!els.alertStrip || !els.alertStripWrap) return;
  const more = els.alertStrip.scrollWidth - els.alertStrip.clientWidth - els.alertStrip.scrollLeft > 6;
  els.alertStripWrap.classList.toggle("has-overflow", more);
}

// ============================================================================
// 1-Tap Route Bar & Panel Synchronization
// ============================================================================

export function renderRouteControls() {
  const mode = store.planMode;
  const exp = store.expedition;
  const view = exp && store.plan ? getPlanView(exp, store.plan) : null;

  if (mode) {
    els.sidePanel.dataset.plan = mode;
    els.mobileRouteBar.dataset.plan = mode;
  } else {
    delete els.sidePanel.dataset.plan;
    delete els.mobileRouteBar.dataset.plan;
  }

  document.querySelectorAll("[data-plan-btn]").forEach((btn) => {
    const active = btn.dataset.planBtn === mode;
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-pressed", String(active));
  });

  // Tab badges
  els.tabInspectDot.classList.toggle("hidden", !store.selection);
  if (view && view.actions.length > 0) {
    els.tabRouteCount.textContent = String(view.actions.length);
    els.tabRouteCount.classList.remove("hidden");
  } else {
    els.tabRouteCount.classList.add("hidden");
  }

  // Mobile compact route summary button
  if (!exp || !mode) {
    els.mobileRouteSummary.classList.add("hidden");
  } else if (!view) {
    els.mobileRouteSummary.textContent = "规划中…";
    els.mobileRouteSummary.classList.remove("hidden");
  } else {
    const label =
      view.steps === 0 && view.actions.length === 0
        ? "无需移动"
        : `${view.steps}步 · ${view.battles}战${view.actions.length ? ` · 行动${view.actions.length} ▴` : ""}`;
    els.mobileRouteSummary.textContent = label;
    els.mobileRouteSummary.classList.remove("hidden");
  }

  // Desktop route box overview
  if (!exp || !mode) {
    els.desktopRouteHint.textContent = "点击开启路线，再次点击关闭";
    els.desktopRouteOverview.classList.add("hidden");
    els.desktopRouteOverview.innerHTML = "";
  } else {
    const meta = PLAN_MODES[mode];
    els.desktopRouteHint.textContent = meta.tagline;
    if (view) {
      els.desktopRouteOverview.innerHTML = renderPlanMetricsHtml(exp, view, true);
      els.desktopRouteOverview.classList.remove("hidden");
      const openStepsBtn = els.desktopRouteOverview.querySelector("[data-open-route-tab]");
      if (openStepsBtn) {
        openStepsBtn.addEventListener("click", () => {
          store.activeTab = "route";
          syncPanelShell();
          renderPanelBody(lastPanelCallbacks);
        });
      }
    } else {
      els.desktopRouteOverview.innerHTML = `<span class="chip" data-tone="muted">计算路线中…</span>`;
      els.desktopRouteOverview.classList.remove("hidden");
    }
  }
}

function renderPlanMetricsHtml(exp, view, includeStepsLink = false) {
  const pills = [];
  if (view.steps === 0 && view.actions.length === 0) {
    pills.push(`<span class="chip" data-tone="ok">无需移动</span>`);
  } else {
    pills.push(`<span class="chip" data-tone="muted">${view.steps} 步</span>`);
    if (view.backtrackSteps > 0) {
      pills.push(`<span class="chip" data-tone="amber">折返 ${view.backtrackSteps}</span>`);
    }
    pills.push(`<span class="chip" data-tone="${view.battles ? "crimson" : "ok"}">${view.battles} 战</span>`);
    if (view.obstacles > 0) {
      const short = view.obstacles > supplyStock(exp, "shovel");
      pills.push(`<span class="chip" data-tone="${short ? "crimson" : "ok"}">${view.obstacles} 障碍</span>`);
    }
    if (view.unscoutedTraps > 0) {
      pills.push(`<span class="chip" data-tone="crimson">${view.unscoutedTraps} 未探陷阱</span>`);
    }
    if (view.scoutedTraps > 0) {
      pills.push(`<span class="chip" data-tone="ok">${view.scoutedTraps} 已探陷阱</span>`);
    }
  }

  for (const [id, count] of view.neededSupplies) {
    const stock = supplyStock(exp, id);
    const lack = stock < count ? ` (缺${count - stock})` : "";
    pills.push(
      `<span class="chip supply-chip" data-tone="${lack ? "crimson" : "ok"}" title="需求 ${count} · 背包 ${stock}">
        <img src="/assets/supply/${encodeURIComponent(id)}" alt="" />
        <span>${escapeHtml(supplyName(exp, id))} ×${count}${lack}</span>
      </span>`
    );
  }

  if (includeStepsLink && view.actions.length > 0 && store.activeTab !== "route") {
    pills.push(
      `<button class="chip action-link-chip" data-tone="gold" type="button" data-open-route-tab="1">行动清单 ${view.actions.length} ›</button>`
    );
  }

  return `<div class="metrics-wrap">${pills.join("")}</div>`;
}

// ============================================================================
// Unified Panel Shell & Views (Inspect / Route / Intel / Pack / Party)
// ============================================================================

let lastPanelCallbacks = {};

export function syncPanelShell() {
  const desktop = isDesktopViewport();
  const open = desktop || store.sheetOpen;
  const tab = store.activeTab;

  els.sidePanel.classList.toggle("open", open);
  els.sidePanel.dataset.tab = tab;

  // Compact bottom sheet for Inspect & Route on mobile so the map remains tappable above!
  const compactMobile = !desktop && open && (tab === "inspect" || tab === "route");
  els.sidePanel.classList.toggle("compact", compactMobile);
  els.sheetBackdrop.classList.toggle("hidden", desktop || !open || compactMobile);

  document.querySelectorAll("[data-panel-tab]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.panelTab === tab);
  });
  document.querySelectorAll("[data-dock-tab]").forEach((btn) => {
    btn.classList.toggle("active", !desktop && open && btn.dataset.dockTab === tab);
  });

  renderMobileSheetHeader();
  wakeCanvas();
}

function renderMobileSheetHeader() {
  const exp = store.expedition;
  const tab = store.activeTab;
  if (tab === "inspect" && exp && store.selection) {
    const area = exp.map.areas[store.selection.area];
    const tile = area?.tiles?.[store.selection.tile] || area?.tiles?.[0];
    if (area && tile) {
      els.sheetTitleGroup.innerHTML = buildInspectHeadingHtml(exp, area, tile, store.selection.tile);
      return;
    }
  }
  const titles = {
    intel: "远征情报与目标",
    inspect: "地点详情",
    route: store.planMode ? `路线行动 · ${PLAN_MODES[store.planMode].name}` : "自动寻路行动",
    pack: "背包补给与奇物对照",
    party: "远征小队状态",
  };
  els.sheetTitleGroup.innerHTML = `<h2 class="sheet-heading">${escapeHtml(titles[tab] || "战术面板")}</h2>`;
}

function buildInspectHeadingHtml(exp, area, tile, tileIdx) {
  let iconName;
  if (area.kind === "room") {
    iconName = resolveRoomSprites(area, exp.dungeon.id).base;
  } else {
    iconName = resolveCorridorMarker(tile) || (tile.knowledge === "visited" ? "hall_clear" : "hall_dim");
  }

  const isPartyHere =
    exp.party_pos.area === area.id && (area.kind === "room" || exp.party_pos.tile === tileIdx);
  let tagText;
  let tagTone;
  if (isPartyHere) {
    tagText = "队伍所在";
    tagTone = "amber";
  } else if (area.is_secret) {
    tagText = "隐藏房";
    tagTone = "gold";
  } else {
    const know = area.kind === "corridor" ? tile.knowledge : area.knowledge;
    tagText = KNOWLEDGE_LABELS[know] || know;
    tagTone = know === "visited" ? "gold" : know === "scouted" ? "teal" : "muted";
  }

  const sub =
    area.kind === "room"
      ? contentLabel(tile.content)
      : `第 ${tileIdx + 1}/${area.tiles.length} 格 · ${
          hungerBuffer(tile) > 0 ? "饥饿点 (冷却中)" : contentLabel(tile.content)
        }`;

  return `
    <div class="inspect-head">
      <div class="inspect-thumb"><img src="/assets/map/${iconName}" alt="" /></div>
      <div class="inspect-head-text">
        <div class="inspect-head-row">
          <h2 class="sheet-heading">${escapeHtml(areaDisplayName(area))}</h2>
          <span class="chip" data-tone="${tagTone}">${escapeHtml(tagText)}</span>
        </div>
        <div class="inspect-sub">${escapeHtml(sub)}</div>
      </div>
    </div>
  `;
}

export function renderPanelBody(callbacks = lastPanelCallbacks) {
  lastPanelCallbacks = callbacks;
  syncPanelShell();

  const exp = store.expedition;
  if (!exp) {
    els.panelBody.innerHTML = `<div class="empty-hint">等待进入地牢远征，或点击上方切换至 DEMO 演示模式。</div>`;
    return;
  }

  switch (store.activeTab) {
    case "inspect":
      renderInspectPane(exp, callbacks);
      break;
    case "route":
      renderRoutePane(exp, callbacks);
      break;
    case "pack":
      renderPackPane(exp, callbacks);
      break;
    case "party":
      renderPartyPane(exp);
      break;
    case "intel":
    default:
      renderIntelPane(exp, callbacks);
      break;
  }
}

// ----------------------------------------------------------------------------
// Pane 1: Tile Inspector
// ----------------------------------------------------------------------------

function renderInspectPane(exp, { onSelectTile, onJumpPos }) {
  if (!store.selection || !exp.map.areas[store.selection.area]) {
    els.panelBody.innerHTML = `<div class="empty-hint">轻点地图上的任意房间或走廊格点，即可透视敌方站位动画与奇物补给概率。</div>`;
    return;
  }

  const area = exp.map.areas[store.selection.area];
  const tileIdx = Math.max(0, Math.min(area.tiles.length - 1, store.selection.tile));
  const tile = area.tiles[tileIdx];
  const blocks = [];

  // On desktop, show the location header inside the pane body (mobile shows it in the sheet header)
  if (isDesktopViewport()) {
    blocks.push(`
      <div class="detail-card desktop-inspect-banner">
        ${buildInspectHeadingHtml(exp, area, tile, tileIdx)}
      </div>
    `);
  }

  // Screen-aligned corridor strip
  if (area.kind === "corridor" && area.tiles.length > 0) {
    const firstScr = worldToScreen(tileWorldCenter(area.tiles[0]).x, tileWorldCenter(area.tiles[0]).y, els.canvas);
    const lastTile = area.tiles[area.tiles.length - 1];
    const lastScr = worldToScreen(tileWorldCenter(lastTile).x, tileWorldCenter(lastTile).y, els.canvas);
    const reverseVisual = lastScr.x < firstScr.x - 8;

    const indices = area.tiles.map((_, i) => i);
    if (reverseVisual) indices.reverse();

    const [endA, endB] = area.endpoints || [];
    const leftRoom = reverseVisual ? endB : endA;
    const rightRoom = reverseVisual ? endA : endB;
    const partyIdx = exp.party_pos.area === area.id ? exp.party_pos.tile : -1;

    const roomPill = (id) =>
      id && exp.map.areas[id]
        ? `<button class="corridor-end" type="button" data-jump-area="${escapeHtml(id)}">房${escapeHtml(shortRoomId(id))}</button>`
        : "";

    const chips = indices
      .map((idx) => {
        const t = area.tiles[idx];
        const marker = resolveCorridorMarker(t);
        const img = marker || (t.knowledge === "visited" ? "hall_clear" : "hall_dim");
        const isSel = idx === tileIdx ? "selected" : "";
        const isParty = idx === partyIdx ? "party" : "";
        const op = markerOpacity(t);
        const style = op < 1 ? ` style="--marker-opacity:${op}"` : "";
        const base =
          t.door_to && !marker
            ? `门→${shortRoomId(t.door_to)}`
            : marker
              ? shortTileTag(t)
              : `${idx + 1}`;
        return `<button class="tile-chip ${isSel} ${isParty}"${style} type="button" data-tile-idx="${idx}">
          <img src="/assets/map/${img}" alt="" />
          <span>${escapeHtml(idx === partyIdx ? `⚑ ${base}` : base)}</span>
        </button>`;
      })
      .join("");

    blocks.push(`<div class="corridor-strip">${roomPill(leftRoom)}${chips}${roomPill(rightRoom)}</div>`);
  }

  // Enemy Encounter Formation
  if (hasBattleContent(tile.content)) {
    blocks.push(renderEncounterCardHtml(tile, area));
  }

  // Curio / Hazard detail
  if (tile.curio) {
    blocks.push(renderCurioCardHtml(exp, tile.curio, area.id, tileIdx));
  } else if (tile.content === "obstacle") {
    const shovels = supplyStock(exp, "shovel");
    const name = supplyName(exp, "shovel", "铁铲");
    blocks.push(`
      <div class="detail-card media-row">
        <div class="supply-thumb"><img src="/assets/supply/shovel" alt="" /></div>
        <div class="detail-main">
          <div class="detail-title-row">
            <span class="detail-title">障碍物</span>
            <span class="chip" data-tone="amber">需${escapeHtml(name)}</span>
          </div>
          <p class="detail-desc">使用${escapeHtml(name)}直接清理；徒手挖掘会承受全队压力与生命损失。</p>
          <span class="chip" data-tone="${shovels > 0 ? "ok" : "crimson"}">
            ${shovels > 0 ? `✓ 背包${escapeHtml(name)} ×${shovels}` : `✗ 背包无${escapeHtml(name)}！`}
          </span>
        </div>
      </div>
    `);
  } else if (tile.content === "hunger_check") {
    const food = supplyStock(exp, "food");
    const name = supplyName(exp, "food", "食物");
    const buffered = hungerBuffer(tile) > 0;
    blocks.push(`
      <div class="detail-card media-row">
        <div class="supply-thumb"><img src="/assets/supply/food" alt="" /></div>
        <div class="detail-main">
          <div class="detail-title-row">
            <span class="detail-title">${buffered ? "饥饿点" : "饥饿检定"}</span>
            <span class="chip" data-tone="${buffered ? "ok" : food >= 4 ? "amber" : "crimson"}">
              ${buffered ? "冷却中 · 暂不触发" : `会触发 · 需 4 份${escapeHtml(name)}`}
            </span>
          </div>
          <p class="detail-desc">${
            buffered
              ? "现在直接前往处于进房冷却期内不会触发；饥饿点不会消失，后续进房后经过仍可触发。"
              : "现在直接前往将触发全队进食。饥饿点不会消失，触发后进入两房冷却。"
          }</p>
          <span class="chip" data-tone="${food >= 4 ? "ok" : "crimson"}">
            ${food >= 4 ? `✓ 背包${escapeHtml(name)} ×${food}` : `✗ ${escapeHtml(name)}不足 (剩 ${food})`}
          </span>
        </div>
      </div>
    `);
  } else if (tile.content === "secret_entrance") {
    blocks.push(`
      <div class="detail-card" data-accent="gold">
        <div class="detail-title-row">
          <span class="detail-title">隐藏房间入口</span>
          <span class="chip" data-tone="gold">★ 密门</span>
        </div>
        <p class="detail-desc">抵达此格按 W / ↑ 即可进入隐藏房间（建议预留万能钥匙开启古老神器）。</p>
        ${
          tile.door_to
            ? `<button class="dd-btn sm" type="button" data-jump-area="${escapeHtml(tile.door_to)}">查看隐藏房 ›</button>`
            : ""
        }
      </div>
    `);
  } else if (tile.content === "trap") {
    blocks.push(`
      <div class="detail-card media-row">
        <div class="supply-thumb sq"><img src="/assets/map/marker_trap" alt="" /></div>
        <div class="detail-main">
          <div class="detail-title-row">
            <span class="detail-title">走廊陷阱</span>
            <span class="chip" data-tone="amber">${tile.knowledge === "scouted" || tile.knowledge === "visited" ? "已侦查 · 可解除" : "未侦查陷阱"}</span>
          </div>
          <p class="detail-desc">已侦查陷阱可派高拆陷阱率英雄解除并恢复压力；未侦查陷阱踩中将触发伤害或状态。</p>
        </div>
      </div>
    `);
  } else if (!hasBattleContent(tile.content)) {
    blocks.push(`<div class="empty-hint">此处当前无额外事件或奇物。</div>`);
  }

  els.panelBody.innerHTML = blocks.join("");

  els.panelBody.querySelectorAll("[data-tile-idx]").forEach((btn) => {
    btn.addEventListener("click", () => {
      onSelectTile(area.id, Number(btn.dataset.tileIdx), false);
    });
  });

  els.panelBody.querySelectorAll("[data-jump-area]").forEach((btn) => {
    btn.addEventListener("click", () => {
      onJumpPos({ area: btn.dataset.jumpArea, tile: 0 });
    });
  });

  const strip = els.panelBody.querySelector(".corridor-strip");
  const activeChip = strip?.querySelector(".tile-chip.selected");
  if (strip && activeChip) {
    requestAnimationFrame(() => {
      strip.scrollLeft = Math.max(0, activeChip.offsetLeft - strip.clientWidth / 2 + activeChip.offsetWidth / 2);
    });
  }
}

function shortTileTag(tile) {
  if (tile.is_boss) return "Boss";
  if (tile.is_quest_target) return "★任务";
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
      return hungerBuffer(tile) > 0 ? "饥饿(免)" : "饥饿";
    case "secret_entrance":
      return "密门";
    default:
      return "空";
  }
}

function renderFormationHtml(slots, largeStage = false) {
  const cells = [];
  for (let rank = 1; rank <= 4; rank++) {
    const enemy = slots.find((s) => s.rank === rank);
    const span = enemy?.span || 1;
    const rankEnd = rank + span - 1;
    if (!enemy || span < 1 || rankEnd > 4) {
      cells.push(`
        <span class="formation-slot empty">
          <span class="formation-rank">${rank}</span>
          <span class="formation-empty-label">空位</span>
        </span>
      `);
      continue;
    }
    const badge = span === 1 ? String(rank) : `${rank}-${rankEnd}`;
    const name = escapeHtml(enemy.name || enemy.sprite_id);
    cells.push(`
      <span class="formation-slot" style="grid-column: span ${span}">
        <span class="formation-rank">${badge}</span>
        <dd-monster class="formation-sprite" data-phase="${rank}">
          <img src="/assets/monster/${encodeURIComponent(enemy.sprite_id)}" alt="${name}" loading="lazy" />
        </dd-monster>
        <span class="formation-name" title="${name}">${name}</span>
      </span>
    `);
    rank = rankEnd;
  }
  return `<div class="formation-grid ${largeStage ? "encounter-stage" : ""}">${cells.join("")}</div>`;
}

function renderEncounterCardHtml(tile, area) {
  const isBoss = Boolean(tile.is_boss);
  const enc = tile.encounter;
  const slots = enc?.slots || [];
  const icon = isBoss ? "room_boss" : area.kind === "room" ? "room_battle" : "marker_battle";
  const kindLabel = isBoss
    ? "Boss 战"
    : ENCOUNTER_KIND_LABELS[enc?.kind] || (area.kind === "room" ? "房间战" : "走廊战");

  let body;
  if (slots.length > 0) {
    body = renderFormationHtml(slots, true);
  } else {
    const noTables = store.frame && !store.frame.capabilities.encounter_tables && !store.expedition?.is_demo;
    const msg = noTables
      ? "未检测到本地游戏遭遇表，暂无法匹配阵容（可用 --game-dir 指定游戏安装目录）。"
      : "暂未匹配到固定阵容，进入前请检查队伍站位与技能配置。";
    body = `<p class="detail-desc">${escapeHtml(msg)}</p>`;
  }

  return `
    <div class="detail-card encounter-box" data-accent="crimson">
      <div class="detail-title-row">
        <img class="inline-ico" src="/assets/map/${icon}" alt="" />
        <span class="detail-title">${isBoss ? "区域 Boss 阵容" : "预计敌方阵容"}</span>
        <span class="chip" data-tone="crimson">${escapeHtml(kindLabel)}</span>
        ${slots.length ? `<span class="chip" data-tone="muted">${slots.length} 敌</span>` : ""}
        ${slots.length ? `<span class="rank-hint">前排 1 → 4 后排</span>` : ""}
      </div>
      ${body}
    </div>
  `;
}

function renderCurioCardHtml(exp, curio, areaId, tileIdx) {
  const planned = store.plan?.actions.find(
    (a) => a.kind === "curio" && a.pos.area === areaId && a.pos.tile === tileIdx
  );
  const plannedIdx = curio.interactions.findIndex((opt) => {
    if (!planned) return false;
    return planned.supply == null ? opt.supply_id == null && !opt.supply_name : opt.supply_id === planned.supply;
  });

  const rows = curio.interactions.map((opt, idx) => {
    const id = opt.supply_id;
    const stock = id ? supplyStock(exp, id) : null;
    const label = opt.supply_name || id || "徒手";
    const icon = id ? `<img class="curio-ico" src="/assets/supply/${encodeURIComponent(id)}" alt="" />` : "";
    const stockTag =
      id != null
        ? `<span class="curio-stock ${stock > 0 ? "have" : "lack"}">${stock > 0 ? `×${stock}` : "无"}</span>`
        : "";
    const outcomes = opt.outcomes
      .map(({ text, tone }) => `<div class="outcome ${escapeHtml(tone)}">${escapeHtml(text)}</div>`)
      .join("");
    return `
      <tr class="${idx === plannedIdx ? "plan-highlighted" : ""}">
        <th scope="row" class="curio-trigger">
          <span class="curio-trigger-inner">${icon}<span>${escapeHtml(label)}</span>${stockTag}</span>
        </th>
        <td class="curio-outcomes">${outcomes}</td>
      </tr>
    `;
  });

  const note = curio.note || (rows.length ? "" : "暂无交互记录");
  const riskTone = curio.is_quest ? "gold" : curio.risk === "danger" ? "crimson" : null;

  return `
    <div class="detail-card" ${riskTone ? `data-accent="${riskTone}"` : ""}>
      <div class="detail-title-row">
        <span class="detail-title">${escapeHtml(curio.name)}</span>
        ${curio.is_quest ? `<span class="chip" data-tone="gold">★ 任务目标</span>` : ""}
        ${curio.risk === "danger" ? `<span class="chip" data-tone="crimson">高危奇物</span>` : ""}
      </div>
      ${curio.description ? `<p class="curio-flavor">${escapeHtml(curio.description)}</p>` : ""}
      ${rows.length ? `<table class="curio-table"><tbody>${rows.join("")}</tbody></table>` : ""}
      ${note ? `<div class="curio-note">${escapeHtml(note)}</div>` : ""}
    </div>
  `;
}

// ----------------------------------------------------------------------------
// Pane 2: Auto-Route Step-by-Step Checklist
// ----------------------------------------------------------------------------

function renderRoutePane(exp, { onJumpPos }) {
  if (!store.planMode) {
    els.panelBody.innerHTML = `<div class="empty-hint">点击上方「⚡ 速通 / 🛡 潜行 / ⚔ 攻坚」任一策略，即可实时规划最优路线与补给分配。</div>`;
    return;
  }

  const view = getPlanView(exp, store.plan);
  if (!view) {
    els.panelBody.innerHTML = `<div class="empty-hint">正在规划最优路线…</div>`;
    return;
  }

  const meta = PLAN_MODES[store.planMode];
  const headerCard = `
    <div class="detail-card">
      <div class="detail-title-row">
        <span class="detail-title">${meta.icon} ${escapeHtml(meta.name)}</span>
        <span class="detail-muted">${escapeHtml(meta.tagline)}</span>
      </div>
      ${renderPlanMetricsHtml(exp, view, false)}
    </div>
  `;

  if (!view.actions.length) {
    els.panelBody.innerHTML = `${headerCard}<div class="empty-hint">当前策略下无额外待交互目标。</div>`;
    return;
  }

  const actionRows = view.actions
    .map((action, idx) => {
      const { area, tile, index: tileIdx } = action.target || {};
      const isObj = action.kind === "objective";
      const title = tile?.curio?.name || (isObj ? "任务目标" : "奇物");
      const sub = isObj
        ? contentLabel(tile?.content)
        : action.supply == null
          ? "徒手交互"
          : `使用 ${supplyName(exp, action.supply)}`;
      const loc = area ? formatTileLocation(area, tileIdx) : action.pos.area;
      return `
        <button class="item-row" type="button" data-route-idx="${idx}" ${tile ? "" : "disabled"}>
          <span class="step-badge ${isObj ? "quest" : ""}">${idx + 1}</span>
          <div class="item-main">
            <div class="item-title-row">
              <span class="chip" data-tone="${isObj ? "gold" : hasBattleContent(tile?.content) ? "crimson" : "teal"}">
                ${isObj ? "任务" : "搜刮"}
              </span>
              <span class="item-title">${escapeHtml(title)}</span>
            </div>
            <div class="item-sub">${escapeHtml(loc)} · ${escapeHtml(sub)}</div>
          </div>
          <span class="item-arrow">定位 ›</span>
        </button>
      `;
    })
    .join("");

  els.panelBody.innerHTML = `
    ${headerCard}
    <div class="section-block">
      <div class="section-head"><span>执行顺序</span><span>${view.actions.length} 项</span></div>
      <div class="item-list">${actionRows}</div>
    </div>
  `;

  els.panelBody.querySelectorAll("[data-route-idx]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const action = view.actions[Number(btn.dataset.routeIdx)];
      if (action?.pos) onJumpPos(action.pos);
    });
  });
}

// ----------------------------------------------------------------------------
// Pane 3: Categorized Tactical Intelligence
// ----------------------------------------------------------------------------

function renderIntelPane(exp, { onJumpPos }) {
  const { groups } = collectIntelGroups(exp);
  if (!groups.length) {
    els.panelBody.innerHTML = `<div class="empty-hint">全图已清空，暂无剩余威胁或目标。</div>`;
    return;
  }

  els.panelBody.innerHTML = groups
    .map((grp) => {
      const rows = grp.items
        .map(({ area, tile, idx }) => {
          const icon = tile.is_boss
            ? "room_boss"
            : grp.key === "quests"
              ? "marker_secret"
              : grp.isBattle
                ? area.kind === "room"
                  ? "room_battle"
                  : "marker_battle"
                : grp.icon;
          const slots = (grp.isBattle || tile.is_boss) && tile.encounter?.slots?.length ? tile.encounter.slots : null;
          const loc = formatTileLocation(area, idx);
          const know = KNOWLEDGE_LABELS[tile.knowledge] || "";
          const op = markerOpacity(tile);
          const style = op < 1 ? ` style="--marker-opacity:${op}"` : "";

          if (slots) {
            return `
              <button class="item-row encounter-row" type="button" data-area="${escapeHtml(area.id)}" data-tile="${idx}">
                <div class="encounter-row-top">
                  <img class="item-ico" src="/assets/map/${icon}" alt="" />
                  <span class="item-title">${escapeHtml(loc)}${know ? ` · ${escapeHtml(know)}` : ""}</span>
                  <span class="chip" data-tone="muted">${slots.length} 敌</span>
                  <span class="item-arrow">定位 ›</span>
                </div>
                ${renderFormationHtml(slots, false)}
              </button>
            `;
          }

          const title = intelItemTitle(grp.key, area, tile);
          return `
            <button class="item-row"${style} type="button" data-area="${escapeHtml(area.id)}" data-tile="${idx}">
              <img class="item-ico" src="/assets/map/${icon}" alt="" />
              <div class="item-main">
                <div class="item-title">${escapeHtml(title)}</div>
                <div class="item-sub">${escapeHtml(loc)}${know ? ` · ${escapeHtml(know)}` : ""}</div>
              </div>
              <span class="item-arrow">定位 ›</span>
            </button>
          `;
        })
        .join("");

      return `
        <div class="section-block">
          <div class="section-head"><span>${grp.title}</span><span>${grp.items.length}</span></div>
          <div class="item-list">${rows}</div>
        </div>
      `;
    })
    .join("");

  bindAreaJumpRows(els.panelBody, onJumpPos);
}

function intelItemTitle(groupKey, area, tile) {
  if (tile.is_boss) {
    const sum = encounterSummary(tile.encounter);
    return sum ? `Boss · ${sum}` : "区域 Boss 战";
  }
  if (groupKey === "battles") {
    return encounterSummary(tile.encounter) || contentLabel(tile.content);
  }
  if (tile.curio) return tile.curio.name;
  switch (groupKey) {
    case "quests":
      return contentLabel(tile.content);
    case "secrets":
      return area.is_secret ? "隐藏宝箱房间" : "隐藏房间密门入口";
    case "obstacles":
      return "走廊障碍物 (需铲子)";
    case "hunger":
      return hungerBuffer(tile) > 0 ? "饥饿点 · 冷却中 (暂不触发)" : "饥饿检定 · 会触发 (需 4 份食物)";
    case "traps":
      return "走廊陷阱";
    default:
      return contentLabel(tile.content);
  }
}

// ----------------------------------------------------------------------------
// Pane 4: Pack (Supplies, Collected Loot, & Full-Map Curio Matcher)
// ----------------------------------------------------------------------------

function renderPackPane(exp, { onJumpPos }) {
  const supplies = Object.values(exp.supplies || {});
  const supplyHtml = supplies.length
    ? `<div class="inv-grid">${supplies
        .map(
          (s) => `
          <div class="inv-slot">
            <div class="inv-art">
              <img src="/assets/supply/${encodeURIComponent(s.id)}" alt="${escapeHtml(s.name)}" />
              <span class="inv-qty">${s.amount}</span>
            </div>
            <div class="inv-name">${escapeHtml(s.name)}</div>
          </div>`
        )
        .join("")}</div>`
    : `<div class="empty-hint">背包当前无可用补给品。</div>`;

  const lootHtml = exp.loot?.length
    ? `
      <div class="section-block">
        <div class="section-head"><span>已获战利品</span><span>${exp.loot.length} 项</span></div>
        <div class="inv-grid">${exp.loot
          .map(
            (l) => `
            <div class="inv-slot">
              <div class="inv-art">
                <img src="/assets/loot/${encodeURIComponent(l.kind)}/${encodeURIComponent(l.id || l.kind)}" alt="${escapeHtml(l.name)}" />
                <span class="inv-qty">${l.amount}</span>
              </div>
              <div class="inv-name">${escapeHtml(l.name)}</div>
            </div>`
          )
          .join("")}</div>
      </div>`
    : "";

  const curios = [];
  for (const area of Object.values(exp.map.areas)) {
    area.tiles.forEach((tile, idx) => {
      if (tile.curio) curios.push({ area, tile, idx });
    });
  }

  const curioHtml = curios.length
    ? `<div class="item-list">${curios
        .map(({ area, tile, idx }) => {
          const c = tile.curio;
          const triggers =
            c.interactions.map((opt) => opt.supply_name || opt.supply_id || "徒手").join(" / ") || "暂无交互记录";
          const icon = c.is_quest ? "marker_secret" : "marker_curio";
          return `
            <button class="item-row" type="button" data-area="${escapeHtml(area.id)}" data-tile="${idx}">
              <img class="item-ico" src="/assets/map/${icon}" alt="" />
              <div class="item-main">
                <div class="item-title">${escapeHtml(c.name)}</div>
                <div class="item-sub">${escapeHtml(formatTileLocation(area, idx))} · ${escapeHtml(triggers)}</div>
              </div>
              <span class="item-arrow">定位 ›</span>
            </button>
          `;
        })
        .join("")}</div>`
    : `<div class="empty-hint">地图上暂无剩余奇物。</div>`;

  els.panelBody.innerHTML = `
    <div class="section-block">
      <div class="section-head"><span>背包补给</span><span>${supplies.length} 种</span></div>
      ${supplyHtml}
    </div>
    ${lootHtml}
    <div class="section-block">
      <div class="section-head"><span>全图奇物与补给对照</span><span>${curios.length}</span></div>
      ${curioHtml}
    </div>
  `;

  bindAreaJumpRows(els.panelBody, onJumpPos);
}

// ----------------------------------------------------------------------------
// Pane 5: Hero Party Roster (Pure Hero Vitals — No Duplicate Profile List)
// ----------------------------------------------------------------------------

function renderPartyPane(exp) {
  if (!exp.party?.length) {
    els.panelBody.innerHTML = `<div class="empty-hint">暂未读取到远征小队成员信息。</div>`;
    return;
  }

  const cards = exp.party
    .map((h) => {
      const hp = h.hp != null ? Math.round(h.hp) : null;
      const maxHp = h.max_hp != null ? Math.max(Math.round(h.max_hp), hp ?? 0, 1) : hp != null ? Math.max(hp, 32) : null;
      const stress = h.stress != null ? Math.round(h.stress) : 0;
      const hpPct = hp != null && maxHp ? Math.max(4, Math.min(100, (hp / maxHp) * 100)) : 100;
      const stressPct = Math.max(0, Math.min(100, (stress / 200) * 100));
      const hpText = hp != null ? (h.max_hp != null ? `${hp}/${maxHp}` : String(hp)) : "--";

      return `
        <div class="hero-card">
          <img class="hero-portrait" src="/assets/hero/${encodeURIComponent(h.class_id)}/${h.skin ?? 0}" alt="${escapeHtml(h.class_name)}" />
          <div class="hero-main">
            <div class="hero-head">
              <span class="hero-name">${escapeHtml(h.name)}</span>
              <span class="hero-class">${escapeHtml(h.class_name)}</span>
            </div>
            <div class="bar-row">
              <span class="bar-label">生命</span>
              <div class="bar-track"><div class="bar-fill hp" style="width:${hpPct}%"></div></div>
              <span class="bar-val">${hpText}</span>
            </div>
            <div class="bar-row">
              <span class="bar-label">压力</span>
              <div class="bar-track">
                <div class="bar-fill stress ${stress >= 100 ? "afflicted" : ""}" style="width:${stressPct}%"></div>
                <div class="bar-tick" title="折磨检定阈值 100"></div>
              </div>
              <span class="bar-val">${stress}/200</span>
            </div>
          </div>
        </div>
      `;
    })
    .join("");

  els.panelBody.innerHTML = `
    <div class="section-block">
      <div class="section-head"><span>出征英雄</span><span>${exp.party.length} 人</span></div>
      <div class="party-list">${cards}</div>
    </div>
  `;
}

function bindAreaJumpRows(container, onJumpPos) {
  container.querySelectorAll("[data-area]").forEach((btn) => {
    btn.addEventListener("click", () => {
      onJumpPos({ area: btn.dataset.area, tile: Number(btn.dataset.tile || 0) });
    });
  });
}

// ============================================================================
// Source Switcher Modal (On-Demand `/api/profiles`) & Swipe-Down Dismissal
// ============================================================================

export async function openSourceModal(onSwitchSource) {
  els.sourceModal.classList.remove("hidden");
  els.sourceList.innerHTML = `<div class="empty-hint">正在扫描本地存档…</div>`;

  let profiles = store.profiles || [];
  try {
    const res = await fetch("/api/profiles", { cache: "no-store" });
    if (res.ok) {
      profiles = await res.json();
      store.profiles = profiles;
    }
  } catch {
    // Use last cached profiles if offline
  }

  const active = store.frame?.source || { mode: "none" };
  const caps = store.frame?.capabilities;
  const capBanner = caps
    ? `<div class="cap-note">${
        caps.original_assets
          ? `✓ 原版素材${caps.official_locale ? " · 官方汉化" : ""}${caps.encounter_tables ? " · 遭遇表" : ""}`
          : "ℹ 内置矢量图元与词典回退"
      }</div>`
    : "";

  const rows = profiles.map((p) => {
    const isAct = active.mode === "profile" && active.dir === p.dir;
    const stateText = p.in_expedition ? "远征进行中" : "城镇休整";
    return `
      <button class="source-item ${isAct ? "active" : ""}" type="button" data-src-mode="profile" data-dir="${escapeHtml(p.dir)}">
        <div class="source-item-main">
          <div class="source-item-title">${escapeHtml(p.label)}</div>
          <div class="source-item-sub">${stateText} · ${escapeHtml(p.dir)}</div>
        </div>
        <span class="chip" data-tone="${p.in_expedition ? "gold" : "muted"}">${isAct ? "当前" : stateText}</span>
      </button>
    `;
  });

  const isDemo = active.mode === "demo";
  rows.push(`
    <button class="source-item ${isDemo ? "active" : ""}" type="button" data-src-mode="demo">
      <div class="source-item-main">
        <div class="source-item-title">DEMO · 内置演示远征</div>
        <div class="source-item-sub">遗迹 Lv.3 中型收集任务（含隐藏房、跛行者祭坛与完整 4 人小队）</div>
      </div>
      <span class="chip" data-tone="${isDemo ? "gold" : "teal"}">${isDemo ? "当前" : "体验"}</span>
    </button>
  `);

  els.sourceList.innerHTML = `${capBanner}${rows.join("")}`;
  els.sourceList.querySelectorAll("[data-src-mode]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const payload =
        btn.dataset.srcMode === "demo" ? { mode: "demo" } : { mode: "profile", dir: btn.dataset.dir };
      await onSwitchSource(payload);
      els.sourceModal.classList.add("hidden");
    });
  });
}

export function bindSwipeDownSheet(dragEl, sheetEl, onDismiss) {
  let pointerId = null;
  let startX = 0;
  let startY = 0;
  let startMs = 0;
  let dragging = false;
  let dy = 0;

  dragEl.addEventListener("pointerdown", (ev) => {
    if (isDesktopViewport() || pointerId !== null) return;
    if (ev.target.closest("button")) return;
    pointerId = ev.pointerId;
    startX = ev.clientX;
    startY = ev.clientY;
    startMs = performance.now();
    dragging = false;
    dy = 0;
  });

  dragEl.addEventListener("pointermove", (ev) => {
    if (ev.pointerId !== pointerId) return;
    const moveY = ev.clientY - startY;
    const moveX = ev.clientX - startX;
    if (!dragging) {
      if (Math.abs(moveX) > 12 && Math.abs(moveX) > Math.abs(moveY)) {
        pointerId = null;
        return;
      }
      if (moveY > 10 && moveY > Math.abs(moveX) * 1.15) {
        dragging = true;
        try {
          dragEl.setPointerCapture(ev.pointerId);
        } catch {
          // Ignore capture errors
        }
        sheetEl.style.transition = "none";
      }
    }
    if (dragging) {
      dy = Math.max(0, moveY);
      sheetEl.style.transform = `translateY(${dy}px)`;
    }
  });

  function finish(ev) {
    if (ev.pointerId !== pointerId) return;
    pointerId = null;
    if (!dragging) return;
    dragging = false;
    const vel = dy / Math.max(1, performance.now() - startMs);
    sheetEl.style.transition = "";
    sheetEl.style.transform = "";
    if (dy > 54 || vel > 0.48) onDismiss();
  }

  dragEl.addEventListener("pointerup", finish);
  dragEl.addEventListener("pointercancel", finish);
}
