// Application entrypoint: WebSocket single-channel live sync, Stale-While-Revalidate
// route planning (zero walk flicker), Screen Wake Lock + NoSleep fallback, and rAF scheduler.

import {
  bindCanvasGestures,
  camera,
  fitMap,
  fitPlan,
  focusWorld,
  initFollowPreference,
  setFollowParty,
  stepCamera,
} from "./camera.js";
import { drawDungeonCanvas, hitTestWorld, preloadMapSprites, resizeCanvas } from "./canvas.js";
import { registerMonsterElement } from "./monsters.js";
import {
  getPartyWorldPos,
  getPlanView,
  isDesktopViewport,
  resolvePos,
  store,
  tileWorldCenter,
  wakeCanvas,
} from "./store.js";
import {
  bindSwipeDownSheet,
  els,
  openSourceModal,
  renderHudAndStandby,
  renderPanelBody,
  renderRouteControls,
  showToolToast,
  syncPanelShell,
  syncSyncBadge,
  updateAlertOverflowMask,
} from "./ui.js";

const ctx = els.canvas.getContext("2d", { alpha: true });

// ============================================================================
// Selection & Navigation Actions
// ============================================================================

function selectTile(area, tile = 0, shouldFocus = false) {
  const exp = store.expedition;
  if (!exp?.map?.areas?.[area]) {
    clearSelection();
    return;
  }
  const areaObj = exp.map.areas[area];
  const clamped = Math.max(0, Math.min(areaObj.tiles.length - 1, tile));
  const changed = store.selection?.area !== area || store.selection?.tile !== clamped;

  store.selection = { area, tile: clamped };
  store.activeTab = "inspect";
  store.sheetOpen = true;
  if (changed) els.panelBody.scrollTop = 0;

  renderRouteControls();
  renderPanelBody(panelCallbacks);

  if (shouldFocus) {
    requestAnimationFrame(() => {
      const hit = resolvePos(store.expedition, store.selection);
      if (!hit) return;
      const p = tileWorldCenter(hit.tile);
      focusWorld(p.x, p.y, Math.max(camera.targetScale, 1.18), syncFollowButton);
    });
  } else {
    wakeCanvas();
  }
}

function clearSelection() {
  const wasInspect = store.activeTab === "inspect";
  store.selection = null;
  if (!isDesktopViewport() && wasInspect) {
    store.sheetOpen = false;
  } else if (isDesktopViewport() && wasInspect) {
    store.activeTab = "intel";
  }
  renderRouteControls();
  renderPanelBody(panelCallbacks);
}

function jumpToPos(pos) {
  selectTile(pos.area, pos.tile ?? 0, true);
}

const panelCallbacks = {
  onSelectTile: selectTile,
  onJumpPos: jumpToPos,
};

// ============================================================================
// 1-Tap Stale-While-Revalidate Route Planner (Zero Walk Flicker!)
// ============================================================================

async function togglePlanMode(mode) {
  if (!store.expedition) return;
  if (store.planMode === mode) {
    clearPlan();
    return;
  }
  await fetchPlan(mode, { shouldFrame: true });
}

function clearPlan() {
  store.planSeq++;
  store.planMode = null;
  store.plan = null;
  store.planLoading = false;
  if (store.activeTab === "route") {
    if (isDesktopViewport()) store.activeTab = "intel";
    else store.sheetOpen = false;
  }
  renderRouteControls();
  renderPanelBody(panelCallbacks);
  wakeCanvas();
}

async function fetchPlan(mode, { shouldFrame = false } = {}) {
  const exp = store.expedition;
  if (!exp) return;

  const switchingMode = store.planMode !== mode;
  store.planMode = mode;
  store.planLoading = true;
  if (switchingMode) {
    // Only clear previous overlay when user explicitly chooses a different mode;
    // during corridor footsteps in the same mode, keep the existing plan rendered until replaced!
    store.plan = null;
  }
  renderRouteControls();
  if (store.activeTab === "route" || store.activeTab === "inspect") {
    renderPanelBody(panelCallbacks);
  }
  wakeCanvas();

  const reqSeq = ++store.planSeq;
  try {
    const res = await fetch(`/api/plan?mode=${encodeURIComponent(mode)}`, { cache: "no-store" });
    if (!res.ok) return;
    const plan = await res.json();
    if (reqSeq !== store.planSeq || store.expedition !== exp) return;

    store.plan = plan;
    store.planLoading = false;
    renderRouteControls();
    if (store.activeTab === "route" || store.activeTab === "inspect") {
      renderPanelBody(panelCallbacks);
    }

    if (shouldFrame && !camera.followParty) {
      const view = getPlanView(exp, plan);
      requestAnimationFrame(() => {
        if (store.plan === plan && !camera.followParty) {
          fitPlan(view, els);
        }
      });
    } else {
      wakeCanvas();
    }
  } catch {
    store.planLoading = false;
  }
}

