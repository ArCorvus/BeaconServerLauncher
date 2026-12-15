//! Prism Launcher: locating the install, listing instances, analysis and import into a server.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::{install::Progress, loaders::LoaderKind, modmeta, util};

// ---------- locating Prism ----------

fn is_prism_data(p: &Path) -> bool {
    p.join("prismlauncher.cfg").is_file() || p.join("instances").is_dir() && p.join("meta").is_dir()
}

fn candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = dirs::data_dir() {
        // Windows: %APPDATA%, Linux: ~/.local/share, macOS: ~/Library/Application Support
        v.push(d.join("PrismLauncher"));
    }
    if let Some(h) = dirs::home_dir() {
        v.push(h.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher"));
        v.push(h.join("scoop/persist/prismlauncher"));
    }
    v
}

/// Find the Prism data folder: the path from settings first, then the standard locations.
/// Returns (folder, how it was found).
pub fn detect(manual: Option<&str>) -> Option<(PathBuf, &'static str)> {
    if let Some(m) = manual.map(str::trim).filter(|m| !m.is_empty()) {
        let p = PathBuf::from(m);
        // An exe file was given: use its folder.
        let p = if p.is_file() { p.parent().map(Path::to_path_buf).unwrap_or(p) } else { p };
        if is_prism_data(&p) {
            return Some((p, "manual"));
        }
        // macOS: data does not live next to the .app; check a nested folder
        if is_prism_data(&p.join("PrismLauncher")) {
            return Some((p.join("PrismLauncher"), "manual"));
        }
    }
    candidates().into_iter().find(|p| is_prism_data(p)).map(|p| (p, "auto"))
}

/// Qt ini files: strip quotes and decode `\xHHHH`.
fn qt_value(raw: &str) -> String {
    let s = raw.trim();
    let s = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(s);
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('x') => {
                let mut hex = String::new();
                while hex.len() < 4 && it.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                    hex.push(it.next().unwrap());
                }
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some('n') => out.push('\n'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

fn read_ini(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else { return map };
    let mut section = String::new();
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') && l.ends_with(']') {
            section = l[1..l.len() - 1].to_string();
            continue;
        }
        if section != "General" && !section.is_empty() {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            map.insert(k.trim().to_string(), qt_value(v));
        }
    }
    map
}

pub fn instances_dir(root: &Path) -> PathBuf {
    let cfg = read_ini(&root.join("prismlauncher.cfg"));
    match cfg.get("InstanceDir").filter(|v| !v.is_empty()) {
        Some(d) => {
            let p = PathBuf::from(d);
            if p.is_absolute() { p } else { root.join(p) }
        }
        None => root.join("instances"),
    }
}

// ---------- instances ----------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInfo {
    pub id: String,
    pub name: String,
    pub mc_version: Option<String>,
    pub loader: Option<LoaderKind>,
    pub loader_version: Option<String>,
    pub mod_count: usize,
    pub pack_type: Option<String>,
    pub max_mem: Option<u32>,
    /// The Java Prism uses for this instance.
    pub java_path: Option<String>,
    /// The instance's own picture (64×64 PNG data: URL), if it has one.
    pub icon_data: Option<String>,
    /// Our block icon closest to a Prism built-in icon (when there is no picture).
    pub block_icon: Option<String>,
    /// The picture file, for carrying the icon over to the server.
    #[serde(skip)]
    pub icon_file: Option<PathBuf>,
}

/// Folder of user icons (`icons` by default, `IconsDir` in prismlauncher.cfg).
fn icons_dir(root: &Path) -> PathBuf {
    let cfg = read_ini(&root.join("prismlauncher.cfg"));
    match cfg.get("IconsDir").filter(|v| !v.is_empty()) {
        Some(d) => {
            let p = PathBuf::from(d);
            if p.is_absolute() { p } else { root.join(p) }
        }
        None => root.join("icons"),
    }
}

/// Picture formats the image library can read (Prism also allows svg, which is skipped).
const ICON_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];

/// The picture of an icon key: `<icons dir>/<key>.<ext>`.
fn icon_file(icons: &Path, key: &str) -> Option<PathBuf> {
    if key.is_empty() || key.contains(['/', '\\']) || key.contains("..") {
        return None;
    }
    ICON_EXTENSIONS.iter().map(|ext| icons.join(format!("{key}.{ext}"))).find(|p| p.is_file())
}

