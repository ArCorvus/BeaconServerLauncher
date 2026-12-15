//! Servers on disk: `<servers folder>/<id>/mcsrv.json` + `<id>/server/`.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::{loaders::LoaderKind, modmeta};

pub const CONFIG_FILE: &str = "mcsrv.json";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct ServerConfig {
    pub name: String,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub memory_mb: u32,
    /// Custom Java (empty: pick automatically).
    pub java_path: Option<String>,
    /// Required Java version (found out during installation).
    pub java_major: Option<u32>,
    pub jvm_args: String,
    /// Initial heap (-Xms) in MB. None: automatic.
    pub min_memory_mb: Option<u32>,
    /// -XX:PermSize in MB, applied only with Java 7 and older. None: not set.
    pub perm_gen_mb: Option<u32>,
    /// Extra arguments for the server itself (after `nogui`).
    pub server_args: String,
    /// Environment variables, one `NAME=value` per line.
    pub env_vars: String,
    /// Shell command run before the start; the server does not start if it fails.
    pub pre_launch: String,
    /// Command put in front of java (e.g. `nice -n 10`).
    pub wrapper: String,
    /// Shell command run after the server process has exited.
    pub post_exit: String,
    /// Start the server again when it crashes after a successful start.
    pub auto_restart: bool,
    pub installed: bool,
    pub install_error: Option<String>,
    /// Where the server came from, e.g. "prism:<instance folder>".
    pub source: Option<String>,
    /// Server files live in this external folder (imported "in place")
    /// instead of `<id>/server/`. Deleting the server never touches it.
    pub location: Option<String>,
    pub icon: String,
    pub created: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            mc_version: String::new(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            memory_mb: 2048,
            java_path: None,
            java_major: None,
            jvm_args: String::new(),
            min_memory_mb: None,
            perm_gen_mb: None,
            server_args: String::new(),
            env_vars: String::new(),
            pre_launch: String::new(),
            wrapper: String::new(),
            post_exit: String::new(),
            auto_restart: false,
            installed: false,
            install_error: None,
            source: None,
            location: None,
            icon: "grass".into(),
            created: 0,
        }
    }
}

pub fn server_root(base: &Path, id: &str) -> PathBuf {
    base.join(id)
}

/// Folder with the Minecraft server files themselves.
pub fn server_path(base: &Path, id: &str) -> PathBuf {
    if let Ok(cfg) = load(base, id) {
        if let Some(loc) = cfg.location.filter(|l| !l.trim().is_empty()) {
            return PathBuf::from(loc);
        }
    }
    base.join(id).join("server")
}

pub fn load(base: &Path, id: &str) -> Result<ServerConfig> {
    let path = server_root(base, id).join(CONFIG_FILE);
    let text = std::fs::read_to_string(&path)
        .with_context(|| t!("servers.notFound", id = id))?;
    Ok(serde_json::from_str(&text)?)
}

pub fn save(base: &Path, id: &str, cfg: &ServerConfig) -> Result<()> {
    let root = server_root(base, id);
    std::fs::create_dir_all(&root)?;
    std::fs::write(root.join(CONFIG_FILE), serde_json::to_string_pretty(cfg)?)?;
    Ok(())
}

pub fn list_ids(base: &Path) -> Vec<String> {
    let mut ids: Vec<(u64, String)> = std::fs::read_dir(base)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join(CONFIG_FILE).is_file())
                .filter_map(|e| {
                    let id = e.file_name().to_string_lossy().to_string();
                    let created = load(base, &id).map(|c| c.created).unwrap_or(0);
                    Some((created, id))
                })
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.into_iter().map(|(_, id)| id).collect()
}

/// Create the folder of a new server with a unique id.
pub fn create(base: &Path, mut cfg: ServerConfig) -> Result<String> {
    std::fs::create_dir_all(base)
        .with_context(|| t!("servers.createDirFailed", path = base.display()))?;
    let stem = crate::util::slug(&cfg.name);
    let mut id = stem.clone();
    let mut n = 2;
    while server_root(base, &id).exists() {
        id = format!("{stem}-{n}");
        n += 1;
    }
    cfg.created = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if cfg.location.is_none() {
        std::fs::create_dir_all(base.join(&id).join("server"))?;
    }
    save(base, &id, &cfg)?;
    Ok(id)
}