// ============================================================================
// Follow Party & Hybrid Screen Wake Lock (Native WakeLock + NoSleep Fallback)
// ============================================================================

function syncFollowButton(announce = false) {
  els.btnFollow.classList.toggle("active", camera.followParty);
  els.btnFollow.setAttribute("aria-pressed", String(camera.followParty));
  if (announce) {
    showToolToast(camera.followParty ? "视角追随已开启" : "视角追随已关闭");
  }
}

function setupKeepAwake() {
  const KEY = "dd_map_peeker_keep_awake_v1";
  let preferred = false;
  try {
    preferred = localStorage.getItem(KEY) === "1";
  } catch {
    preferred = false;
  }
  els.btnAwake.setAttribute("aria-pressed", String(preferred));

  let wakeSentinel = null;
  let noSleep = null;
  let starting = false;

  const shouldHold = () => Boolean(preferred && store.expedition && !document.hidden);

  function savePref(val) {
    preferred = val;
    els.btnAwake.setAttribute("aria-pressed", String(val));
    try {
      localStorage.setItem(KEY, val ? "1" : "0");
    } catch {
      // Ignore storage errors
    }
  }

  async function release() {
    if (wakeSentinel) {
      try {
        await wakeSentinel.release();
      } catch {
        // Ignore already-released sentinel
      }
      wakeSentinel = null;
    }
    noSleep?.disable();
    els.btnAwake.classList.remove("active");
  }

  async function sync() {
    if (!shouldHold()) {
      await release();
      return;
    }
    if (starting || els.btnAwake.classList.contains("active")) return;
    starting = true;
    try {
      if (navigator.wakeLock?.request) {
        wakeSentinel = await navigator.wakeLock.request("screen");
        wakeSentinel.addEventListener("release", () => {
          wakeSentinel = null;
          if (shouldHold()) els.btnAwake.classList.remove("active");
        });
      } else if (window.NoSleep) {
        if (!noSleep) {
          noSleep = new window.NoSleep();
          noSleep.noSleepVideo?.addEventListener("pause", () => {
            if (shouldHold() && noSleep.noSleepVideo.paused) {
              els.btnAwake.classList.remove("active");
              showToolToast("常亮已暂停，轻点地图恢复", true);
            }
          });
        }
        await noSleep.enable();
      }
      if (!shouldHold()) {
        await release();
        return;
      }
      els.btnAwake.classList.add("active");
    } catch (err) {
      if (!shouldHold()) return;
      if (err?.name === "NotAllowedError" || err?.name === "AbortError") {
        showToolToast("轻点地图激活屏幕常亮", true);
      } else {
        savePref(false);
        showToolToast("当前浏览器不支持常亮");
      }
    } finally {
      starting = false;
    }
  }

  els.btnAwake.addEventListener("click", async () => {
    savePref(!preferred);
    await sync();
    if (!preferred) showToolToast("远征常亮已关闭");
    else if (!store.expedition) showToolToast("进入远征后自动常亮");
    else if (els.btnAwake.classList.contains("active")) showToolToast("远征常亮已开启");
  });

  els.canvas.addEventListener("pointerup", () => {
    if (shouldHold() && !els.btnAwake.classList.contains("active")) sync();
  });
  document.addEventListener("visibilitychange", sync);
  return sync;
}

// ============================================================================
// Incoming Session Frame Reconciliation
// ============================================================================

let syncKeepAwake = () => {};

