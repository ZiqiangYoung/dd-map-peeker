pub mod network;
pub mod state;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::net::TcpListener;

use crate::error::Result;
use crate::game::assets::ResolvedAsset;
use crate::game::planner::PlanMode;
use crate::web::network::{detect_lan_ipv4s, render_terminal_qr};
use crate::web::state::{SwitchSourceRequest, WebAppState};

const INDEX_HTML: &str = include_str!("../../web/index.html");
const STYLE_CSS: &str = include_str!("../../web/style.css");
const NO_SLEEP_JS: &str = include_str!("../../web/vendor/NoSleep.min.js");
const MONSTERS_JS: &str = include_str!("../../web/monsters.js");
const APP_JS: &str = include_str!("../../web/app.js");

/// Build the complete Axum router (reusable for both production server and integration tests).
pub fn build_router(state: Arc<WebAppState>) -> Router {
    Router::new()
        .route("/", get(index_handler))
        .route("/static/style.css", get(style_handler))
        .route(
            "/static/NoSleep.min.js",
            get(|| async { javascript(NO_SLEEP_JS) }),
        )
        .route(
            "/static/monsters.js",
            get(|| async { javascript(MONSTERS_JS) }),
        )
        .route("/static/app.js", get(|| async { javascript(APP_JS) }))
        .route("/api/state", get(api_state_handler))
        .route("/api/route", get(api_route_handler))
        .route("/api/plan", get(api_plan_handler))
        .route("/api/source", post(api_switch_source_handler))
        .route("/ws", get(ws_handler))
        .route("/assets/map/{name}", get(asset_map_handler))
        .route("/assets/ui/{name}", get(asset_ui_handler))
        .route("/assets/supply/{id}", get(asset_supply_handler))
        .route("/assets/loot/{item_type}/{id}", get(asset_loot_handler))
        .route("/assets/hero/{class_id}/{variant}", get(asset_hero_handler))
        .route("/assets/monster/{id}", get(asset_monster_handler))
        .route("/assets/monster/{id}/idle", get(monster_idle_handler))
        .route("/assets/bg/{dungeon_id}", get(asset_bg_handler))
        .with_state(state)
}

/// Start the LAN-accessible Axum HTTP + WebSocket server with terminal QR code banner.
pub async fn serve(host: &str, port: u16, state: Arc<WebAppState>) -> Result<()> {
    let bind_addr = format!("{host}:{port}");
    let listener = TcpListener::bind(&bind_addr).await?;
    let local_addr = listener.local_addr()?;

    print_startup_banner(local_addr, &state).await;

    let app = build_router(state);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn print_startup_banner(addr: SocketAddr, state: &WebAppState) {
    let port = addr.port();
    let lan_ips = detect_lan_ipv4s();
    let env = state.current_envelope().await;

    println!();
    println!("╔══════════════════════════════════════════════════════════════╗");
    println!("║          DARKEST DUNGEON · 远征全图透视 Web 服务             ║");
    println!("║       严格只读 · 零存档写入 · 局域网免鉴权 · 实时推送        ║");
    println!("╚══════════════════════════════════════════════════════════════╝");
    println!();
    println!("  本机访问 : http://127.0.0.1:{port}");
    for (idx, ip) in lan_ips.iter().enumerate() {
        let tag = if idx == 0 { " (推荐手机扫码/访问)" } else { "" };
        println!("  局域网   : http://{ip}:{port}{tag}");
    }

    if let Some(dir) = &env.game_dir {
        println!("  原版素材 : ✓ 已关联本地游戏目录 ({dir})");
    } else {
        println!("  原版素材 : ℹ 未检测到本地安装目录，已启用内置矢量图元 (可用 --game-dir 指定)");
    }

    let loc = state.localization();
    if loc.has_official_localization() {
        println!(
            "  官方汉化 : ✓ 已加载官方简体中文 XML ({} 份词表，共 {} 条)",
            loc.loaded_file_count(),
            loc.official_entry_count()
        );
    } else {
        println!("  官方汉化 : ℹ 未检测到官方 XML 本地化文件，已启用内置中文词典回退");
    }

    let mash = state.mash_catalog();
    if mash.is_loaded() {
        println!(
            "  敌方阵容 : ✓ 已加载原版遭遇表 ({} 份配置，覆盖 {} 组区域难度)",
            mash.loaded_file_count(),
            mash.table_count()
        );
    } else {
        println!("  敌方阵容 : ℹ 未检测到本地游戏目录遭遇表，仅 DEMO 模式展示阵容");
    }

    match &env.active_source {
        state::ActiveSource::Demo => {
            println!("  当前存档 : DEMO 内置演示远征");
        }
        state::ActiveSource::Profile { label, dir } => {
            println!("  当前存档 : {label} ({})", dir.display());
        }
        state::ActiveSource::None => {
            println!("  当前存档 : 暂未找到本地存档（网页内可随时切换 DEMO 预览）");
        }
    }

    if let Some(primary_ip) = lan_ips.first() {
        let url = format!("http://{primary_ip}:{port}");
        println!();
        println!("  手机扫码直达 ({url}):");
        if let Some(qr) = render_terminal_qr(&url) {
            print!("{qr}");
        }
    }

    println!("  按 Ctrl+C 停止服务。");
    println!();
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

async fn index_handler() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-cache")],
        Html(INDEX_HTML),
    )
}