// ---------- EULA ----------

pub fn eula_accepted(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("eula.txt"))
        .map(|t| {
            t.lines()
                .any(|l| l.trim().replace(' ', "").eq_ignore_ascii_case("eula=true"))
        })
        .unwrap_or(false)
}

pub fn accept_eula(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(
        dir.join("eula.txt"),
        "# Accepted in BeaconServerLauncher: https://aka.ms/MinecraftEULA\neula=true\n",
    )?;
    Ok(())
}

// ---------- server.properties ----------

fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('u') => {
                let hex: String = (0..4).filter_map(|_| it.next()).collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

fn escape(v: &str) -> String {
    let mut out = String::new();
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn split_prop(line: &str) -> Option<(String, String)> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
        return None;
    }
    let pos = t.find(['=', ':'])?;
    Some((t[..pos].trim().to_string(), unescape(t[pos + 1..].trim_start())))
}

pub fn read_properties(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("server.properties"))
        .map(|t| t.lines().filter_map(split_prop).collect())
        .unwrap_or_default()
}

pub fn get_property(dir: &Path, key: &str) -> Option<String> {
    read_properties(dir).into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Write values, preserving order and comments.
pub fn write_properties(dir: &Path, values: &[(String, String)]) -> Result<()> {
    let path = dir.join("server.properties");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut pending: Vec<&(String, String)> = values.iter().collect();
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some((k, _)) = split_prop(line) {
            if let Some(pos) = pending.iter().position(|(pk, _)| *pk == k) {
                let (pk, pv) = pending.remove(pos);
                lines.push(format!("{pk}={}", escape(pv)));
                continue;
            }
        }
        lines.push(line.to_string());
    }
    for (k, v) in pending {
        lines.push(format!("{k}={}", escape(v)));
    }
    std::fs::write(path, lines.join("\n") + "\n")?;
    Ok(())
}

/// Initial settings of a new server.
pub fn write_default_properties(dir: &Path, cfg: &ServerConfig) -> Result<()> {
    if dir.join("server.properties").exists() {
        return Ok(());
    }
    let mut v = vec![("motd".to_string(), cfg.name.clone())];
    if cfg.loader != LoaderKind::Vanilla {
        // otherwise the server kicks players of flying mods (jetpacks etc.)
        v.push(("allow-flight".into(), "true".into()));
    }
    write_properties(dir, &v)
}

// ---------- custom icon ----------

/// The launcher's copy of a custom server icon, next to mcsrv.json.
pub const ICON_FILE: &str = "icon.png";
/// `icon` value of a server that uses ICON_FILE instead of a built-in block icon.
pub const CUSTOM_ICON: &str = "custom";

/// Any picture → 64×64 PNG (the size Minecraft wants for server-icon.png).
pub fn icon_from_picture(picture: &Path) -> Result<image::DynamicImage> {
    let img = image::open(picture).map_err(|e| anyhow!(t!("icon.loadFailed", error = e)))?;
    // Small pixel art stays crisp; photos are scaled smoothly.
    let filter = if img.width() < 64 || img.height() < 64 {
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::Lanczos3
    };
    Ok(img.resize_to_fill(64, 64, filter))
}

/// Use a picture as the server icon: in the launcher and in Minecraft's server list
/// (server-icon.png; an existing one is kept once as server-icon.png.bak).
pub fn set_custom_icon(base: &Path, id: &str, picture: &Path) -> Result<()> {
    let icon = icon_from_picture(picture)?;
    icon.save_with_format(server_root(base, id).join(ICON_FILE), image::ImageFormat::Png)?;
    let dir = server_path(base, id);
    if dir.is_dir() {
        let target = dir.join("server-icon.png");
        let backup = dir.join("server-icon.png.bak");
        if target.is_file() && !backup.exists() {
            std::fs::copy(&target, &backup)?;
        }
        icon.save_with_format(&target, image::ImageFormat::Png)?;
    }
    let mut cfg = load(base, id)?;
    cfg.icon = CUSTOM_ICON.into();
    save(base, id, &cfg)
}

