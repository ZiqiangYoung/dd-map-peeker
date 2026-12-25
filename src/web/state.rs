use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, broadcast};

use crate::game::assets::AssetResolver;
use crate::game::demo::build_demo_expedition_with_loc;
use crate::game::discovery::{discover_profile_dir, list_profiles, make_profile_label};
use crate::game::loader::load_expedition_with_loc_and_mash;
use crate::game::localization::GameLocalization;
use crate::game::mash::MashCatalog;
use crate::game::model::{ExpeditionSnapshot, ProfileCandidate};
use crate::game::pathfinder::{RoutePlan, compute_route_from_tile};
use crate::game::planner::{AutoRoutePlan, PlanMode, compute_auto_plan_with_loc};
use crate::watcher::{SaveWatcher, WatchEvent};

/// High-level live view state sent to Web clients.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ViewState {
    Active {
        snapshot: Box<ExpeditionSnapshot>,
    },
    InTown {
        profile_label: String,
        profile_dir: PathBuf,
    },
    NoSave {
        message: String,
    },
    SyncError {
        profile_label: String,
        message: String,
    },
}

/// Identifies which save source is currently active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ActiveSource {
    Demo,
    Profile { dir: PathBuf, label: String },
    None,
}

/// Full JSON envelope returned by `GET /api/state` and pushed over `/ws`.
#[derive(Debug, Clone, Serialize)]
pub struct ServerEnvelope {
    pub version: u64,
    pub state: ViewState,
    pub profiles: Vec<ProfileCandidate>,
    pub assets_original: bool,
    pub localization_official: bool,
    pub mash_tables_loaded: bool,
    pub game_dir: Option<String>,
    pub active_source: ActiveSource,
}

/// Client request body for `POST /api/source`.
#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SwitchSourceRequest {
    Demo,
    Profile { dir: PathBuf },
    Refresh,
}

struct WatcherSlot {
    _watcher: SaveWatcher,
    stop_bridge: tokio::sync::oneshot::Sender<()>,
}

struct InnerState {
    version: u64,
    state: ViewState,
    active_source: ActiveSource,
    explicit_profile: Option<PathBuf>,
    poll_interval: Duration,
    watcher: Option<WatcherSlot>,
}

/// Thread-safe application state shared across all Axum handlers & WebSocket clients.
pub struct WebAppState {
    inner: RwLock<InnerState>,
    assets: AssetResolver,
    localization: Arc<GameLocalization>,
    mash_catalog: Arc<MashCatalog>,
    tx: broadcast::Sender<Arc<String>>,
}

impl WebAppState {
    pub fn new(
        explicit_profile: Option<PathBuf>,
        demo_mode: bool,
        poll_interval: Duration,
        assets: AssetResolver,
    ) -> Arc<Self> {
        let localization = Arc::new(GameLocalization::from_game_dir(assets.game_dir()));
        let mash_catalog = Arc::new(MashCatalog::from_game_dir(assets.game_dir()));
        Self::with_localization_and_mash(
            explicit_profile,
            demo_mode,
            poll_interval,
            assets,
            localization,
            mash_catalog,
        )
    }

    pub fn with_localization(
        explicit_profile: Option<PathBuf>,
        demo_mode: bool,
        poll_interval: Duration,
        assets: AssetResolver,
        localization: Arc<GameLocalization>,
    ) -> Arc<Self> {
        let mash_catalog = Arc::new(MashCatalog::from_game_dir(assets.game_dir()));
        Self::with_localization_and_mash(
            explicit_profile,
            demo_mode,
            poll_interval,
            assets,
            localization,
            mash_catalog,
        )
    }

