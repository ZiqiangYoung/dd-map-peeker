use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::data::install::{ProfileSlot, discover_profile_dir, list_profiles, profile_label};
use crate::data::{Capabilities, GameData};
use crate::error::Error;
use crate::expedition::Expedition;
use crate::expedition::decode::decode_expedition;
use crate::expedition::demo::build_demo;
use crate::expedition::plan::{PlanMode, RoutePlan};
use crate::server::watch::{WatchUpdate, compute_signature, spawn_watcher};

/// Identifies which save source is currently active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ActiveSource {
    Demo,
    Profile { dir: PathBuf, label: String },
    None,
}

/// High-level live session status pushed to Web clients.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionStatus {
    Active {
        expedition: Box<Expedition>,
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

/// Lean, pre-serialized real-time frame pushed over `/ws` and returned by `GET /api/session`.
/// Notice `profiles` is intentionally decoupled (`GET /api/profiles`) so corridor footsteps
/// never trigger filesystem directory scans.
#[derive(Debug, Clone, Serialize)]
pub struct SessionFrame {
    pub seq: u64,
    pub source: ActiveSource,
    pub capabilities: Capabilities,
    pub status: SessionStatus,
}

/// Client request body for `POST /api/source`.
#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SwitchSourceRequest {
    Demo,
    Profile { dir: PathBuf },
    Refresh,
}

struct SessionInner {
    frame: Arc<SessionFrame>,
    json: Arc<str>,
    watcher: Option<AbortHandle>,
    plan_cache: HashMap<(u64, PlanMode), Option<RoutePlan>>,
}

impl Drop for SessionInner {
    fn drop(&mut self) {
        if let Some(w) = self.watcher.take() {
            w.abort();
        }
    }
}

/// Reactive expedition session backed by `tokio::sync::watch` and an O(1) `(seq, PlanMode)` cache.
pub struct Session {
    game: Arc<GameData>,
    explicit_profile: Option<PathBuf>,
    poll_interval: Duration,
    inner: Mutex<SessionInner>,
    tx: watch::Sender<Arc<str>>,
}

impl Session {
    pub fn new(
        explicit_profile: Option<PathBuf>,
        demo_mode: bool,
        poll_interval: Duration,
        game: Arc<GameData>,
    ) -> Arc<Self> {
        let (initial_source, initial_status, initial_watch) = if demo_mode {
            (
                ActiveSource::Demo,
                SessionStatus::Active {
                    expedition: Box::new(build_demo(&game)),
                },
                None,
            )
        } else if let Ok(dir) = discover_profile_dir(explicit_profile.as_deref()) {
            let sig = compute_signature(&dir);
            let label = profile_label(&dir);
            let status = load_profile_status(&dir, &label, &game);
            (
                ActiveSource::Profile {
                    dir: dir.clone(),
                    label,
                },
                status,
                Some((dir, sig)),
            )
        } else {
            (
                ActiveSource::None,
                SessionStatus::NoSave {
                    message: "未检测到《暗黑地牢》存档目录，可开启游戏进入存档或先预览演示地图"
                        .into(),
                },
                None,
            )
        };

        let frame = Arc::new(SessionFrame {
            seq: 1,
            source: initial_source,
            capabilities: game.capabilities(),
            status: initial_status,
        });
        let json: Arc<str> = serde_json::to_string(&*frame)
            .unwrap_or_else(|_| "{}".into())
            .into();
        let (tx, _) = watch::channel(Arc::clone(&json));

        let session = Arc::new(Self {
            game,
            explicit_profile,
            poll_interval,
            inner: Mutex::new(SessionInner {
                frame,
                json,
                watcher: None,
                plan_cache: HashMap::new(),
            }),
            tx,
        });

        if let Some((dir, sig)) = initial_watch {
            session.attach_watcher(dir, sig);
        }

        session
    }

    pub fn game(&self) -> &Arc<GameData> {
        &self.game
    }

    /// Subscribe to the reactive latest-state JSON stream.
    pub fn subscribe(&self) -> watch::Receiver<Arc<str>> {
        self.tx.subscribe()
    }

    pub fn current_frame(&self) -> Arc<SessionFrame> {
        self.inner.lock().unwrap().frame.clone()
    }

    pub fn current_json(&self) -> Arc<str> {
        self.inner.lock().unwrap().json.clone()
    }

    /// Scan local save profiles on demand (only when the user opens the source switcher).
    pub async fn list_profiles(&self) -> Vec<ProfileSlot> {
        let explicit = self.explicit_profile.clone();
        tokio::task::spawn_blocking(move || list_profiles(explicit.as_deref()))
            .await
            .unwrap_or_default()
    }

    /// Compute or retrieve cached route plan for the current expedition snapshot `seq`.
    pub async fn compute_plan(&self, mode: PlanMode) -> Option<RoutePlan> {
        let (seq, expedition) = {
            let guard = self.inner.lock().unwrap();
            let seq = guard.frame.seq;
            if let Some(cached) = guard.plan_cache.get(&(seq, mode)) {
                return cached.clone();
            }
            let SessionStatus::Active { expedition } = &guard.frame.status else {
                return None;
            };
            (seq, expedition.clone())
        };

        let result = tokio::task::spawn_blocking(move || mode.plan(&expedition))
            .await
            .ok()
            .flatten();

        let mut guard = self.inner.lock().unwrap();
        if guard.frame.seq == seq {
            guard.plan_cache.insert((seq, mode), result.clone());
        }
        result
    }