function applySessionFrame(frame) {
  if (!frame || (store.frame && frame.seq < store.frame.seq)) return;

  const hadExpedition = Boolean(store.expedition);
  store.frame = frame;

  if (frame.status.kind === "active") {
    const exp = frame.status.expedition;
    store.expedition = exp;

    const expKey = `${frame.source.mode}|${exp.key}`;
    const isNewDungeon = camera.lastExpeditionKey !== expKey;

    if (isNewDungeon) {
      camera.lastExpeditionKey = expKey;
      camera.partyReady = false;
      camera.initialized = false;
      store.selection = null;
      clearPlan();
      store.activeTab = "intel";
      store.sheetOpen = false;
    }

    renderHudAndStandby({ onJumpPos: jumpToPos });
    renderRouteControls();
    renderPanelBody(panelCallbacks);

    if (isNewDungeon) {
      requestAnimationFrame(() => {
        if (!store.expedition) return;
        if (!camera.followParty) {
          fitMap(store.expedition, els, { immediate: true, smartMobile: true });
        }
        wakeCanvas();
      });
    } else if (store.planMode) {
      // Seamlessly refresh route plan for new party position / supply counts without blanking!
      fetchPlan(store.planMode, { shouldFrame: false });
    }
  } else {
    store.expedition = null;
    camera.lastExpeditionKey = null;
    camera.partyReady = false;
    store.selection = null;
    clearPlan();
    store.sheetOpen = false;

    renderHudAndStandby({ onJumpPos: jumpToPos });
    renderRouteControls();
    renderPanelBody(panelCallbacks);
  }

  if (hadExpedition !== Boolean(store.expedition)) {
    syncKeepAwake();
  }
  wakeCanvas();
}

// ============================================================================
// Live WebSocket Stream + Source Switching
// ============================================================================

