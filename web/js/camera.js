// Vector camera (`focusWorld` + `insetOffset`) with multi-touch pan/pinch,
// cursor-anchored wheel zoom, and lock-free smooth party follow.

import {
  ROOM_SIZE,
  TILE_SIZE,
  getPartyWorldPos,
  isDesktopViewport,
  store,
  tileWorldCenter,
  wakeCanvas,
} from "./store.js";

const FOLLOW_STORAGE_KEY = "dd_map_peeker_follow_party_v1";

export const camera = {
  focusX: 0,
  focusY: 0,
  targetFocusX: 0,
  targetFocusY: 0,
  scale: 1.0,
  targetScale: 1.0,
  offsetX: 0,
  offsetY: 0,

  partyX: 0,
  partyY: 0,
  partyReady: false,

  initialized: false,
  userMoved: false,
  lastExpeditionKey: null,
  followParty: false,

  pointers: new Map(),
  dragStart: null,
  dragMoved: false,
  hadMultiTouch: false,
  pinchStartDist: 1,
  pinchStartScale: 1,
  pinchAnchorWorld: { x: 0, y: 0 },
  lastTapMs: 0,
  lastTapX: 0,
  lastTapY: 0,
};

export function camCenter() {
  return {
    x: camera.focusX - camera.offsetX / camera.scale,
    y: camera.focusY - camera.offsetY / camera.scale,
  };
}

export function screenToWorld(sx, sy, canvas) {
  const rect = canvas.getBoundingClientRect();
  const c = camCenter();
  return {
    x: (sx - rect.width / 2) / camera.scale + c.x,
    y: (sy - rect.height / 2) / camera.scale + c.y,
  };
}

export function worldToScreen(wx, wy, canvas) {
  const rect = canvas.getBoundingClientRect();
  const c = camCenter();
  return {
    x: (wx - c.x) * camera.scale + rect.width / 2,
    y: (wy - c.y) * camera.scale + rect.height / 2,
  };
}

export function initFollowPreference() {
  try {
    camera.followParty = localStorage.getItem(FOLLOW_STORAGE_KEY) === "1";
  } catch {
    camera.followParty = false;
  }
  return camera.followParty;
}

export function setFollowParty(enabled, { persist = true } = {}) {
  const next = Boolean(enabled);
  const changed = camera.followParty !== next;
  camera.followParty = next;
  if (persist) {
    try {
      localStorage.setItem(FOLLOW_STORAGE_KEY, next ? "1" : "0");
    } catch {
      // Ignore storage quota / privacy errors
    }
  }
  if (next && store.expedition) {
    const p = camera.partyReady ? { x: camera.partyX, y: camera.partyY } : getPartyWorldPos(store.expedition);
    if (p) {
      camera.targetFocusX = p.x;
      camera.targetFocusY = p.y;
      if (camera.targetScale < 0.75) camera.targetScale = 1.15;
    }
  }
  if (changed || next) wakeCanvas();
  return changed;
}

export function getVisibleWindow(els) {
  const rect = els.canvas.getBoundingClientRect();
  const viewW = rect.width;
  const viewH = rect.height;
  const desktop = isDesktopViewport();

  const top = Math.min(viewH, els.topHud ? els.topHud.offsetHeight : 68);
  let bottom = viewH;
  if (!desktop) {
    if (store.sheetOpen && els.sidePanel?.offsetHeight) {
      bottom = Math.max(top + 80, viewH - els.sidePanel.offsetHeight);
    } else if (els.mobileChrome?.offsetHeight) {
      bottom = Math.max(top + 80, els.mobileChrome.offsetTop);
    }
  }

  // Account for the compact top-right tool rail only when fitting full map bounds on narrow portrait screens
  const width = Math.max(120, viewW);
  const height = Math.max(96, bottom - top);
  const centerX = viewW / 2;
  const centerY = (top + bottom) / 2;

  return {
    viewW,
    viewH,
    width,
    height,
    offsetX: centerX - viewW / 2,
    offsetY: centerY - viewH / 2,
  };
}

