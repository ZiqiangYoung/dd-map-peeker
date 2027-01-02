use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use notify::{Event, RecursiveMode, Watcher};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

use crate::data::GameData;
use crate::error::Error;
use crate::expedition::Expedition;
use crate::expedition::decode::decode_expedition;

pub enum WatchUpdate {
    Active(Box<Expedition>),
    InTown(PathBuf),
    SyncError(String),
}

type FileStat = Option<(u64, Option<SystemTime>)>;
pub type SaveSignature = [FileStat; 4];

const SAVE_FILES: [&str; 4] = [
    "persist.map.json",
    "persist.raid.json",
    "persist.roster.json",
    "persist.curio_tracker.json",
];

/// Compute a lightweight `(size, mtime)` signature across all 4 expedition-relevant DSON files.
pub fn compute_signature(dir: &Path) -> SaveSignature {
    SAVE_FILES.map(|name| {
        fs::metadata(dir.join(name))
            .ok()
            .map(|m| (m.len(), m.modified().ok()))
    })
}

/// Spawn a single abortable Tokio task watching `profile_dir` via OS filesystem notifications
/// (`notify`) plus a fallback poll timer, with debouncing and mid-write retries.
/// Aborting the returned [`AbortHandle`] drops the underlying OS watcher cleanly.
pub fn spawn_watcher(
    profile_dir: PathBuf,
    initial_sig: SaveSignature,
    poll_interval: Duration,
    game: Arc<GameData>,
    on_update: impl Fn(WatchUpdate) + Send + Sync + 'static,
) -> AbortHandle {
    let signal = Arc::new(Notify::new());
    let signal_tx = Arc::clone(&signal);

    let handle = tokio::spawn(async move {
        let mut _os_watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(ev) = res {
                let relevant = ev.paths.iter().any(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("persist."))
                });
                if relevant {
                    signal_tx.notify_one();
                }
            }
        })
        .ok();

        if let Some(w) = _os_watcher.as_mut() {
            let _ = w.watch(&profile_dir, RecursiveMode::NonRecursive);
        }

        let mut last_sig = initial_sig;
        let mut interval = tokio::time::interval(poll_interval.max(Duration::from_millis(250)));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Consume the immediate first tick since the caller already loaded `initial_sig`.
        interval.tick().await;

        loop {
            tokio::select! {
                _ = signal.notified() => {
                    // Brief debounce so multi-file save writes finish cleanly.
                    tokio::time::sleep(Duration::from_millis(85)).await;
                }
                _ = interval.tick() => {}
            }

            let dir = profile_dir.clone();
            let sig = tokio::task::spawn_blocking(move || compute_signature(&dir))
                .await
                .unwrap_or_default();
            if sig == last_sig {
                continue;
            }

            if let Some((settled_sig, update)) = decode_with_retry(&profile_dir, &game).await {
                last_sig = settled_sig;
                on_update(update);
            }
        }
    });

    handle.abort_handle()
}

async fn decode_with_retry(
    profile_dir: &Path,
    game: &Arc<GameData>,
) -> Option<(SaveSignature, WatchUpdate)> {
    for attempt in 0..3 {
        let dir = profile_dir.to_path_buf();
        let game = Arc::clone(game);
        let outcome = tokio::task::spawn_blocking(move || {
            let sig = compute_signature(&dir);
            let res = decode_expedition(&dir, &game);
            (sig, res)
        })
        .await
        .ok()?;

        match outcome {
            (sig, Ok(exp)) => return Some((sig, WatchUpdate::Active(Box::new(exp)))),
            (sig, Err(Error::NotInExpedition(p))) => return Some((sig, WatchUpdate::InTown(p))),
            (sig, Err(err)) => {
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(130)).await;
                } else {
                    return Some((sig, WatchUpdate::SyncError(err.to_string())));
                }
            }
        }
    }
    None
}