/// Prism's built-in icons (compiled into Prism) mapped to the closest block icon of ours.
fn builtin_block_icon(key: &str) -> Option<&'static str> {
    Some(match key {
        "default" | "grass" | "dirt" | "planks" | "stone" | "brick" => "grass",
        "creeper" | "squarecreeper" => "creeper",
        "diamond" | "netherstar" | "iron" | "gold" => "diamond",
        "tnt" | "flame" => "tnt",
        "chest" => "chest",
        "enderpearl" | "enderman" | "infinity" => "portal",
        "fox" | "bee" | "meat" | "chicken" => "pumpkin",
        _ => return None,
    })
}

fn game_dir(inst: &Path) -> PathBuf {
    let a = inst.join("minecraft");
    if a.is_dir() { a } else { inst.join(".minecraft") }
}

fn read_pack(inst: &Path) -> (Option<String>, Option<LoaderKind>, Option<String>) {
    let Ok(text) = std::fs::read_to_string(inst.join("mmc-pack.json")) else {
        return (None, None, None);
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (None, None, None);
    };
    let mut mc = None;
    let mut loader = None;
    let mut lv = None;
    for c in v["components"].as_array().into_iter().flatten() {
        let ver = c["version"].as_str().map(str::to_string);
        match c["uid"].as_str().unwrap_or("") {
            "net.minecraft" => mc = ver,
            "net.minecraftforge" => (loader, lv) = (Some(LoaderKind::Forge), ver),
            "net.neoforged" => (loader, lv) = (Some(LoaderKind::Neoforge), ver),
            "net.fabricmc.fabric-loader" => (loader, lv) = (Some(LoaderKind::Fabric), ver),
            "org.quiltmc.quilt-loader" => (loader, lv) = (Some(LoaderKind::Quilt), ver),
            _ => {}
        }
    }
    (mc, Some(loader.unwrap_or(LoaderKind::Vanilla)), lv)
}

fn count_mods(dir: &Path) -> usize {
    std::fs::read_dir(dir.join("mods"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().to_lowercase().ends_with(".jar"))
                .count()
        })
        .unwrap_or(0)
}

pub fn list_instances(root: &Path) -> Vec<InstanceInfo> {
    let dir = instances_dir(root);
    let icons = icons_dir(root);
    let mut out: Vec<InstanceInfo> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join("instance.cfg").is_file())
                .map(|e| {
                    let path = e.path();
                    let cfg = read_ini(&path.join("instance.cfg"));
                    let (mc, loader, lv) = read_pack(&path);
                    let id = e.file_name().to_string_lossy().to_string();
                    let key = cfg.get("iconKey").map(String::as_str).unwrap_or("default");
                    let icon_file = icon_file(&icons, key);
                    InstanceInfo {
                        icon_data: icon_file.as_deref().and_then(crate::servers::picture_data_url),
                        block_icon: builtin_block_icon(key).map(str::to_string),
                        icon_file,
                        name: cfg.get("name").cloned().filter(|n| !n.is_empty()).unwrap_or(id.clone()),
                        mc_version: mc,
                        loader,
                        loader_version: lv,
                        mod_count: count_mods(&game_dir(&path)),
                        pack_type: cfg.get("ManagedPackType").cloned().filter(|s| !s.is_empty()),
                        max_mem: cfg
                            .get("OverrideMemory")
                            .filter(|v| v.as_str() == "true")
                            .and_then(|_| cfg.get("MaxMemAlloc"))
                            .and_then(|v| v.parse().ok()),
                        java_path: cfg.get("JavaPath").cloned().filter(|s| !s.is_empty()),
                        id,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|i| i.name.to_lowercase());
    out
}

fn instance_path(root: &Path, id: &str) -> Result<PathBuf> {
    if id.contains(['/', '\\']) || id.contains("..") {
        bail!(t!("prism.invalidInstance"));
    }
    let p = instances_dir(root).join(id);
    if !p.join("instance.cfg").is_file() {
        bail!(t!("prism.instanceNotFoundId", id = id));
    }
    Ok(p)
}

// ---------- analysis ----------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportMod {
    pub file: String,
    pub name: String,
    /// client | server | both | maybe_client | unknown
    pub side: String,
    /// The data is reliable (not a guess).
    pub certain: bool,
    pub reason: String,
    pub include: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportFolder {
    pub name: String,
    pub include: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub instance: InstanceInfo,
    pub mods: Vec<ImportMod>,
    pub folders: Vec<ImportFolder>,
    pub worlds: Vec<String>,
    pub modrinth_ok: bool,
    pub suggested_memory: u32,
}

/// Folders the server needs (copied by default).
const SERVER_FOLDERS: &[&str] = &[
    "config", "defaultconfigs", "kubejs", "scripts", "global_packs", "global_data_packs",
    "datapacks", "openloader", "paxi", "patchouli_books",
];
/// Folders that are never shown.
const HIDDEN_FOLDERS: &[&str] = &[
    "mods", "saves", "logs", "crash-reports", "screenshots", ".mixin.out", ".cache", "cache",
    "natives", "assets", "versions", "libraries",
];

#[derive(Default)]
struct IndexEntry {
    name: Option<String>,
    side: Option<String>,
    sha1: Option<String>,
}

/// Prism/packwiz metadata: mods/.index/*.pw.toml
fn read_index(mods: &Path) -> HashMap<String, IndexEntry> {
    let mut map = HashMap::new();
    let Ok(rd) = std::fs::read_dir(mods.join(".index")) else { return map };
    for e in rd.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        let Ok(v) = toml::from_str::<toml::Value>(&text) else { continue };
        let Some(file) = v.get("filename").and_then(|x| x.as_str()) else { continue };
        let s = |x: Option<&toml::Value>| x.and_then(|x| x.as_str()).map(str::to_string).filter(|s| !s.is_empty());
        let dl = v.get("download");
        let sha1 = if s(dl.and_then(|d| d.get("hash-format"))).as_deref() == Some("sha1") {
            s(dl.and_then(|d| d.get("hash")))
        } else {
            None
        };
        map.insert(
            file.to_string(),
            IndexEntry { name: s(v.get("name")), side: s(v.get("side")), sha1 },
        );
    }
    map
}

