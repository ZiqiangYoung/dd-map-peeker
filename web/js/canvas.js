// Authentic Darkest Dungeon High-DPI Canvas Renderer & Adaptive Touch Hit-Testing.

import { computeMapBounds } from "./camera.js";
import {
  INDICATOR_H,
  INDICATOR_W,
  MAP_SPRITE_NAMES,
  PLAN_MODES,
  ROOM_SIZE,
  TILE_SIZE,
  corridorSemanticStroke,
  markerOpacity,
  resolveCorridorMarker,
  resolveRoomSprites,
  shortRoomId,
  store,
  tileWorldCenter,
  wakeCanvas,
} from "./store.js";

const sprites = new Map();

export function preloadMapSprites() {
  for (const name of MAP_SPRITE_NAMES) {
    const img = new Image();
    img.decoding = "async";
    img.onload = () => {
      sprites.set(name, img);
      wakeCanvas();
    };
    img.src = `/assets/map/${name}`;
  }
}

export function resizeCanvas(canvas, ctx) {
  const rect = canvas.getBoundingClientRect();
  const dpr = Math.min(window.devicePixelRatio || 1, 4.5);
  const targetW = Math.max(1, Math.round(rect.width * dpr));
  const targetH = Math.max(1, Math.round(rect.height * dpr));
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
    store.needsDraw = true;
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";
}

export function hitTestWorld(exp, wx, wy, camScale) {
  if (!exp?.map) return null;

  const minTouchWorld = 22 / Math.max(0.28, camScale);
  const areas = Object.values(exp.map.areas);

  // 1. Rooms take visual z-order priority
  const roomHalf = Math.max(ROOM_SIZE / 2 + 4, minTouchWorld * 0.95);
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
        bestRoom = { area: area.id, tile: 0 };
      }
    }
  }
  if (bestRoom) return bestRoom;

  // 2. Corridor tiles (favoring notable events under wide thumb touch)
  const tileReach = Math.max(TILE_SIZE / 2 + 5, minTouchWorld);
  let bestTile = null;
  let bestScore = Infinity;
  for (const area of areas) {
    if (area.kind !== "corridor") continue;
    for (let i = 0; i < area.tiles.length; i++) {
      const tile = area.tiles[i];
      const p = tileWorldCenter(tile);
      const dx = wx - p.x;
      const dy = wy - p.y;
      if (Math.abs(dx) <= tileReach && Math.abs(dy) <= tileReach) {
        let score = dx * dx + dy * dy;
        if (tile.content !== "empty" || tile.curio) score *= 0.78;
        if (score < bestScore) {
          bestScore = score;
          bestTile = { area: area.id, tile: i };
        }
      }
    }
  }
  return bestTile;
}

export function drawDungeonCanvas(ctx, exp, planView, camState, nowMs) {
  const { viewW, viewH, camX, camY, scale, partyPos } = camState;
  ctx.clearRect(0, 0, viewW, viewH);
  if (!exp?.map) return;

  ctx.save();
  ctx.translate(viewW / 2, viewH / 2);
  ctx.scale(scale, scale);
  ctx.translate(-camX, -camY);

  // 0. Obsidian stage plate & subtle 24px stone grid
  const bounds = computeMapBounds(exp);
  drawStagePlate(ctx, bounds, scale);

  const corridors = [];
  const rooms = [];
  for (const area of Object.values(exp.map.areas)) {
    if (area.kind === "room") rooms.push(area);
    else corridors.push(area);
  }

  // 1. Secret passage dashed golden connector
  drawSecretLinks(ctx, corridors, exp.map.areas, nowMs);

  // 2. Corridor tiles (drawn beneath rooms so doorway tiles tuck cleanly)
  for (const corr of corridors) {
    for (const tile of corr.tiles) {
      drawCorridorTile(ctx, tile, nowMs, scale);
    }
  }

  // 3. Auto-plan route runs
  if (planView) {
    drawPlanOverlay(ctx, planView, nowMs, scale);
  }

  // 4. Room tiles (64x64)
  for (const room of rooms) {
    drawRoomTile(ctx, room, exp.dungeon.id, nowMs, scale);
  }

  // 5. Selected corridor tile bracket
  if (store.selection) {
    const selArea = exp.map.areas[store.selection.area];
    if (selArea?.kind === "corridor") {
      const selTile = selArea.tiles[store.selection.tile];
      if (selTile) {
        const p = tileWorldCenter(selTile);
        drawSelectionBrackets(
          ctx,
          p.x - TILE_SIZE / 2 - 3,
          p.y - TILE_SIZE / 2 - 3,
          TILE_SIZE + 6,
          TILE_SIZE + 6,
          7,
          scale
        );
      }
    }
  }

  // 6. Auto-plan turnaround & numbered action badges
  if (planView) {
    drawPlanMarkers(ctx, planView, nowMs, scale);
  }

  // 7. Bouncing party torch indicator
  if (partyPos) {
    drawPartyIndicator(ctx, partyPos.x, partyPos.y, nowMs);
  }

  ctx.restore();
}