/// Take the server's own server-icon.png as the launcher icon (imported packs often have one).
pub fn adopt_server_icon(base: &Path, id: &str) -> bool {
    let src = server_path(base, id).join("server-icon.png");
    src.is_file()
        && icon_from_picture(&src)
            .and_then(|i| Ok(i.save_with_format(server_root(base, id).join(ICON_FILE), image::ImageFormat::Png)?))
            .is_ok()
}

/// The custom icon as a data: URL for the UI.
pub fn icon_data(base: &Path, id: &str, cfg: &ServerConfig) -> Option<String> {
    use base64::Engine;
    if cfg.icon != CUSTOM_ICON {
        return None;
    }
    let bytes = std::fs::read(server_root(base, id).join(ICON_FILE)).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Any picture as a 64×64 PNG data: URL for the UI.
pub fn picture_data_url(picture: &Path) -> Option<String> {
    use base64::Engine;
    let img = icon_from_picture(picture).ok()?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())))
}

// ---------- worlds ----------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WorldInfo {
    pub name: String,
    /// The server loads this world on the next start (`level-name`).
    pub current: bool,
    /// The folder already holds a world; otherwise it is created on the first start.
    pub exists: bool,
    /// Unix seconds of the last save (level.dat modification time).
    pub last_played: Option<u64>,
}

pub fn current_world(dir: &Path) -> String {
    get_property(dir, "level-name")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "world".into())
}

/// Worlds of a server: every top-level folder with a level.dat, plus the current one.
pub fn list_worlds(dir: &Path) -> Vec<WorldInfo> {
    let current = current_world(dir);
    let mut out: Vec<WorldInfo> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join("level.dat").is_file())
                .map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let last_played = std::fs::metadata(e.path().join("level.dat"))
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs());
                    WorldInfo { current: name == current, name, exists: true, last_played }
                })
                .collect()
        })
        .unwrap_or_default();
    if !out.iter().any(|w| w.current) {
        out.push(WorldInfo { name: current, current: true, exists: false, last_played: None });
    }
    // Most recently played first; a world not created yet goes to the top.
    out.sort_by(|a, b| b.last_played.unwrap_or(u64::MAX).cmp(&a.last_played.unwrap_or(u64::MAX)));
    out
}

/// Folders of the server itself that can never be a world.
const NOT_WORLDS: &[&str] = &[
    "mods", "config", "defaultconfigs", "libraries", "logs", "crash-reports", "versions", "kubejs",
    "scripts", "resourcepacks", "datapacks", "plugins", "backups", "journeymap", "local",
];

/// Check a world name typed by the user; returns the trimmed name.
pub fn validate_world_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!(t!("world.enterName"));
    }
    if name.chars().count() > 64 {
        bail!(t!("world.tooLong"));
    }
    if name.starts_with('.') || name.ends_with('.') {
        bail!(t!("world.dot"));
    }
    if let Some(c) = name.chars().find(|c| r#"/\:*?"<>|"#.contains(*c) || c.is_control()) {
        bail!(t!("world.badChar", char = c));
    }
    let upper = name.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem)
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4);
    if reserved || NOT_WORLDS.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        bail!(t!("world.taken"));
    }
    Ok(name.to_string())
}

/// Make `name` the world loaded on the next start. A new world may get a seed;
/// an existing world keeps its seed in level.dat, so `level-seed` is left alone.
pub fn select_world(dir: &Path, name: &str, seed: Option<&str>) -> Result<String> {
    let exists = dir.join(name.trim()).join("level.dat").is_file();
    let name = validate_world_name(name)?;
    let world_dir = dir.join(&name);
    if !exists && world_dir.exists() {
        let empty = std::fs::read_dir(&world_dir).map(|mut rd| rd.next().is_none()).unwrap_or(false);
        if !empty {
            bail!(t!("world.folderExists", name = name));
        }
    }
    let mut values = vec![("level-name".to_string(), name.clone())];
    if !exists {
        values.push(("level-seed".into(), seed.unwrap_or("").trim().to_string()));
    }
    write_properties(dir, &values)?;
    Ok(name)
}

// ---------- mods ----------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ModEntry {
    pub file: String,
    pub name: String,
    pub version: Option<String>,
    pub enabled: bool,
    pub size: u64,
}