export function computeMapBounds(exp) {
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const area of Object.values(exp.map.areas)) {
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

function fitScale(win, worldW, worldH, maxScale) {
  const padX = Math.min(isDesktopViewport() ? 32 : 14, win.width / 5);
  const padY = Math.min(16, win.height / 5);
  return Math.min(maxScale, (win.width - 2 * padX) / worldW, (win.height - 2 * padY) / worldH);
}

export function clampZoom(baseScale, factor) {
  return Math.max(Math.min(0.28, baseScale), Math.min(3.4, baseScale * factor));
}

export function fitMap(exp, els, { immediate = false, smartMobile = false } = {}) {
  if (!exp?.map) return;
  const win = getVisibleWindow(els);
  if (win.viewW <= 0 || win.viewH <= 0) return;

  const bounds = computeMapBounds(exp);
  const worldW = Math.max(ROOM_SIZE, bounds.maxX - bounds.minX);
  const worldH = Math.max(ROOM_SIZE, bounds.maxY - bounds.minY);
  const scale = fitScale(win, worldW, worldH, 2.2);

  const party = smartMobile && !isDesktopViewport() && scale < 0.52 ? getPartyWorldPos(exp) : null;
  if (party) {
    camera.targetFocusX = party.x;
    camera.targetFocusY = party.y;
    camera.targetScale = 0.78;
  } else {
    camera.targetFocusX = (bounds.minX + bounds.maxX) / 2;
    camera.targetFocusY = (bounds.minY + bounds.maxY) / 2;
    camera.targetScale = scale;
  }
  camera.userMoved = false;

  if (immediate || !camera.initialized) {
    camera.focusX = camera.targetFocusX;
    camera.focusY = camera.targetFocusY;
    camera.scale = camera.targetScale;
    camera.offsetX = win.offsetX;
    camera.offsetY = win.offsetY;
    camera.initialized = true;
  }
  wakeCanvas();
}

export function fitPlan(planView, els) {
  if (!planView || (planView.path.length <= 1 && !planView.actions.length)) {
    wakeCanvas();
    return;
  }
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const step of planView.path) {
    if (!step) continue;
    const p = tileWorldCenter(step.tile);
    const pad = step.area.kind === "room" ? ROOM_SIZE / 2 + 18 : TILE_SIZE / 2 + 16;
    if (p.x - pad < minX) minX = p.x - pad;
    if (p.x + pad > maxX) maxX = p.x + pad;
    if (p.y - pad < minY) minY = p.y - pad;
    if (p.y + pad > maxY) maxY = p.y + pad;
  }
  if (!Number.isFinite(minX)) return;

  const win = getVisibleWindow(els);
  if (win.viewW <= 0 || win.viewH <= 0) return;
  camera.targetFocusX = (minX + maxX) / 2;
  camera.targetFocusY = (minY + maxY) / 2;
  camera.targetScale = fitScale(win, Math.max(ROOM_SIZE * 2, maxX - minX), Math.max(ROOM_SIZE * 2, maxY - minY), 1.85);
  camera.userMoved = true;
  wakeCanvas();
}

export function focusWorld(wx, wy, desiredScale = null, onFollowBroken = null) {
  const scale = desiredScale ? Math.max(0.4, Math.min(2.8, desiredScale)) : Math.max(camera.targetScale, 1.12);
  if (camera.followParty && store.expedition) {
    const party = getPartyWorldPos(store.expedition);
    if (party && Math.hypot(wx - party.x, wy - party.y) <= 1) {
      camera.targetScale = scale;
      wakeCanvas();
      return;
    }
    setFollowParty(false);
    onFollowBroken?.();
  }
  camera.userMoved = true;
  camera.targetFocusX = wx;
  camera.targetFocusY = wy;
  camera.targetScale = scale;
  wakeCanvas();
}