    pub fn with_localization_and_mash(
        explicit_profile: Option<PathBuf>,
        demo_mode: bool,
        poll_interval: Duration,
        assets: AssetResolver,
        localization: Arc<GameLocalization>,
        mash_catalog: Arc<MashCatalog>,
    ) -> Arc<Self> {
        let (tx, _) = broadcast::channel(32);

        let (initial_source, initial_state) = if demo_mode {
            (
                ActiveSource::Demo,
                ViewState::Active {
                    snapshot: Box::new(build_demo_expedition_with_loc(&localization)),
                },
            )
        } else if let Ok(dir) = discover_profile_dir(explicit_profile.as_deref()) {
            let label = make_profile_label(&dir);
            let state = match load_expedition_with_loc_and_mash(&dir, &localization, &mash_catalog)
            {
                Ok(snap) => ViewState::Active {
                    snapshot: Box::new(snap),
                },
                Err(crate::error::PeekerError::NotInExpedition(p)) => ViewState::InTown {
                    profile_label: label.clone(),
                    profile_dir: p,
                },
                Err(err) => ViewState::SyncError {
                    profile_label: label.clone(),
                    message: err.to_string(),
                },
            };
            (ActiveSource::Profile { dir, label }, state)
        } else {
            (
                ActiveSource::None,
                ViewState::NoSave {
                    message: "未检测到《暗黑地牢》存档目录，可开启游戏进入存档或先预览演示地图"
                        .into(),
                },
            )
        };

        let app = Arc::new(Self {
            inner: RwLock::new(InnerState {
                version: 1,
                state: initial_state,
                active_source: initial_source.clone(),
                explicit_profile,
                poll_interval,
                watcher: None,
            }),
            assets,
            localization,
            mash_catalog,
            tx,
        });

        // Start file watching if we booted with a real profile directory
        if let ActiveSource::Profile { dir, .. } = initial_source {
            let app_clone = Arc::clone(&app);
            tokio::spawn(async move {
                app_clone.attach_watcher(dir).await;
            });
        }

        app
    }

    pub fn assets(&self) -> &AssetResolver {
        &self.assets
    }

    pub fn localization(&self) -> &GameLocalization {
        &self.localization
    }