async fn style_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        STYLE_CSS,
    )
}

fn javascript(script: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        script,
    )
}

async fn api_state_handler(State(state): State<Arc<WebAppState>>) -> impl IntoResponse {
    let envelope = state.current_envelope().await;
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        Json(envelope),
    )
}

#[derive(Debug, Deserialize)]
struct RouteQuery {
    to: String,
    tile: Option<usize>,
}

async fn api_route_handler(
    State(state): State<Arc<WebAppState>>,
    Query(query): Query<RouteQuery>,
) -> Response {
    match state.compute_route_to(&query.to, query.tile).await {
        Some(plan) => (
            [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
            Json(plan),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct PlanQuery {
    mode: PlanMode,
}

async fn api_plan_handler(
    State(state): State<Arc<WebAppState>>,
    Query(query): Query<PlanQuery>,
) -> Response {
    match state.compute_auto_plan(query.mode).await {
        Some(plan) => (
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            ],
            Json(plan),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn api_switch_source_handler(
    State(state): State<Arc<WebAppState>>,
    Json(req): Json<SwitchSourceRequest>,
) -> impl IntoResponse {
    let envelope = state.switch_source(req).await;
    (
        [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
        Json(envelope),
    )
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<WebAppState>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws_socket(socket, state))
}

async fn handle_ws_socket(socket: WebSocket, state: Arc<WebAppState>) {
    let mut rx = state.subscribe();
    let (mut sender, mut receiver) = socket.split();

    // Immediately push current state upon connection
    let initial = state.current_envelope_json().await;
    if sender
        .send(Message::Text((*initial).clone().into()))
        .await
        .is_err()
    {
        return;
    }

    let send_task = tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(payload) => {
                    if sender
                        .send(Message::Text((*payload).clone().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // Skip intermediate frames; the next broadcast will deliver full state
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    // Keep draining incoming frames (pings/pongs/close) so the socket stays alive cleanly
    while let Some(Ok(msg)) = receiver.next().await {
        if matches!(msg, Message::Close(_)) {
            break;
        }
    }

    send_task.abort();
}

fn asset_response(asset: Option<ResolvedAsset>) -> Response {
    let Some(asset) = asset else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cache = if asset.is_original {
        "public, max-age=86400"
    } else {
        "public, max-age=3600"
    };
    let mut resp = Response::new(asset.bytes.into());
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(asset.content_type),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    resp
}

async fn asset_map_handler(
    State(state): State<Arc<WebAppState>>,
    Path(name): Path<String>,
) -> Response {
    asset_response(state.assets().map_icon(&name))
}

async fn asset_ui_handler(
    State(state): State<Arc<WebAppState>>,
    Path(name): Path<String>,
) -> Response {
    asset_response(state.assets().ui_asset(&name))
}

async fn asset_supply_handler(
    State(state): State<Arc<WebAppState>>,
    Path(id): Path<String>,
) -> Response {
    asset_response(state.assets().supply_icon(&id))
}

async fn asset_loot_handler(
    State(state): State<Arc<WebAppState>>,
    Path((item_type, id)): Path<(String, String)>,
) -> Response {
    asset_response(state.assets().loot_icon(&item_type, &id))
}

async fn asset_hero_handler(
    State(state): State<Arc<WebAppState>>,
    Path((class_id, variant)): Path<(String, u8)>,
) -> Response {
    asset_response(state.assets().hero_portrait(&class_id, variant))
}

async fn asset_monster_handler(
    State(state): State<Arc<WebAppState>>,
    Path(id): Path<String>,
) -> Response {
    // Decoding and resizing an uncached atlas can occupy a runtime worker.
    tokio::task::spawn_blocking(move || asset_response(state.assets().monster_sprite(&id)))
        .await
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn monster_idle_handler(
    State(state): State<Arc<WebAppState>>,
    Path(id): Path<String>,
) -> Response {
    // Bound the simultaneous mesh and texture allocations for long drawers.
    static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let permit = WORKERS.acquire().await.expect("static semaphore");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        asset_response(state.assets().monster_animation(&id))
    })
    .await
    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn asset_bg_handler(
    State(state): State<Arc<WebAppState>>,
    Path(dungeon_id): Path<String>,
) -> Response {
    asset_response(state.assets().dungeon_background(&dungeon_id))
}
