pub mod lan;
pub mod session;
pub mod watch;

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

use crate::data::assets::ResolvedAsset;
use crate::error::Result;
use crate::expedition::plan::PlanMode;
use crate::server::lan::{detect_lan_ipv4s, render_terminal_qr};
use crate::server::session::{ActiveSource, Session, SwitchSourceRequest};

const INDEX_HTML: &str = include_str!("../../web/index.html");
const STYLE_CSS: &str = include_str!("../../web/style.css");
const NO_SLEEP_JS: &str = include_str!("../../web/vendor/NoSleep.min.js");
const JS_APP: &str = include_str!("../../web/js/app.js");
const JS_STORE: &str = include_str!("../../web/js/store.js");
const JS_CAMERA: &str = include_str!("../../web/js/camera.js");
const JS_CANVAS: &str = include_str!("../../web/js/canvas.js");
const JS_UI: &str = include_str!("../../web/js/ui.js");
const JS_MONSTERS: &str = include_str!("../../web/js/monsters.js");

/// Build the complete Axum router (shared by production server and integration tests).
pub fn build_router(session: Arc<Session>) -> Router {
    Router::new()
        .route("/", get(index_handler))
        .route("/static/{*path}", get(static_handler))
        .route("/api/session", get(api_session_handler))
        .route("/api/profiles", get(api_profiles_handler))
        .route("/api/source", post(api_switch_source_handler))
        .route("/api/plan", get(api_plan_handler))
        .route("/ws", get(ws_handler))
        .route("/assets/map/{name}", get(asset_map_handler))
        .route("/assets/ui/{name}", get(asset_ui_handler))
        .route("/assets/supply/{id}", get(asset_supply_handler))
        .route("/assets/loot/{kind}/{id}", get(asset_loot_handler))
        .route("/assets/hero/{class_id}/{skin}", get(asset_hero_handler))
        .route("/assets/monster/{id}", get(asset_monster_handler))
        .route("/assets/monster/{id}/idle", get(asset_monster_idle_handler))
        .route("/assets/backdrop/{dungeon_id}", get(asset_backdrop_handler))
        .with_state(session)
}

