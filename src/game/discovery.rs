use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{PeekerError, Result};
use crate::game::model::ProfileCandidate;

/// Discover all candidate Darkest Dungeon save profiles on the system,
/// sorted with active expeditions first and most recently modified first.
pub fn list_profiles(explicit: Option<&Path>) -> Vec<ProfileCandidate> {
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
        let modified = if in_expedition {
            fs::metadata(&map_file).and_then(|m| m.modified()).ok()
        } else {
            fs::metadata(&game_file).and_then(|m| m.modified()).ok()
        };
        let modified_unix = ProfileCandidate::epoch_secs(modified);
        let label = label_hint.unwrap_or_else(|| make_profile_label(&canonical));
        seen.push(canonical.clone());
        results.push(ProfileCandidate {
            dir: canonical,
            label,
            in_expedition,
            modified,
            modified_unix,
        });
    };

    if let Some(exp) = explicit {
        let resolved = expand_tilde(exp);
        let dir = if resolved.is_file()
            && resolved
                .file_name()
                .is_some_and(|n| n == "persist.map.json" || n == "persist.game.json")
        {
            resolved.parent().unwrap_or(&resolved).to_path_buf()
        } else {
            resolved
        };
        push_if_valid(dir, None);
    }

    if let Ok(cwd) = env::current_dir() {
        push_if_valid(cwd, Some("当前目录".into()));
    }

    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        let steam_roots = [
            home.join(".local/share/Steam/userdata"),
            home.join(".steam/steam/userdata"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/userdata"),
            home.join("Library/Application Support/Steam/userdata"),
        ];

        for root in steam_roots {
            let Ok(uids) = fs::read_dir(&root) else {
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
        let resolved = expand_tilde(exp);
        let dir = if resolved.is_file()
            && resolved
                .file_name()
                .is_some_and(|n| n == "persist.map.json" || n == "persist.game.json")
        {
            resolved.parent().unwrap_or(&resolved).to_path_buf()
        } else {
            resolved
        };
        if dir.is_dir() {
            return Ok(fs::canonicalize(&dir).unwrap_or(dir));
        }
        return Err(PeekerError::ProfileNotFound);
    }

    let profiles = list_profiles(None);
    profiles
        .into_iter()
        .next()
        .map(|p| p.dir)
        .ok_or(PeekerError::ProfileNotFound)
}

pub fn make_profile_label(dir: &Path) -> String {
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

fn expand_tilde(path: &Path) -> PathBuf {
    let Some(s) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(rest) = s.strip_prefix("~/")
        && let Some(home) = env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    path.to_path_buf()
}