export function stepCamera(exp, els) {
  const win = getVisibleWindow(els);
  const partyTarget = exp ? getPartyWorldPos(exp) : null;

  let partyMoving = false;
  if (partyTarget) {
    if (!camera.partyReady) {
      camera.partyX = partyTarget.x;
      camera.partyY = partyTarget.y;
      camera.partyReady = true;
    } else {
      const pdx = partyTarget.x - camera.partyX;
      const pdy = partyTarget.y - camera.partyY;
      if (Math.abs(pdx) > 0.08 || Math.abs(pdy) > 0.08) {
        camera.partyX += pdx * 0.24;
        camera.partyY += pdy * 0.24;
        partyMoving = true;
      } else {
        camera.partyX = partyTarget.x;
        camera.partyY = partyTarget.y;
      }
    }
  }

  if (camera.followParty && camera.partyReady) {
    camera.targetFocusX = camera.partyX;
    camera.targetFocusY = camera.partyY;
    if (!camera.initialized) {
      camera.focusX = camera.partyX;
      camera.focusY = camera.partyY;
      camera.scale = 1.15;
      camera.targetScale = 1.15;
      camera.offsetX = win.offsetX;
      camera.offsetY = win.offsetY;
      camera.initialized = true;
    }
  }

  const ease = 0.22;
  const odx = win.offsetX - camera.offsetX;
  const ody = win.offsetY - camera.offsetY;
  const offsetMoving = Math.abs(odx) > 0.25 || Math.abs(ody) > 0.25;
  if (offsetMoving) {
    camera.offsetX += odx * ease;
    camera.offsetY += ody * ease;
  } else {
    camera.offsetX = win.offsetX;
    camera.offsetY = win.offsetY;
  }

  const fdx = camera.targetFocusX - camera.focusX;
  const fdy = camera.targetFocusY - camera.focusY;
  const sds = camera.targetScale - camera.scale;
  const camMoving = Math.abs(fdx) > 0.06 || Math.abs(fdy) > 0.06 || Math.abs(sds) > 0.0006;

  if (camMoving) {
    const posEase = camera.followParty ? 0.32 : ease;
    camera.focusX += fdx * posEase;
    camera.focusY += fdy * posEase;
    camera.scale += sds * ease;
  } else {
    camera.focusX = camera.targetFocusX;
    camera.focusY = camera.targetFocusY;
    camera.scale = camera.targetScale;
  }

  const c = camCenter();
  return {
    viewW: win.viewW,
    viewH: win.viewH,
    camX: c.x,
    camY: c.y,
    scale: camera.scale,
    partyPos: partyTarget ? { x: camera.partyX, y: camera.partyY } : null,
    active: camera.pointers.size > 0 || camMoving || partyMoving || offsetMoving,
  };
}