pub fn list_mods(dir: &Path) -> Vec<ModEntry> {
    let mods = dir.join("mods");
    let mut out: Vec<ModEntry> = std::fs::read_dir(&mods)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .filter_map(|e| {
                    let file = e.file_name().to_string_lossy().to_string();
                    let lower = file.to_lowercase();
                    let enabled = lower.ends_with(".jar");
                    if !enabled && !lower.ends_with(".jar.disabled") {
                        return None;
                    }
                    let meta = modmeta::read(&e.path());
                    Some(ModEntry {
                        name: meta.name.unwrap_or_else(|| {
                            file.trim_end_matches(".disabled").trim_end_matches(".jar").to_string()
                        }),
                        version: meta.version,
                        enabled,
                        size: e.metadata().map(|m| m.len()).unwrap_or(0),
                        file,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|m| m.name.to_lowercase());
    out
}

fn check_mod_name(file: &str) -> Result<()> {
    if file.contains(['/', '\\']) || file.contains("..") {
        bail!(t!("mods.badFileName"));
    }
    Ok(())
}

pub fn set_mod_enabled(dir: &Path, file: &str, enabled: bool) -> Result<String> {
    check_mod_name(file)?;
    let mods = dir.join("mods");
    let from = mods.join(file);
    let new_name = if enabled {
        file.trim_end_matches(".disabled").to_string()
    } else if file.ends_with(".disabled") {
        file.to_string()
    } else {
        format!("{file}.disabled")
    };
    if new_name != file {
        std::fs::rename(&from, mods.join(&new_name))?;
    }
    Ok(new_name)
}

pub fn remove_mod(dir: &Path, file: &str) -> Result<()> {
    check_mod_name(file)?;
    let path = dir.join("mods").join(file);
    trash::delete(&path).map_err(|e| anyhow!(t!("mods.deleteFailed", file = file, error = e)))
}

pub fn add_mods(dir: &Path, files: &[String]) -> Result<usize> {
    let mods = dir.join("mods");
    std::fs::create_dir_all(&mods)?;
    let mut n = 0;
    for f in files {
        let src = Path::new(f);
        if !f.to_lowercase().ends_with(".jar") || !src.is_file() {
            continue;
        }
        std::fs::copy(src, mods.join(src.file_name().unwrap()))?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn props_roundtrip() {
        let dir = std::env::temp_dir().join("mcsrv-test-props");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.properties"), "#Minecraft\nmotd=A Minecraft Server\npvp=true\n").unwrap();
        write_properties(&dir, &[("pvp".into(), "false".into()), ("motd".into(), "Grüße, Café".into()), ("x".into(), "1".into())]).unwrap();
        let p = read_properties(&dir);
        assert_eq!(p[0], ("motd".to_string(), "Grüße, Café".to_string()));
        assert_eq!(p[1], ("pvp".to_string(), "false".to_string()));
        assert_eq!(p[2], ("x".to_string(), "1".to_string()));
        let text = std::fs::read_to_string(dir.join("server.properties")).unwrap();
        assert!(text.starts_with("#Minecraft\n"));
    }

    #[test]
    fn worlds() {
        assert_eq!(validate_world_name("  Wörld of Pete ").unwrap(), "Wörld of Pete");
        for bad in ["", "mods", "a/b", "a\\b", "..", ".hidden", "con", "COM1.txt"] {
            assert!(validate_world_name(bad).is_err(), "{bad}");
        }
        let dir = std::env::temp_dir().join(format!("mcsrv-worlds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("world")).unwrap();
        std::fs::write(dir.join("world/level.dat"), b"x").unwrap();
        std::fs::write(dir.join("server.properties"), "level-seed=42\n").unwrap();
        let w = list_worlds(&dir);
        assert_eq!(w.len(), 1);
        assert!(w[0].current && w[0].exists);
        select_world(&dir, "Café", None).unwrap();
        assert_eq!(current_world(&dir), "Café");
        assert_eq!(get_property(&dir, "level-seed").as_deref(), Some(""));
        let w = list_worlds(&dir);
        assert_eq!((w[0].name.as_str(), w[0].exists), ("Café", false));
        select_world(&dir, "world", Some("7")).unwrap();
        assert_eq!(get_property(&dir, "level-seed").as_deref(), Some(""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
