use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::error::{Error, Result};

/// A discovered Darkest Dungeon save profile on disk.
#[derive(Debug, Clone, Serialize)]
pub struct ProfileSlot {
    pub dir: PathBuf,
    pub label: String,
    pub in_expedition: bool,
    #[serde(skip)]
    pub modified: Option<SystemTime>,
    pub modified_unix: Option<u64>,
}

/// Expand a leading `~/` against `$HOME` uniformly across CLI and env paths.
pub fn expand_tilde(path: &Path) -> PathBuf {
    if let Some(s) = path.to_str()
        && let Some(rest) = s.strip_prefix("~/")
        && let Some(home) = env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    path.to_path_buf()
}

fn steam_roots() -> Vec<PathBuf> {
    let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    vec![
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        home.join("Library/Application Support/Steam"),
    ]
}

fn is_valid_game_dir(dir: &Path) -> bool {
    dir.join("panels/icons_map/room_empty.png").is_file()
}

/// Auto-discover Darkest Dungeon installation directory across Steam, Flatpak,
/// Steam Deck SD cards, macOS, and Steam `libraryfolders.vdf`.
pub fn discover_game_dir(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(exp) = explicit {
        let resolved = expand_tilde(exp);
        if is_valid_game_dir(&resolved) {
            return Some(fs::canonicalize(&resolved).unwrap_or(resolved));
        }
    }

    if let Ok(env_dir) = env::var("DD_GAME_DIR") {
        let resolved = expand_tilde(Path::new(&env_dir));
        if is_valid_game_dir(&resolved) {
            return Some(fs::canonicalize(&resolved).unwrap_or(resolved));
        }
    }

    let mut candidates = Vec::new();
    for root in steam_roots() {
        candidates.push(root.join("steamapps/common/DarkestDungeon"));
        let vdf = root.join("steamapps/libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(&vdf) {
            for lib in parse_vdf_library_paths(&text) {
                candidates.push(lib.join("steamapps/common/DarkestDungeon"));
            }
        }
    }

    if let Ok(entries) = fs::read_dir("/run/media") {
        for entry in entries.flatten() {
            let p = entry.path();
            candidates.push(p.join("steamapps/common/DarkestDungeon"));
            if let Ok(sub) = fs::read_dir(&p) {
                for s in sub.flatten() {
                    candidates.push(s.path().join("steamapps/common/DarkestDungeon"));
                }
            }
        }
    }

    candidates
        .into_iter()
        .find(|cand| is_valid_game_dir(cand))
        .map(|cand| fs::canonicalize(&cand).unwrap_or(cand))
}

fn parse_vdf_library_paths(vdf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in vdf.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("\"path\"") {
            continue;
        }
        let parts: Vec<&str> = trimmed.split('"').collect();
        if parts.len() >= 4 {
            let raw = parts[3].replace("\\\\", "\\");
            if !raw.is_empty() {
                out.push(PathBuf::from(raw));
            }
        }
    }
    out
}

/// Discover all candidate Darkest Dungeon save profiles on the system,
/// sorted with active expeditions first and most recently modified first.
pub fn list_profiles(explicit: Option<&Path>) -> Vec<ProfileSlot> {
    let mut seen = Vec::new();
    let mut results = Vec::new();

    let mut push_if_valid = |dir: PathBuf, label_hint: Option<String>| {
        let canonical = fs::canonicalize(&dir).unwrap_or(dir);
        if seen.contains(&canonical) {
            return;
        }
        let map_file = canonical.join("persist.map.json");
        let game_file = canonical.join("persist.game.json");
        let in_expedition = map_file.is_file();
        if !in_expedition && !game_file.is_file() {
            return;
        }
        let target = if in_expedition { &map_file } else { &game_file };
        let modified = fs::metadata(target).and_then(|m| m.modified()).ok();
        let modified_unix = modified
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        let label = label_hint.unwrap_or_else(|| profile_label(&canonical));
        seen.push(canonical.clone());
        results.push(ProfileSlot {
            dir: canonical,
            label,
            in_expedition,
            modified,
            modified_unix,
        });
    };

    if let Some(exp) = explicit {
        push_if_valid(normalize_profile_input(exp), None);
    }

    if let Ok(cwd) = env::current_dir() {
        push_if_valid(cwd, Some("当前目录".into()));
    }

    for root in steam_roots() {
        let userdata = root.join("userdata");
        let Ok(uids) = fs::read_dir(&userdata) else {
            continue;
        };
        for uid_entry in uids.flatten() {
            let remote = uid_entry.path().join("262060/remote");
            let Ok(profiles) = fs::read_dir(&remote) else {
                continue;
            };
            for prof_entry in profiles.flatten() {
                let path = prof_entry.path();
                if path.is_dir()
                    && path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("profile_"))
                {
                    push_if_valid(path, None);
                }
            }
        }
    }

    results.sort_by(|a, b| {
        b.in_expedition
            .cmp(&a.in_expedition)
            .then_with(|| b.modified.cmp(&a.modified))
    });
    results
}

/// Resolve the primary profile directory to inspect.
pub fn discover_profile_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(exp) = explicit {
        let dir = normalize_profile_input(exp);
        if dir.is_dir() {
            return Ok(fs::canonicalize(&dir).unwrap_or(dir));
        }
        return Err(Error::ProfileNotFound);
    }

    list_profiles(None)
        .into_iter()
        .next()
        .map(|p| p.dir)
        .ok_or(Error::ProfileNotFound)
}

fn normalize_profile_input(input: &Path) -> PathBuf {
    let resolved = expand_tilde(input);
    if resolved.is_file()
        && resolved
            .file_name()
            .is_some_and(|n| n == "persist.map.json" || n == "persist.game.json")
    {
        resolved.parent().unwrap_or(&resolved).to_path_buf()
    } else {
        resolved
    }
}

pub fn profile_label(dir: &Path) -> String {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("profile");
    if let Some(uid) = dir
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        && uid.chars().all(|c| c.is_ascii_digit())
    {
        return format!("{name} (Steam:{uid})");
    }
    name.to_string()
}