/// Start the LAN-accessible Axum HTTP + WebSocket server with terminal QR code banner.
pub async fn serve(host: &str, port: u16, session: Arc<Session>) -> Result<()> {
    let bind_addr = format!("{host}:{port}");
    let listener = TcpListener::bind(&bind_addr).await?;
    let local_addr = listener.local_addr()?;

    print_startup_banner(local_addr, &session);

    let app = build_router(session);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

fn print_startup_banner(addr: SocketAddr, session: &Session) {
    let port = addr.port();
    let lan_ips = detect_lan_ipv4s();
    let frame = session.current_frame();
    let game = session.game();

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

    if let Some(dir) = &frame.capabilities.game_dir {
        println!("  原版素材 : ✓ 已关联本地游戏目录 ({dir})");
    } else {
        println!("  原版素材 : ℹ 未检测到本地安装目录，已启用内置矢量图元 (可用 --game-dir 指定)");
    }

    if game.locale.has_official_strings() {
        println!(
            "  官方汉化 : ✓ 已加载官方简体中文 XML ({} 份词表，共 {} 条)",
            game.locale.loaded_file_count(),
            game.locale.official_entry_count()
        );
    } else {
        println!("  官方汉化 : ℹ 未检测到官方 XML 本地化文件，已启用内置中文词典回退");
    }

    if game.encounters.is_loaded() {
        println!(
            "  敌方阵容 : ✓ 已加载原版遭遇表 ({} 份配置，覆盖 {} 组区域难度)",
            game.encounters.loaded_file_count(),
            game.encounters.table_count()
        );
    } else {
        println!("  敌方阵容 : ℹ 未检测到本地游戏目录遭遇表，仅 DEMO 模式展示阵容");
    }

    match &frame.source {
        ActiveSource::Demo => {
            println!("  当前存档 : DEMO 内置演示远征");
        }
        ActiveSource::Profile { label, dir } => {
            println!("  当前存档 : {label} ({})", dir.display());
        }
        ActiveSource::None => {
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
    ([(header::CACHE_CONTROL, "no-cache")], Html(INDEX_HTML))
}

async fn static_handler(Path(path): Path<String>) -> Response {
    let (content_type, body) = match path.as_str() {
        "style.css" => ("text/css; charset=utf-8", STYLE_CSS),
        "vendor/NoSleep.min.js" => ("application/javascript; charset=utf-8", NO_SLEEP_JS),
        "js/app.js" => ("application/javascript; charset=utf-8", JS_APP),
        "js/store.js" => ("application/javascript; charset=utf-8", JS_STORE),
        "js/camera.js" => ("application/javascript; charset=utf-8", JS_CAMERA),
        "js/canvas.js" => ("application/javascript; charset=utf-8", JS_CANVAS),
        "js/ui.js" => ("application/javascript; charset=utf-8", JS_UI),
        "js/monsters.js" => ("application/javascript; charset=utf-8", JS_MONSTERS),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}

fn json_response(payload: Arc<str>) -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        payload.to_string(),
    )
        .into_response()
}

async fn api_session_handler(State(session): State<Arc<Session>>) -> Response {
    json_response(session.current_json())
}

async fn api_profiles_handler(State(session): State<Arc<Session>>) -> impl IntoResponse {
    let profiles = session.list_profiles().await;
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        Json(profiles),
    )
}

async fn api_switch_source_handler(
    State(session): State<Arc<Session>>,
    Json(req): Json<SwitchSourceRequest>,
) -> Response {
    json_response(session.switch_source(req).await)
}

#[derive(Debug, Deserialize)]
struct PlanQuery {
    mode: PlanMode,
}

async fn api_plan_handler(
    State(session): State<Arc<Session>>,
    Query(query): Query<PlanQuery>,
) -> Response {
    match session.compute_plan(query.mode).await {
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

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(session): State<Arc<Session>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws_socket(socket, session))
}

async fn handle_ws_socket(socket: WebSocket, session: Arc<Session>) {
    let mut rx = session.subscribe();
    let (mut sender, mut receiver) = socket.split();

    let initial = rx.borrow_and_update().clone();
    if sender
        .send(Message::Text(initial.as_ref().into()))
        .await
        .is_err()
    {
        return;
    }

    let send_task = tokio::spawn(async move {
        while rx.changed().await.is_ok() {
            let payload = rx.borrow_and_update().clone();
            if sender
                .send(Message::Text(payload.as_ref().into()))
                .await
                .is_err()
            {
                break;
            }
        }
    });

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
    State(session): State<Arc<Session>>,
    Path(name): Path<String>,
) -> Response {
    asset_response(session.game().assets.map_icon(&name))
}

async fn asset_ui_handler(
    State(session): State<Arc<Session>>,
    Path(name): Path<String>,
) -> Response {
    asset_response(session.game().assets.ui_asset(&name))
}

async fn asset_supply_handler(
    State(session): State<Arc<Session>>,
    Path(id): Path<String>,
) -> Response {
    asset_response(session.game().assets.supply_icon(&id))
}

async fn asset_loot_handler(
    State(session): State<Arc<Session>>,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    asset_response(session.game().assets.loot_icon(&kind, &id))
}

async fn asset_hero_handler(
    State(session): State<Arc<Session>>,
    Path((class_id, skin)): Path<(String, u8)>,
) -> Response {
    asset_response(session.game().assets.hero_portrait(&class_id, skin))
}

async fn asset_monster_handler(
    State(session): State<Arc<Session>>,
    Path(id): Path<String>,
) -> Response {
    let assets = session.game().assets.clone();
    tokio::task::spawn_blocking(move || asset_response(assets.monster_sprite(&id)))
        .await
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn asset_monster_idle_handler(
    State(session): State<Arc<Session>>,
    Path(id): Path<String>,
) -> Response {
    let assets = session.game().assets.clone();
    tokio::task::spawn_blocking(move || asset_response(assets.monster_idle_clip(&id)))
        .await
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn asset_backdrop_handler(
    State(session): State<Arc<Session>>,
    Path(dungeon_id): Path<String>,
) -> Response {
    asset_response(session.game().assets.backdrop(&dungeon_id))
}