    pub fn mash_catalog(&self) -> &MashCatalog {
        &self.mash_catalog
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<String>> {
        self.tx.subscribe()
    }

    pub async fn current_envelope(&self) -> ServerEnvelope {
        let guard = self.inner.read().await;
        let profiles = list_profiles(guard.explicit_profile.as_deref());
        ServerEnvelope {
            version: guard.version,
            state: guard.state.clone(),
            profiles,
            assets_original: self.assets.has_original_assets(),
            localization_official: self.localization.has_official_localization(),
            mash_tables_loaded: self.mash_catalog.is_loaded(),
            game_dir: self
                .assets
                .game_dir()
                .map(|p| p.to_string_lossy().into_owned()),
            active_source: guard.active_source.clone(),
        }
    }

    pub async fn current_envelope_json(&self) -> Arc<String> {
        let env = self.current_envelope().await;
        Arc::new(serde_json::to_string(&env).unwrap_or_else(|_| "{}".into()))
    }

    pub async fn compute_route_to(
        &self,
        target_area: &str,
        target_tile: Option<usize>,
    ) -> Option<RoutePlan> {
        let guard = self.inner.read().await;
        match &guard.state {
            ViewState::Active { snapshot } => compute_route_from_tile(
                &snapshot.map,
                &snapshot.in_area,
                snapshot.in_tile_index,
                target_area,
                target_tile,
            ),
            _ => None,
        }
    }

    pub async fn compute_auto_plan(&self, mode: PlanMode) -> Option<AutoRoutePlan> {
        let guard = self.inner.read().await;
        match &guard.state {
            ViewState::Active { snapshot } => {
                compute_auto_plan_with_loc(snapshot, mode, &self.localization)
            }
            _ => None,
        }
    }

    pub async fn switch_source(self: &Arc<Self>, req: SwitchSourceRequest) -> ServerEnvelope {
        match req {
            SwitchSourceRequest::Demo => {
                {
                    let mut guard = self.inner.write().await;
                    stop_watcher(&mut guard.watcher);
                    guard.version += 1;
                    guard.active_source = ActiveSource::Demo;
                    guard.state = ViewState::Active {
                        snapshot: Box::new(build_demo_expedition_with_loc(&self.localization)),
                    };
                }
                self.broadcast_current().await
            }
            SwitchSourceRequest::Profile { dir } => self.switch_to_profile(dir).await,
            SwitchSourceRequest::Refresh => {
                let maybe_dir = {
                    let guard = self.inner.read().await;
                    match &guard.active_source {
                        ActiveSource::Profile { dir, .. } => Some(dir.clone()),
                        ActiveSource::None => {
                            discover_profile_dir(guard.explicit_profile.as_deref()).ok()
                        }
                        ActiveSource::Demo => None,
                    }
                };
                if let Some(dir) = maybe_dir {
                    return self.switch_to_profile(dir).await;
                }
                self.broadcast_current().await
            }
        }
    }

    async fn switch_to_profile(self: &Arc<Self>, dir: PathBuf) -> ServerEnvelope {
        let canonical = std::fs::canonicalize(&dir).unwrap_or(dir);
        let label = make_profile_label(&canonical);
        let new_state = match load_expedition_with_loc_and_mash(
            &canonical,
            &self.localization,
            &self.mash_catalog,
        ) {
            Ok(snap) => ViewState::Active {
                snapshot: Box::new(snap),
            },
            Err(crate::error::PeekerError::NotInExpedition(p)) => ViewState::InTown {
                profile_label: label.clone(),
                profile_dir: p,
            },
            Err(err) => ViewState::SyncError {
                profile_label: label.clone(),
                message: err.to_string(),
            },
        };
        {
            let mut guard = self.inner.write().await;
            stop_watcher(&mut guard.watcher);
            guard.version += 1;
            guard.active_source = ActiveSource::Profile {
                dir: canonical.clone(),
                label,
            };
            guard.state = new_state;
        }
        self.attach_watcher(canonical).await;
        self.broadcast_current().await
    }

    async fn attach_watcher(self: &Arc<Self>, profile_dir: PathBuf) {
        let poll_interval = {
            let guard = self.inner.read().await;
            guard.poll_interval
        };

        let (watcher, rx) = SaveWatcher::spawn(
            profile_dir.clone(),
            poll_interval,
            Arc::clone(&self.localization),
            Arc::clone(&self.mash_catalog),
        );
        let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();

        {
            let mut guard = self.inner.write().await;
            stop_watcher(&mut guard.watcher);
            guard.watcher = Some(WatcherSlot {
                _watcher: watcher,
                stop_bridge: stop_tx,
            });
        }

        let app = Arc::clone(self);
        let watched_dir = profile_dir;
        // Bridge blocking std::sync::mpsc::Receiver onto a dedicated blocking thread -> async channel
        let (async_tx, mut async_rx) = tokio::sync::mpsc::unbounded_channel::<WatchEvent>();
        tokio::task::spawn_blocking(move || {
            while let Ok(ev) = rx.recv() {
                if async_tx.send(ev).is_err() {
                    break;
                }
            }
        });

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    maybe_ev = async_rx.recv() => {
                        let Some(ev) = maybe_ev else { break; };
                        {
                            let mut guard = app.inner.write().await;
                            // Ignore stale events if user switched away from this profile
                            let still_same = matches!(
                                &guard.active_source,
                                ActiveSource::Profile { dir, .. } if *dir == watched_dir
                            );
                            if !still_same {
                                break;
                            }
                            let label = make_profile_label(&watched_dir);
                            match ev {
                                WatchEvent::Loaded(snap) => {
                                    guard.state = ViewState::Active { snapshot: snap };
                                    guard.version += 1;
                                }
                                WatchEvent::InTown(p) => {
                                    guard.state = ViewState::InTown {
                                        profile_label: label,
                                        profile_dir: p,
                                    };
                                    guard.version += 1;
                                }
                                WatchEvent::SyncError(msg) => {
                                    guard.state = ViewState::SyncError {
                                        profile_label: label,
                                        message: msg,
                                    };
                                    guard.version += 1;
                                }
                            }
                        }
                        let _ = app.broadcast_current().await;
                    }
                }
            }
        });
    }

    async fn broadcast_current(&self) -> ServerEnvelope {
        let env = self.current_envelope().await;
        if let Ok(json) = serde_json::to_string(&env) {
            let _ = self.tx.send(Arc::new(json));
        }
        env
    }
}

fn stop_watcher(slot: &mut Option<WatcherSlot>) {
    if let Some(old) = slot.take() {
        let _ = old.stop_bridge.send(());
        // Dropping old._watcher signals stop_tx inside SaveWatcher::drop cleanly.
    }
}
