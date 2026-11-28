// Named config profiles (fork addition).
//
// Each profile is one TOML file in `<app_root>/profiles/<name>.toml`, in the
// exact same format config.toml always had. The active profile's name is
// persisted in `<app_root>/profiles/active.txt`, and crate::config_path()
// resolves to the active profile's file, so every existing reader/writer
// (driver hot-reload, configui, emulate) follows the active profile without
// further changes.
//
// Migration: the first time the profiles folder has no profiles, an existing
// `<app_root>/config.toml` is copied to `profiles/default.toml` (the original
// is left in place, untouched).
//
// Switching bumps GENERATION; run_driver's reload check watches it so a
// switch is applied even when the two files happen to share an mtime.

use crate::{eprintln, println};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

pub const DEFAULT_PROFILE: &str = "default";
const ACTIVE_FILE: &str = "active.txt";
const MAX_NAME_CHARS: usize = 40;

static ACTIVE: RwLock<Option<String>> = RwLock::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn dir() -> PathBuf {
    crate::app_root().join("profiles")
}

pub fn path_for(name: &str) -> PathBuf {
    dir().join(format!("{name}.toml"))
}

/// Profile names become file names, so: non-empty, at most 40 characters,
/// no path separators / characters Windows forbids in file names, no
/// leading/trailing dot or space. Unicode (e.g. Japanese) is fine.
pub fn valid_name(name: &str) -> bool {
    let n = name.chars().count();
    n > 0
        && n <= MAX_NAME_CHARS
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.trim() == name
        && !name.chars().any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
}

/// Sorted profile names (file stems of profiles/*.toml).
pub fn list() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("toml")))
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .filter(|n| valid_name(n))
                .collect()
        })
        .unwrap_or_default();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

pub fn exists(name: &str) -> bool {
    valid_name(name) && path_for(name).is_file()
}

/// Sets up the profiles folder and picks the active profile. Idempotent;
/// called lazily by active() so every entry point gets it.
fn init() -> String {
    let _ = std::fs::create_dir_all(dir());
    if list().is_empty() {
        let legacy = crate::app_root().join("config.toml");
        if legacy.is_file() {
            match std::fs::copy(&legacy, path_for(DEFAULT_PROFILE)) {
                Ok(_) => println!(
                    "[profiles] Copied existing config.toml to profiles/{DEFAULT_PROFILE}.toml (original kept)."
                ),
                Err(e) => eprintln!("[profiles] WARNING: could not copy config.toml into profiles/: {e}"),
            }
        }
    }
    let saved = std::fs::read_to_string(dir().join(ACTIVE_FILE))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| exists(s));
    saved
        .or_else(|| exists(DEFAULT_PROFILE).then(|| DEFAULT_PROFILE.to_string()))
        .or_else(|| list().into_iter().next())
        // No profile file at all yet: the name still resolves; loading falls
        // back to built-in defaults and the first configui save creates it.
        .unwrap_or_else(|| DEFAULT_PROFILE.to_string())
}

pub fn active() -> String {
    if let Some(name) = ACTIVE.read().unwrap().clone() {
        return name;
    }
    let mut guard = ACTIVE.write().unwrap();
    if guard.is_none() {
        let name = init();
        println!("[profiles] Active profile: {name}");
        *guard = Some(name);
    }
    guard.clone().unwrap()
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

/// Makes `name` the active profile (and remembers it across restarts).
pub fn set_active(name: &str) -> Result<(), String> {
    if !exists(name) {
        return Err(format!("profile \"{name}\" does not exist"));
    }
    let _ = active(); // make sure init ran
    std::fs::write(dir().join(ACTIVE_FILE), name).map_err(|e| format!("could not save active profile: {e}"))?;
    *ACTIVE.write().unwrap() = Some(name.to_string());
    GENERATION.fetch_add(1, Ordering::SeqCst);
    println!("[profiles] Switched to profile: {name}");
    Ok(())
}

/// Creates a new profile as a copy of `copy_from` (an existing profile), or
/// of the active profile when None. If there is nothing to copy, creates an
/// empty file (= built-in defaults).
pub fn create(name: &str, copy_from: Option<&str>) -> Result<(), String> {
    if !valid_name(name) {
        return Err(format!(
            "\"{name}\" は使えない名前です(1〜{MAX_NAME_CHARS}文字、\\ / : * ? \" < > | は使用不可)"
        ));
    }
    if path_for(name).exists() {
        return Err(format!("\"{name}\" は既に存在します"));
    }
    let _ = std::fs::create_dir_all(dir());
    let source = copy_from.map(str::to_string).unwrap_or_else(active);
    let src_path = path_for(&source);
    let result = if src_path.is_file() {
        std::fs::copy(&src_path, path_for(name)).map(|_| ())
    } else {
        std::fs::write(path_for(name), "")
    };
    result.map_err(|e| format!("作成に失敗しました: {e}"))?;
    println!("[profiles] Created profile \"{name}\" (from \"{source}\").");
    Ok(())
}

/// Minimal percent-decoding for URL query values (UTF-8).
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                    }
                    _ => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encodes everything except unreserved URL characters.
pub fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_validated_as_file_names() {
        assert!(valid_name("default"));
        assert!(valid_name("Minecraft 1.21"));
        assert!(valid_name("マイクラ"));
        assert!(!valid_name(""));
        assert!(!valid_name("a/b"));
        assert!(!valid_name("a\\b"));
        assert!(!valid_name("what?"));
        assert!(!valid_name(".hidden"));
        assert!(!valid_name("trailing."));
        assert!(!valid_name(" padded"));
        assert!(!valid_name(&"x".repeat(41)));
    }

    #[test]
    fn percent_round_trip() {
        for s in ["default", "Minecraft 1.21", "マイクラ", "a&b=c%d"] {
            assert_eq!(percent_decode(&percent_encode(s)), s);
        }
        assert_eq!(percent_decode("a+b"), "a b");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