#[derive(Clone)]
struct ModrinthSide {
    client: String,
    server: String,
}

/// Ask Modrinth by file hashes whether a mod is needed on the server.
async fn modrinth_sides(http: &reqwest::Client, hashes: &[String]) -> Result<HashMap<String, ModrinthSide>> {
    let mut hash_to_project: HashMap<String, String> = HashMap::new();
    for chunk in hashes.chunks(500) {
        let resp: HashMap<String, serde_json::Value> = http
            .post("https://api.modrinth.com/v2/version_files")
            .json(&serde_json::json!({ "hashes": chunk, "algorithm": "sha1" }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        for (h, v) in resp {
            if let Some(pid) = v["project_id"].as_str() {
                hash_to_project.insert(h, pid.to_string());
            }
        }
    }
    let ids: Vec<String> = hash_to_project.values().cloned().collect::<HashSet<_>>().into_iter().collect();
    let mut sides: HashMap<String, ModrinthSide> = HashMap::new();
    for chunk in ids.chunks(100) {
        let list: Vec<serde_json::Value> = http
            .get("https://api.modrinth.com/v2/projects")
            .query(&[("ids", serde_json::to_string(chunk)?)])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        for p in list {
            if let Some(id) = p["id"].as_str() {
                sides.insert(
                    id.to_string(),
                    ModrinthSide {
                        client: p["client_side"].as_str().unwrap_or("unknown").to_string(),
                        server: p["server_side"].as_str().unwrap_or("unknown").to_string(),
                    },
                );
            }
        }
    }
    Ok(hash_to_project
        .into_iter()
        .filter_map(|(h, pid)| sides.get(&pid).map(|s| (h, s.clone())))
        .collect())
}

struct LocalMod {
    file: String,
    name: String,
    sha1: Option<String>,
    index_side: Option<String>,
    meta: modmeta::ModMeta,
}

pub async fn analyze(http: &reqwest::Client, root: &Path, id: &str) -> Result<Analysis> {
    let inst = instance_path(root, id)?;
    let instance = list_instances(root)
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| anyhow!(t!("prism.instanceNotFound")))?;
    let gdir = game_dir(&inst);

    let gd = gdir.clone();
    let (locals, folders, worlds) = tokio::task::spawn_blocking(move || {
        let mods_dir = gd.join("mods");
        let index = read_index(&mods_dir);
        let mut locals = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&mods_dir) {
            for e in rd.flatten() {
                let file = e.file_name().to_string_lossy().to_string();
                if !file.to_lowercase().ends_with(".jar") || !e.path().is_file() {
                    continue;
                }
                let idx = index.get(&file);
                let meta = modmeta::read(&e.path());
                let sha1 = idx.and_then(|i| i.sha1.clone()).or_else(|| util::sha1_file(&e.path()).ok());
                let name = idx
                    .and_then(|i| i.name.clone())
                    .or_else(|| meta.name.clone())
                    .unwrap_or_else(|| file.trim_end_matches(".jar").to_string());
                locals.push(LocalMod {
                    file,
                    name,
                    sha1,
                    index_side: idx.and_then(|i| i.side.clone()),
                    meta,
                });
            }
        }
        let mut folders: Vec<ImportFolder> = std::fs::read_dir(&gd)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .filter(|n| !HIDDEN_FOLDERS.contains(&n.as_str()))
                    .map(|n| ImportFolder { include: SERVER_FOLDERS.contains(&n.as_str()), name: n })
                    .collect()
            })
            .unwrap_or_default();
        folders.sort_by(|a, b| b.include.cmp(&a.include).then(a.name.cmp(&b.name)));
        let mut worlds: Vec<String> = std::fs::read_dir(gd.join("saves"))
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().join("level.dat").is_file())
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        worlds.sort();
        (locals, folders, worlds)
    })
    .await?;

    let hashes: Vec<String> = locals.iter().filter_map(|m| m.sha1.clone()).collect();
    let (modrinth, modrinth_ok) = match modrinth_sides(http, &hashes).await {
        Ok(m) => (m, true),
        Err(_) => (HashMap::new(), false),
    };

    let mut mods: Vec<ImportMod> = locals
        .into_iter()
        .map(|m| {
            let (side, certain, reason) = classify(&m, &modrinth);
            ImportMod {
                include: side != "client",
                file: m.file,
                name: m.name,
                side: side.into(),
                certain,
                reason,
            }
        })
        .collect();
    mods.sort_by(|a, b| a.include.cmp(&b.include).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));

    let n = instance.mod_count as u32;
    let base_mem = if n == 0 { 2048 } else if n < 100 { 4096 } else if n < 250 { 6144 } else { 8192 };
    let suggested_memory = base_mem.max(instance.max_mem.unwrap_or(0));
    Ok(Analysis { instance, mods, folders, worlds, modrinth_ok, suggested_memory })
}