function drawStagePlate(ctx, bounds, camScale) {
  const pad = 34;
  const x = Math.floor((bounds.minX - pad) / TILE_SIZE) * TILE_SIZE;
  const y = Math.floor((bounds.minY - pad) / TILE_SIZE) * TILE_SIZE;
  const maxX = Math.ceil((bounds.maxX + pad) / TILE_SIZE) * TILE_SIZE;
  const maxY = Math.ceil((bounds.maxY + pad) / TILE_SIZE) * TILE_SIZE;
  const w = maxX - x;
  const h = maxY - y;

  ctx.save();
  ctx.beginPath();
  if (typeof ctx.roundRect === "function") ctx.roundRect(x, y, w, h, 18);
  else ctx.rect(x, y, w, h);
  ctx.fillStyle = "rgba(6, 6, 7, 0.82)";
  ctx.fill();
  ctx.strokeStyle = "rgba(200, 180, 110, 0.12)";
  ctx.lineWidth = Math.max(1, 1.2 / camScale);
  ctx.stroke();

  ctx.beginPath();
  ctx.strokeStyle = "rgba(186, 178, 158, 0.055)";
  ctx.lineWidth = Math.max(0.6, 0.9 / camScale);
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

function drawSecretLinks(ctx, corridors, areasMap, nowMs) {
  const pulse = 0.58 + 0.34 * Math.sin(nowMs * 0.003);
  for (const corr of corridors) {
    for (const tile of corr.tiles) {
      if (tile.content === "secret_entrance" && tile.door_to && areasMap[tile.door_to]?.tiles?.[0]) {
        const a = tileWorldCenter(tile);
        const b = tileWorldCenter(areasMap[tile.door_to].tiles[0]);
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

function drawCorridorTile(ctx, tile, nowMs, camScale) {
  const p = tileWorldCenter(tile);
  const x = p.x - TILE_SIZE / 2;
  const y = p.y - TILE_SIZE / 2;

  const isVisited = tile.knowledge === "visited";
  const baseImg = sprites.get(isVisited ? "hall_clear" : "hall_dim");
  if (baseImg) {
    ctx.drawImage(baseImg, x, y, TILE_SIZE, TILE_SIZE);
  } else {
    ctx.fillStyle = isVisited ? "#68645c" : "#2e2d29";
    ctx.fillRect(x, y, TILE_SIZE, TILE_SIZE);
  }

  const markerName = resolveCorridorMarker(tile);
  const opacity = markerOpacity(tile);
  if (markerName) {
    const markerImg = sprites.get(markerName);
    if (markerImg) {
      if (opacity < 1) {
        ctx.save();
        ctx.globalAlpha *= opacity;
      }
      ctx.drawImage(markerImg, x, y, TILE_SIZE, TILE_SIZE);
      if (opacity < 1) ctx.restore();
    }
  }

  if (tile.is_quest_target) {
    const glow = 0.65 + 0.35 * Math.sin(nowMs * 0.0045);
    ctx.save();
    ctx.strokeStyle = `rgba(255, 224, 112, ${glow.toFixed(3)})`;
    ctx.lineWidth = 2.2;
    ctx.strokeRect(x + 0.8, y + 0.8, TILE_SIZE - 1.6, TILE_SIZE - 1.6);
    drawQuestStar(ctx, x + TILE_SIZE - 4, y + 4, 5.8);
    ctx.restore();
  } else if (tile.curio?.risk === "danger") {
    const glow = 0.6 + 0.4 * Math.sin(nowMs * 0.006);
    ctx.save();
    ctx.strokeStyle = `rgba(255, 58, 42, ${glow.toFixed(3)})`;
    ctx.lineWidth = 2.2;
    ctx.strokeRect(x + 0.8, y + 0.8, TILE_SIZE - 1.6, TILE_SIZE - 1.6);
    ctx.restore();
  } else if (camScale < 0.9) {
    const rim = corridorSemanticStroke(tile);
    if (rim) {
      ctx.save();
      ctx.globalAlpha *= opacity;
      ctx.strokeStyle = rim;
      ctx.lineWidth = Math.max(1, Math.min(2.2, 1.35 / camScale));
      ctx.strokeRect(x + 0.8, y + 0.8, TILE_SIZE - 1.6, TILE_SIZE - 1.6);
      ctx.restore();
    }
  }
}

function drawRoomTile(ctx, room, dungeonId, nowMs, camScale) {
  const tile = room.tiles[0];
  if (!tile) return;
  const p = tileWorldCenter(tile);
  const x = p.x - ROOM_SIZE / 2;
  const y = p.y - ROOM_SIZE / 2;

  const spec = resolveRoomSprites(room, dungeonId);
  const visited = room.knowledge === "visited";

  ctx.fillStyle = "rgba(0, 0, 0, 0.78)";
  ctx.fillRect(x - 2, y - 1, ROOM_SIZE + 4, ROOM_SIZE + 5);

  const baseImg = sprites.get(spec.base);
  if (baseImg) {
    ctx.drawImage(baseImg, x, y, ROOM_SIZE, ROOM_SIZE);
  } else {
    ctx.fillStyle = "#2b2a27";
    ctx.fillRect(x, y, ROOM_SIZE, ROOM_SIZE);
  }

  if (visited) {
    const visitedImg = sprites.get("marker_room_visited");
    if (visitedImg) ctx.drawImage(visitedImg, x, y, ROOM_SIZE, ROOM_SIZE);
  }

  if (spec.inset) {
    const insetImg = sprites.get(spec.inset);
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

  if (spec.secretBadge) {
    const pulse = 0.65 + 0.35 * Math.sin(nowMs * 0.0035);
    ctx.save();
    ctx.strokeStyle = `rgba(248, 206, 84, ${pulse.toFixed(3)})`;
    ctx.lineWidth = 2.4;
    ctx.strokeRect(x - 1, y - 1, ROOM_SIZE + 2, ROOM_SIZE + 2);
    const starImg = sprites.get("marker_secret");
    if (starImg) ctx.drawImage(starImg, x + ROOM_SIZE - 19, y - 5, 22, 22);
    ctx.restore();
  }

  const questRoom = Boolean(spec.questBadge || tile.is_quest_target);
  if (questRoom) {
    const pulse = 0.6 + 0.4 * Math.sin(nowMs * 0.0045);
    ctx.save();
    ctx.strokeStyle = `rgba(255, 220, 102, ${pulse.toFixed(3)})`;
    ctx.lineWidth = 2.5;
    ctx.strokeRect(x - 2, y - 2, ROOM_SIZE + 4, ROOM_SIZE + 4);
    drawQuestStar(ctx, x + ROOM_SIZE - 3, y + 3, 8.5);
    ctx.restore();
  } else if (tile.curio?.risk === "danger") {
    const pulse = 0.55 + 0.45 * Math.sin(nowMs * 0.006);
    ctx.save();
    ctx.strokeStyle = `rgba(255, 58, 42, ${pulse.toFixed(3)})`;
    ctx.lineWidth = 2.4;
    ctx.strokeRect(x - 2, y - 2, ROOM_SIZE + 4, ROOM_SIZE + 4);
    ctx.restore();
  }

  drawRoomIdTag(ctx, room, x, y, visited, questRoom, camScale);

  if (store.selection?.area === room.id) {
    drawSelectionBrackets(ctx, x - 5, y - 5, ROOM_SIZE + 10, ROOM_SIZE + 10, 13, camScale);
  }
}

function drawRoomIdTag(ctx, room, roomX, roomY, visited, isQuest, camScale) {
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

function drawPlanOverlay(ctx, view, nowMs, camScale) {
  const meta = PLAN_MODES[store.planMode] || PLAN_MODES.fastest;
  const strokeScale = Math.max(0.95, Math.min(1.55, 0.85 / Math.max(0.32, camScale)));
  ctx.save();
  ctx.lineCap = "round";
  ctx.lineJoin = "round";

  for (const passBack of [false, true]) {
    for (const run of view.runs) {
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

      ctx.strokeStyle = run.isBack ? meta.backtrackStroke : meta.forwardStroke;
      ctx.lineWidth = (run.isBack ? 3.0 : 3.7) * strokeScale;
      ctx.setLineDash(run.isBack ? [5 * strokeScale, 5 * strokeScale] : [9 * strokeScale, 6 * strokeScale]);
      ctx.lineDashOffset = -(nowMs * (run.isBack ? 0.032 : 0.026));
      ctx.stroke();
    }
  }
  ctx.restore();
}

function drawPlanMarkers(ctx, view, nowMs, camScale) {
  const meta = PLAN_MODES[store.planMode] || PLAN_MODES.fastest;
  const pulse = 0.72 + 0.28 * Math.sin(nowMs * 0.005);
  const ms = Math.max(0.95, Math.min(1.75, 0.86 / Math.max(0.32, camScale)));

  for (const tile of view.turns) {
    const p = tileWorldCenter(tile);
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

  for (const [index, action] of view.actions.entries()) {
    if (!action.target) continue;
    const { area, tile } = action.target;
    const p = tileWorldCenter(tile);
    const isRoom = area.kind === "room";
    const radius = (isRoom ? 11 : 9.6) * ms;
    const offset = action.slot * radius * 2;
    const bx = (isRoom ? p.x - ROOM_SIZE / 2 + 7 : p.x + 10) + offset;
    const by = isRoom ? p.y - ROOM_SIZE / 2 + 7 : p.y - 10;
    ctx.save();
    ctx.beginPath();
    ctx.arc(bx, by, radius + 1.5 * ms, 0, Math.PI * 2);
    ctx.fillStyle = "rgba(4, 4, 5, 0.92)";
    ctx.fill();

    ctx.beginPath();
    ctx.arc(bx, by, radius, 0, Math.PI * 2);
    ctx.fillStyle = action.kind === "objective" ? "#f5cc58" : meta.badgeFill;
    ctx.fill();

    ctx.fillStyle = "#080706";
    ctx.font = `800 ${((isRoom ? 11.8 : 10.5) * ms).toFixed(1)}px system-ui, sans-serif`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(String(index + 1), bx, by + 0.5 * ms);
    ctx.restore();
  }
}

function drawPartyIndicator(ctx, wx, wy, nowMs) {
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

  const img = sprites.get("indicator");
  if (img) {
    const w = INDICATOR_W * scale;
    const h = INDICATOR_H * scale;
    ctx.drawImage(img, wx - w / 2, wy - h / 2 + bounceY, w, h);
  }
}

function drawSelectionBrackets(ctx, x, y, w, h, arm, camScale) {
  const lw = Math.max(2.4, Math.min(4.2, 2.2 / Math.max(0.35, camScale)));
  ctx.save();
  ctx.strokeStyle = "rgba(0, 0, 0, 0.85)";
  ctx.lineWidth = lw + 2;
  traceCorners(ctx, x, y, w, h, arm);
  ctx.stroke();

  ctx.strokeStyle = "#ffe58c";
  ctx.lineWidth = lw;
  traceCorners(ctx, x, y, w, h, arm);
  ctx.stroke();
  ctx.restore();
}

function traceCorners(ctx, x, y, w, h, arm) {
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

function drawQuestStar(ctx, cx, cy, radius) {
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