    pub async fn switch_source(self: &Arc<Self>, req: SwitchSourceRequest) -> Arc<str> {
        match req {
            SwitchSourceRequest::Demo => {
                let exp = build_demo(&self.game);
                self.commit_transition(
                    ActiveSource::Demo,
                    SessionStatus::Active {
                        expedition: Box::new(exp),
                    },
                    None,
                )
            }
            SwitchSourceRequest::Profile { dir } => self.switch_to_profile(dir).await,
            SwitchSourceRequest::Refresh => {
                let target_dir = {
                    let guard = self.inner.lock().unwrap();
                    match &guard.frame.source {
                        ActiveSource::Profile { dir, .. } => Some(dir.clone()),
                        ActiveSource::None => None,
                        ActiveSource::Demo => return Arc::clone(&guard.json),
                    }
                };
                let resolved = match target_dir {
                    Some(d) => Some(d),
                    None => {
                        let exp = self.explicit_profile.clone();
                        tokio::task::spawn_blocking(move || discover_profile_dir(exp.as_deref()).ok())
                            .await
                            .ok()
                            .flatten()
                    }
                };
                if let Some(dir) = resolved {
                    self.switch_to_profile(dir).await
                } else {
                    self.current_json()
                }
            }
        }
    }

    async fn switch_to_profile(self: &Arc<Self>, dir: PathBuf) -> Arc<str> {
        let game = Arc::clone(&self.game);
        let (canonical, sig, label, status) = tokio::task::spawn_blocking(move || {
            let canonical = std::fs::canonicalize(&dir).unwrap_or(dir);
            let sig = compute_signature(&canonical);
            let label = profile_label(&canonical);
            let status = load_profile_status(&canonical, &label, &game);
            (canonical, sig, label, status)
        })
        .await
        .expect("profile switch task");

        let json = self.commit_transition(
            ActiveSource::Profile {
                dir: canonical.clone(),
                label,
            },
            status,
            None,
        );
        self.attach_watcher(canonical, sig);
        json
    }

    fn attach_watcher(self: &Arc<Self>, dir: PathBuf, initial_sig: crate::server::watch::SaveSignature) {
        let weak = Arc::downgrade(self);
        let watched_dir = dir.clone();
        let abort_handle = spawn_watcher(
            dir,
            initial_sig,
            self.poll_interval,
            Arc::clone(&self.game),
            move |update| {
                let Some(session) = weak.upgrade() else {
                    return;
                };
                session.apply_watch_update(&watched_dir, update);
            },
        );

        let mut guard = self.inner.lock().unwrap();
        if let Some(old) = guard.watcher.replace(abort_handle) {
            old.abort();
        }
    }

    fn apply_watch_update(&self, watched_dir: &Path, update: WatchUpdate) {
        let mut guard = self.inner.lock().unwrap();
        let ActiveSource::Profile { dir, label } = &guard.frame.source else {
            return;
        };
        if dir != watched_dir {
            return;
        }
        let label = label.clone();
        let status = match update {
            WatchUpdate::Active(expedition) => SessionStatus::Active { expedition },
            WatchUpdate::InTown(profile_dir) => SessionStatus::InTown {
                profile_label: label,
                profile_dir,
            },
            WatchUpdate::SyncError(message) => SessionStatus::SyncError {
                profile_label: label,
                message,
            },
        };
        let next_frame = Arc::new(SessionFrame {
            seq: guard.frame.seq + 1,
            source: guard.frame.source.clone(),
            capabilities: self.game.capabilities(),
            status,
        });
        let json: Arc<str> = serde_json::to_string(&*next_frame)
            .unwrap_or_else(|_| "{}".into())
            .into();
        guard.frame = next_frame;
        guard.json = Arc::clone(&json);
        guard.plan_cache.clear();
        drop(guard);
        let _ = self.tx.send(json);
    }

    fn commit_transition(
        &self,
        source: ActiveSource,
        status: SessionStatus,
        watcher: Option<AbortHandle>,
    ) -> Arc<str> {
        let mut guard = self.inner.lock().unwrap();
        if let Some(old) = guard.watcher.take() {
            old.abort();
        }
        guard.watcher = watcher;
        let next_frame = Arc::new(SessionFrame {
            seq: guard.frame.seq + 1,
            source,
            capabilities: self.game.capabilities(),
            status,
        });
        let json: Arc<str> = serde_json::to_string(&*next_frame)
            .unwrap_or_else(|_| "{}".into())
            .into();
        guard.frame = next_frame;
        guard.json = Arc::clone(&json);
        guard.plan_cache.clear();
        drop(guard);
        let _ = self.tx.send(Arc::clone(&json));
        json
    }
}

fn load_profile_status(dir: &Path, label: &str, game: &GameData) -> SessionStatus {
    match decode_expedition(dir, game) {
        Ok(exp) => SessionStatus::Active {
            expedition: Box::new(exp),
        },
        Err(Error::NotInExpedition(p)) => SessionStatus::InTown {
            profile_label: label.to_owned(),
            profile_dir: p,
        },
        Err(err) => SessionStatus::SyncError {
            profile_label: label.to_owned(),
            message: err.to_string(),
        },
    }
}