fn classify(m: &LocalMod, modrinth: &HashMap<String, ModrinthSide>) -> (&'static str, bool, String) {
    match m.index_side.as_deref() {
        Some("client") => return ("client", true, t!("prism.reason.prismClient")),
        Some("server") => return ("server", true, t!("prism.reason.prismServer")),
        Some("both") => return ("both", true, t!("prism.reason.prismBoth")),
        _ => {}
    }
    if let Some(s) = m.sha1.as_ref().and_then(|h| modrinth.get(h)) {
        if s.server == "unsupported" {
            return ("client", true, t!("prism.reason.modrinthClient"));
        }
        if s.client == "unsupported" {
            return ("server", true, t!("prism.reason.modrinthServer"));
        }
        if s.server == "required" || s.server == "optional" {
            return ("both", true, t!("prism.reason.modrinthBoth", need = if s.server == "required" { t!("prism.reason.required") } else { t!("prism.reason.optional") }));
        }
    }
    if let Some(h) = &m.meta.client_hint {
        return if m.meta.client_certain { ("client", true, h.clone()) } else { ("maybe_client", false, t!("prism.reason.maybeClient", hint = h)) };
    }
    if let Some(id) = &m.meta.id {
        if modmeta::KNOWN_CLIENT_MODS.contains(&id.to_lowercase().as_str()) {
            return ("client", true, t!("prism.reason.known"));
        }
    }
    ("unknown", false, t!("prism.reason.unknown"))
}

// ---------- import ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRequest {
    pub instance: String,
    pub name: String,
    pub include_mods: Vec<String>,
    pub folders: Vec<String>,
    pub world: Option<String>,
    pub memory_mb: u32,
}