async function switchSource(payload) {
  try {
    const res = await fetch("/api/source", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (res.ok) applySessionFrame(await res.json());
  } catch {
    // Handled by WS reconnect
  }
}

function connectSessionStream() {
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  let ws;
  try {
    ws = new WebSocket(`${proto}//${location.host}/ws`);
  } catch {
    setTimeout(connectSessionStream, 1800);
    return;
  }

  // Fallback HTTP fetch only if WS hasn't delivered initial frame within 500ms
  const fallbackTimer = setTimeout(async () => {
    if (store.frame) return;
    try {
      const res = await fetch("/api/session", { cache: "no-store" });
      if (res.ok) applySessionFrame(await res.json());
    } catch {
      // WS loop will retry
    }
  }, 500);

  ws.addEventListener("open", () => {
    store.wsConnected = true;
    syncSyncBadge();
  });

  ws.addEventListener("message", (ev) => {
    clearTimeout(fallbackTimer);
    try {
      applySessionFrame(JSON.parse(ev.data));
    } catch {
      // Ignore malformed payloads
    }
  });

  ws.addEventListener("close", () => {
    clearTimeout(fallbackTimer);
    store.wsConnected = false;
    syncSyncBadge();
    setTimeout(connectSessionStream, 1600);
  });

  ws.addEventListener("error", () => ws.close());
}

// ============================================================================
// UI Controls & Power-Aware Render Loop
// ============================================================================

function bindUiEvents() {
  document.querySelectorAll("[data-plan-btn]").forEach((btn) => {
    btn.addEventListener("click", () => togglePlanMode(btn.dataset.planBtn));
  });

  els.mobileRouteSummary.addEventListener("click", () => {
    if (!store.planMode) return;
    if (store.sheetOpen && store.activeTab === "route") {
      store.sheetOpen = false;
    } else {
      store.activeTab = "route";
      store.sheetOpen = true;
    }
    renderPanelBody(panelCallbacks);
  });

  document.querySelectorAll("[data-dock-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.dockTab;
      if (store.sheetOpen && store.activeTab === tab) {
        store.sheetOpen = false;
        syncPanelShell();
      } else {
        store.activeTab = tab;
        store.sheetOpen = true;
        renderPanelBody(panelCallbacks);
      }
    });
  });

  document.querySelectorAll("[data-panel-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      store.activeTab = btn.dataset.panelTab;
      renderRouteControls();
      renderPanelBody(panelCallbacks);
    });
  });

  const dismissMobileSheet = () => {
    if (store.activeTab === "inspect") store.selection = null;
    store.sheetOpen = false;
    renderRouteControls();
    syncPanelShell();
  };

  els.sheetCloseBtn.addEventListener("click", dismissMobileSheet);
  els.sheetBackdrop.addEventListener("click", dismissMobileSheet);
  bindSwipeDownSheet(els.panelDragZone, els.sidePanel, dismissMobileSheet);

  els.btnLocate.addEventListener("click", () => {
    const p = getPartyWorldPos(store.expedition);
    if (!p) return;
    if (camera.followParty) {
      if (camera.targetScale < 1.15) camera.targetScale = 1.35;
      wakeCanvas();
      return;
    }
    focusWorld(p.x, p.y, 1.35, syncFollowButton);
  });

  els.btnFollow.addEventListener("click", () => {
    setFollowParty(!camera.followParty);
    syncFollowButton(true);
  });

  els.btnFit.addEventListener("click", () => {
    if (camera.followParty) {
      setFollowParty(false);
      syncFollowButton();
    }
    fitMap(store.expedition, els);
  });

  els.btnLegend.addEventListener("click", () => els.legendModal.classList.remove("hidden"));
  els.legendClose.addEventListener("click", () => els.legendModal.classList.add("hidden"));
  els.legendModal.addEventListener("click", (ev) => {
    if (ev.target === els.legendModal) els.legendModal.classList.add("hidden");
  });

  els.sourceBtn.addEventListener("click", () => openSourceModal(switchSource));
  els.sourceClose.addEventListener("click", () => els.sourceModal.classList.add("hidden"));
  els.sourceModal.addEventListener("click", (ev) => {
    if (ev.target === els.sourceModal) els.sourceModal.classList.add("hidden");
  });

  els.standbyDemoBtn.addEventListener("click", () => switchSource({ mode: "demo" }));
  els.standbyRefreshBtn.addEventListener("click", () => switchSource({ mode: "refresh" }));

  els.alertStrip.addEventListener("scroll", updateAlertOverflowMask, { passive: true });

  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape") {
      els.legendModal.classList.add("hidden");
      els.sourceModal.classList.add("hidden");
      if (!isDesktopViewport() && store.sheetOpen) dismissMobileSheet();
    }
  });

  window.addEventListener("resize", () => {
    resizeCanvas(els.canvas, ctx);
    syncPanelShell();
    updateAlertOverflowMask();
    if (store.expedition && !camera.userMoved && !camera.followParty) {
      fitMap(store.expedition, els, { immediate: true });
    } else {
      wakeCanvas();
    }
  });

  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) wakeCanvas();
  });
}

let lastDrawMs = 0;

function frameLoop(nowMs) {
  if (!document.hidden) {
    resizeCanvas(els.canvas, ctx);
    const exp = store.expedition;
    const camState = stepCamera(exp, els);

    const coveredByTallDrawer =
      !isDesktopViewport() &&
      store.sheetOpen &&
      store.activeTab !== "inspect" &&
      store.activeTab !== "route";

    if (store.needsDraw || camState.active || (!coveredByTallDrawer && nowMs - lastDrawMs >= 40)) {
      store.needsDraw = false;
      lastDrawMs = nowMs;
      const planView = exp && store.plan ? getPlanView(exp, store.plan) : null;
      drawDungeonCanvas(ctx, exp, planView, camState, nowMs);
    }
  }
  requestAnimationFrame(frameLoop);
}

// ============================================================================
// Bootstrap
// ============================================================================

registerMonsterElement();
preloadMapSprites();
initFollowPreference();
syncFollowButton(false);
syncKeepAwake = setupKeepAwake();

bindCanvasGestures(els.canvas, {
  hitTest: (wx, wy) => hitTestWorld(store.expedition, wx, wy, camera.scale),
  onSelectTile: (area, tile) => selectTile(area, tile, false),
  onClearSelection: clearSelection,
  onResetFit: () => fitMap(store.expedition, els),
  onFollowBroken: () => syncFollowButton(true),
});
bindUiEvents();
syncPanelShell();
connectSessionStream();
requestAnimationFrame(frameLoop);
