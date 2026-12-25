use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use notify::{Event, RecursiveMode, Watcher};

use crate::error::PeekerError;
use crate::game::loader::load_expedition_with_loc_and_mash;
use crate::game::localization::GameLocalization;
use crate::game::mash::MashCatalog;
use crate::game::model::ExpeditionSnapshot;

/// Events emitted from the background save-file watcher thread to the TUI.
#[derive(Debug)]
pub enum WatchEvent {
    Loaded(Box<ExpeditionSnapshot>),
    InTown(PathBuf),
    SyncError(String),
}

type FileSig = (Option<(u64, Option<SystemTime>)>, Option<(u64, Option<SystemTime>)>);

/// Strictly read-only background watcher combining OS filesystem notifications
/// (`notify`) with a lightweight mtime/size fallback poller and mid-write retries.
pub struct SaveWatcher {
    stop_tx: mpsc::Sender<()>,
    handle: Option<JoinHandle<()>>,
}

impl SaveWatcher {
    pub fn spawn(
        profile_dir: PathBuf,
        poll_interval: Duration,
        localization: Arc<GameLocalization>,
        mash_catalog: Arc<MashCatalog>,
    ) -> (Self, Receiver<WatchEvent>) {
        let (event_tx, event_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel();

        let handle = thread::spawn(move || {
            run_watch_loop(
                profile_dir,
                poll_interval,
                localization,
                mash_catalog,
                event_tx,
                stop_rx,
            );
        });

        (
            Self {
                stop_tx,
                handle: Some(handle),
            },
            event_rx,
        )
    }

    pub fn stop(mut self) {
        let _ = self.stop_tx.send(());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for SaveWatcher {
    fn drop(&mut self) {
        let _ = self.stop_tx.send(());
    }
}

fn run_watch_loop(
    profile_dir: PathBuf,
    poll_interval: Duration,
    localization: Arc<GameLocalization>,
    mash_catalog: Arc<MashCatalog>,
    event_tx: mpsc::Sender<WatchEvent>,
    stop_rx: Receiver<()>,
) {
    let (fs_tx, fs_rx) = mpsc::channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        if let Ok(ev) = res {
            let relevant = ev.paths.iter().any(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("persist."))
            });
            if relevant {
                let _ = fs_tx.send(());
            }
        }
    })
    .ok();

    if let Some(w) = watcher.as_mut() {
        let _ = w.watch(&profile_dir, RecursiveMode::NonRecursive);
    }

    let mut last_sig: Option<FileSig> = None;
    let poll_step = poll_interval.max(Duration::from_millis(250));

    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }

        let sig = compute_signature(&profile_dir);
        if last_sig.as_ref() != Some(&sig)
            && emit_snapshot_with_retry(&profile_dir, &localization, &mash_catalog, &event_tx)
        {
            last_sig = Some(sig);
        }

        // Wait for either an OS fs notification or the fallback poll timeout,
        // checking stop_rx periodically for snappy exit.
        let mut waited = Duration::ZERO;
        let slice = Duration::from_millis(120);
        while waited < poll_step {
            if stop_rx.try_recv().is_ok() {
                return;
            }
            match fs_rx.recv_timeout(slice) {
                Ok(()) => {
                    // Brief debounce so multi-file save writes finish cleanly
                    thread::sleep(Duration::from_millis(90));
                    while fs_rx.try_recv().is_ok() {}
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {
                    waited += slice;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    thread::sleep(slice);
                    waited += slice;
                }
            }
        }
    }
}

fn compute_signature(dir: &Path) -> FileSig {
    let stat = |name: &str| {
        fs::metadata(dir.join(name))
            .ok()
            .map(|m| (m.len(), m.modified().ok()))
    };
    (stat("persist.map.json"), stat("persist.raid.json"))
}

fn emit_snapshot_with_retry(
    profile_dir: &Path,
    localization: &GameLocalization,
    mash_catalog: &MashCatalog,
    event_tx: &mpsc::Sender<WatchEvent>,
) -> bool {
    for attempt in 0..3 {
        match load_expedition_with_loc_and_mash(profile_dir, localization, mash_catalog) {
            Ok(snap) => {
                let _ = event_tx.send(WatchEvent::Loaded(Box::new(snap)));
                return true;
            }
            Err(PeekerError::NotInExpedition(p)) => {
                let _ = event_tx.send(WatchEvent::InTown(p));
                return true;
            }
            Err(err) => {
                if attempt < 2 {
                    thread::sleep(Duration::from_millis(140));
                } else {
                    let _ = event_tx.send(WatchEvent::SyncError(err.to_string()));
                }
            }
        }
    }
    false
}