pub struct ImportPlan {
    pub game_dir: PathBuf,
    pub mods: Vec<String>,
    pub folders: Vec<String>,
    pub world: Option<String>,
    /// Java of the Prism instance (used if its version matches).
    pub java: Option<String>,
}

pub fn plan(root: &Path, req: &ImportRequest) -> Result<(InstanceInfo, ImportPlan)> {
    let inst = instance_path(root, &req.instance)?;
    let info = list_instances(root)
        .into_iter()
        .find(|i| i.id == req.instance)
        .ok_or_else(|| anyhow!(t!("prism.instanceNotFound")))?;
    if info.mc_version.is_none() {
        bail!(t!("prism.noMcVersion"));
    }
    for n in req.include_mods.iter().chain(req.folders.iter()).chain(req.world.iter()) {
        if n.contains(['/', '\\']) || n.contains("..") {
            bail!(t!("prism.invalidName", name = n));
        }
    }
    let java = info.java_path.clone();
    Ok((
        info,
        ImportPlan {
            game_dir: game_dir(&inst),
            mods: req.include_mods.clone(),
            folders: req.folders.clone(),
            world: req.world.clone().filter(|w| !w.is_empty()),
            java,
        },
    ))
}

/// Copy mods, folders and the world from the instance into the server folder.
pub async fn copy_files(plan: ImportPlan, dir: PathBuf, p: Progress) -> Result<()> {
    tokio::task::spawn_blocking(move || -> Result<()> {
        let mods = dir.join("mods");
        std::fs::create_dir_all(&mods)?;
        let total = plan.mods.len();
        for (i, m) in plan.mods.iter().enumerate() {
            if i % 10 == 0 {
                p.status(t!("prism.copyingMods", i = i, total = total));
            }
            std::fs::copy(plan.game_dir.join("mods").join(m), mods.join(m))
                .with_context(|| t!("prism.copyModFailed", name = m))?;
        }
        p.msg(t!("prism.copiedMods", total = total));
        for f in &plan.folders {
            let src = plan.game_dir.join(f);
            if src.is_dir() {
                p.msg(t!("prism.copyingFolder", name = f));
                util::copy_dir(&src, &dir.join(f))?;
            }
        }
        if let Some(w) = &plan.world {
            p.msg(t!("prism.copyingWorld", name = w));
            let src = plan.game_dir.join("saves").join(w);
            util::copy_dir(&src, &dir.join("world"))?;
            // client-side files the server does not need
            let _ = std::fs::remove_file(dir.join("world").join("session.lock"));
        }
        Ok(())
    })
    .await??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_values() {
        assert_eq!(qt_value("\"DropVersion - Odyssey [FA]\""), "DropVersion - Odyssey [FA]");
        assert_eq!(qt_value("Caf\\xe9 \\x2603"), "Café ☃");
    }
}

/// Check against a real Prism: `cargo test real_prism -- --ignored --nocapture`
/// (the path comes from the MCSRV_PRISM variable).
#[cfg(test)]
mod real_tests {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn real_prism() {
        let Ok(path) = std::env::var("MCSRV_PRISM") else { return };
        let (root, how) = detect(Some(&path)).expect("Prism not found");
        println!("Prism: {} ({how})", root.display());
        let http = reqwest::Client::builder().user_agent("BeaconServerLauncher/test").build().unwrap();
        for i in list_instances(&root) {
            println!(
                "- {} | {:?} {:?} {:?} | mods {} | icon: picture={} block={:?}",
                i.name, i.mc_version, i.loader, i.loader_version, i.mod_count, i.icon_data.is_some(), i.block_icon
            );
            if i.mod_count == 0 {
                continue;
            }
            let a = analyze(&http, &root, &i.id).await.unwrap();
            let count = |s: &str| a.mods.iter().filter(|m| m.side == s).count();
            println!(
                "    modrinth={} client={} server={} both={} unknown={} | excluded {} | folders: {:?} | worlds: {:?} | memory {}",
                a.modrinth_ok, count("client"), count("server"), count("both"), count("unknown"),
                a.mods.iter().filter(|m| !m.include).count(),
                a.folders.iter().filter(|f| f.include).map(|f| &f.name).collect::<Vec<_>>(),
                a.worlds, a.suggested_memory
            );
            for m in a.mods.iter().filter(|m| !m.include) {
                println!("      x {} — {}", m.name, m.reason);
            }
        }
    }
}