export function bindCanvasGestures(
  canvas,
  { hitTest, onSelectTile, onClearSelection, onResetFit, onFollowBroken }
) {
  function reanchorPinch() {
    const pts = Array.from(camera.pointers.values());
    if (pts.length < 2) return;
    const [a, b] = pts;
    const rect = canvas.getBoundingClientRect();
    const midX = (a.x + b.x) / 2 - rect.left;
    const midY = (a.y + b.y) / 2 - rect.top;
    camera.pinchStartDist = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    camera.pinchStartScale = camera.scale;
    camera.pinchAnchorWorld = screenToWorld(midX, midY, canvas);
  }

  canvas.addEventListener("pointerdown", (ev) => {
    canvas.setPointerCapture(ev.pointerId);
    camera.pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });
    wakeCanvas();

    if (camera.pointers.size === 1) {
      camera.hadMultiTouch = false;
      camera.dragStart = {
        x: ev.clientX,
        y: ev.clientY,
        focusX: camera.focusX,
        focusY: camera.focusY,
      };
      camera.dragMoved = false;
    } else {
      camera.hadMultiTouch = true;
      camera.dragStart = null;
      camera.dragMoved = true;
      if (camera.pointers.size === 2) reanchorPinch();
    }
  });

  canvas.addEventListener("pointermove", (ev) => {
    if (!camera.pointers.has(ev.pointerId)) return;
    camera.pointers.set(ev.pointerId, { x: ev.clientX, y: ev.clientY });

    if (camera.pointers.size === 1 && !camera.hadMultiTouch && camera.dragStart) {
      let dx = ev.clientX - camera.dragStart.x;
      let dy = ev.clientY - camera.dragStart.y;
      if (!camera.dragMoved && Math.hypot(dx, dy) > 6) {
        if (camera.followParty) {
          camera.dragStart = {
            x: ev.clientX,
            y: ev.clientY,
            focusX: camera.focusX,
            focusY: camera.focusY,
          };
          dx = 0;
          dy = 0;
          setFollowParty(false);
          onFollowBroken?.();
        }
        camera.dragMoved = true;
        camera.userMoved = true;
      }
      if (camera.dragMoved) {
        camera.focusX = camera.dragStart.focusX - dx / camera.scale;
        camera.focusY = camera.dragStart.focusY - dy / camera.scale;
        camera.targetFocusX = camera.focusX;
        camera.targetFocusY = camera.focusY;
        wakeCanvas();
      }
    } else if (camera.pointers.size === 2) {
      const [a, b] = Array.from(camera.pointers.values());
      const dist = Math.hypot(b.x - a.x, b.y - a.y) || 1;
      const nextScale = clampZoom(camera.pinchStartScale, dist / camera.pinchStartDist);
      camera.scale = nextScale;
      camera.targetScale = nextScale;

      if (!camera.followParty) {
        const rect = canvas.getBoundingClientRect();
        const midX = (a.x + b.x) / 2 - rect.left;
        const midY = (a.y + b.y) / 2 - rect.top;
        camera.userMoved = true;
        const nextCamX = camera.pinchAnchorWorld.x - (midX - rect.width / 2) / nextScale;
        const nextCamY = camera.pinchAnchorWorld.y - (midY - rect.height / 2) / nextScale;
        camera.focusX = nextCamX + camera.offsetX / nextScale;
        camera.focusY = nextCamY + camera.offsetY / nextScale;
        camera.targetFocusX = camera.focusX;
        camera.targetFocusY = camera.focusY;
      }
      wakeCanvas();
    }
  });

  function onPointerEnd(ev) {
    if (!camera.pointers.has(ev.pointerId)) return;
    const wasTap =
      camera.pointers.size === 1 && !camera.dragMoved && !camera.hadMultiTouch && ev.type === "pointerup";
    camera.pointers.delete(ev.pointerId);

    if (camera.pointers.size === 2) {
      reanchorPinch();
    } else if (camera.pointers.size === 1 && !camera.hadMultiTouch) {
      const rem = Array.from(camera.pointers.values())[0];
      camera.dragStart = {
        x: rem.x,
        y: rem.y,
        focusX: camera.focusX,
        focusY: camera.focusY,
      };
    } else {
      camera.dragStart = null;
      if (camera.pointers.size === 0) camera.hadMultiTouch = false;
    }

    if (wasTap) {
      const now = performance.now();
      const rect = canvas.getBoundingClientRect();
      const sx = ev.clientX - rect.left;
      const sy = ev.clientY - rect.top;
      const world = screenToWorld(sx, sy, canvas);
      const hit = hitTest(world.x, world.y);

      const isDoubleTap =
        now - camera.lastTapMs < 300 && Math.hypot(sx - camera.lastTapX, sy - camera.lastTapY) < 32;

      if (hit) {
        onSelectTile(hit.area, hit.tile);
      } else if (isDoubleTap) {
        if (camera.followParty) {
          camera.targetScale = camera.targetScale < 1.35 ? Math.min(2.2, camera.targetScale * 1.65) : 0.95;
          wakeCanvas();
        } else if (camera.targetScale < 1.15) {
          focusWorld(world.x, world.y, Math.min(2.0, camera.targetScale * 1.9), onFollowBroken);
        } else {
          onResetFit();
        }
        camera.lastTapMs = 0;
        return;
      } else {
        onClearSelection();
      }

      camera.lastTapMs = now;
      camera.lastTapX = sx;
      camera.lastTapY = sy;
    }
  }

  canvas.addEventListener("pointerup", onPointerEnd);
  canvas.addEventListener("pointercancel", onPointerEnd);

  canvas.addEventListener(
    "wheel",
    (ev) => {
      ev.preventDefault();
      const factor = ev.deltaY < 0 ? 1.15 : 0.87;
      const nextScale = clampZoom(camera.targetScale, factor);
      if (camera.followParty) {
        camera.targetScale = nextScale;
        wakeCanvas();
        return;
      }
      const rect = canvas.getBoundingClientRect();
      const sx = ev.clientX - rect.left;
      const sy = ev.clientY - rect.top;
      const before = screenToWorld(sx, sy, canvas);
      camera.userMoved = true;
      camera.targetScale = nextScale;
      const nextCamX = before.x - (sx - rect.width / 2) / nextScale;
      const nextCamY = before.y - (sy - rect.height / 2) / nextScale;
      camera.targetFocusX = nextCamX + camera.offsetX / nextScale;
      camera.targetFocusY = nextCamY + camera.offsetY / nextScale;
      wakeCanvas();
    },
    { passive: false }
  );
}
