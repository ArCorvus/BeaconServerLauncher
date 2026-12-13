//! Importing an existing server from a folder or a zip archive (e.g. a CurseForge server pack).
//!
//! Detection never runs anything from the pack: scripts and metadata are only read as text.
//! Loader installers are always downloaded from the official repositories.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

use crate::{install::Progress, loaders::LoaderKind};

/// Top-level entries that are never copied: logs and the pack author's EULA acceptance
/// (the EULA must be accepted by the user in the launcher).
const SKIP_TOP: &[&str] = &["logs", "crash-reports", "eula.txt", "__MACOSX", ".DS_Store"];

/// Biggest text file read during detection.
const MAX_TEXT: u64 = 4 * 1024 * 1024;

// ---------- source: folder or zip ----------

enum Source {
    Dir(PathBuf),
    Zip {
        archive: ZipArchive<BufReader<File>>,
        /// Common folder inside the archive ("Pack/"), or empty.
        prefix: String,
        /// Entry names relative to `prefix`, '/'-separated; folders end with '/'.
        names: Vec<String>,
    },
}

fn is_zip(path: &Path) -> bool {
    path.extension().map(|e| e.eq_ignore_ascii_case("zip")).unwrap_or(false)
}

/// Common top folder of all archive entries, if every entry lives inside one.
fn common_prefix(names: &[String]) -> String {
    let mut top: Option<&str> = None;
    for n in names {
        let Some((first, _)) = n.split_once('/') else { return String::new() };
        if first == "__MACOSX" {
            continue;
        }
        match top {
            None => top = Some(first),
            Some(t) if t == first => {}
            _ => return String::new(),
        }
    }
    match top {
        Some(t) if !is_server_folder(t) => format!("{t}/"),
        _ => String::new(),
    }
}

/// Folders that belong to a server itself (so they are never treated as a wrapper folder).
fn is_server_folder(name: &str) -> bool {
    ["mods", "config", "libraries", "world", "kubejs", "defaultconfigs", "scripts", "versions"]
        .iter()
        .any(|f| f.eq_ignore_ascii_case(name))
}

/// A folder that holds nothing but one sub-folder: the real server is inside it.
fn unwrap_single_dir(dir: PathBuf) -> PathBuf {
    let Ok(rd) = std::fs::read_dir(&dir) else { return dir };
    let entries: Vec<_> = rd.flatten().collect();
    if entries.len() == 1
        && entries[0].path().is_dir()
        && !is_server_folder(&entries[0].file_name().to_string_lossy())
    {
        return entries[0].path();
    }
    dir
}

impl Source {
    fn open(path: &Path) -> Result<Source> {
        if path.is_dir() {
            return Ok(Source::Dir(unwrap_single_dir(path.to_path_buf())));
        }
        if !path.is_file() {
            bail!("Путь не найден: {}", path.display());
        }
        if !is_zip(path) {
            bail!("Поддерживаются папки и архивы .zip");
        }
        let f = File::open(path).with_context(|| format!("Не удалось открыть {}", path.display()))?;
        let archive = ZipArchive::new(BufReader::new(f)).context("Файл не похож на zip-архив")?;
        let raw: Vec<String> = archive.file_names().map(|n| n.replace('\\', "/")).collect();
        let prefix = common_prefix(&raw);
        let names = raw
            .iter()
            .filter_map(|n| n.strip_prefix(prefix.as_str()).map(str::to_string))
            .filter(|n| !n.is_empty())
            .collect();
        Ok(Source::Zip { archive, prefix, names })
    }

    /// Immediate children of a folder (names only).
    fn list(&self, rel: &str) -> Vec<String> {
        match self {
            Source::Dir(root) => std::fs::read_dir(root.join(rel))
                .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
                .unwrap_or_default(),
            Source::Zip { names, .. } => {
                let base = if rel.is_empty() { String::new() } else { format!("{}/", rel.trim_end_matches('/')) };
                let set: BTreeSet<String> = names
                    .iter()
                    .filter_map(|n| n.strip_prefix(base.as_str()))
                    .filter_map(|rest| rest.split('/').next())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                set.into_iter().collect()
            }
        }
    }

    fn exists(&self, rel: &str) -> bool {
        match self {
            Source::Dir(root) => root.join(rel).exists(),
            Source::Zip { names, .. } => {
                let dir = format!("{rel}/");
                names.iter().any(|n| n == rel || n.starts_with(&dir))
            }
        }
    }

    fn read_bytes(&mut self, rel: &str, limit: u64) -> Option<Vec<u8>> {
        let mut buf = Vec::new();
        match self {
            Source::Dir(root) => {
                let f = File::open(root.join(rel)).ok()?;
                f.take(limit).read_to_end(&mut buf).ok()?;
            }
            Source::Zip { archive, prefix, .. } => {
                let e = archive.by_name(&format!("{prefix}{rel}")).ok()?;
                e.take(limit).read_to_end(&mut buf).ok()?;
            }
        }
        Some(buf)
    }

    fn read_text(&mut self, rel: &str) -> Option<String> {
        self.read_bytes(rel, MAX_TEXT).map(|b| String::from_utf8_lossy(&b).to_string())
    }
}

// ---------- detection ----------

#[derive(Default)]
struct Detected {
    mc: Option<String>,
    loader: Option<LoaderKind>,
    loader_version: Option<String>,
    notes: Vec<String>,
}

impl Detected {
    fn set_mc(&mut self, v: &str, from: &str) {
        let v = v.trim();
        if self.mc.is_none() && !v.is_empty() {
            self.mc = Some(v.to_string());
            self.notes.push(format!("Minecraft {v} — {from}"));
        }
    }

    fn set_loader(&mut self, kind: LoaderKind, version: Option<&str>, from: &str) {
        let version = version.map(str::trim).filter(|v| !v.is_empty());
        match self.loader {
            None => {
                self.loader = Some(kind);
                self.loader_version = version.map(str::to_string);
                self.notes.push(format!(
                    "{}{} — {from}",
                    kind.title(),
                    version.map(|v| format!(" {v}")).unwrap_or_default()
                ));
            }
            Some(k) if k == kind && self.loader_version.is_none() && version.is_some() => {
                self.loader_version = version.map(str::to_string);
                self.notes.push(format!("{} {} — {from}", kind.title(), version.unwrap()));
            }
            _ => {}
        }
    }
}

/// Text right after `marker` up to the next '/', '"', whitespace or quote.
fn segment_after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let start = text.find(marker)? + marker.len();
    let rest = &text[start..];
    let end = rest
        .find(|c: char| c == '/' || c == '\\' || c == '"' || c == '\'' || c.is_whitespace())
        .unwrap_or(rest.len());
    Some(&rest[..end]).filter(|s| !s.is_empty())
}

/// "1.20.1-47.4.23" → ("1.20.1", "47.4.23").
fn split_mc_version(s: &str) -> Option<(&str, &str)> {
    let (a, b) = s.split_once('-')?;
    (!a.is_empty() && !b.is_empty()).then_some((a, b))
}

/// Minecraft version for a NeoForge version: 21.1.77 → 1.21.1, 21.0.5 → 1.21, 26.1.0.3 → 26.1.
fn mc_from_neoforge(v: &str) -> Option<String> {
    let parts: Vec<&str> = v.split(['.', '-']).collect();
    let major: u32 = parts.first()?.parse().ok()?;
    let minor: u32 = parts.get(1)?.parse().ok()?;
    if major < 26 {
        Some(if minor == 0 { format!("1.{major}") } else { format!("1.{major}.{minor}") })
    } else {
        let patch: u32 = parts.get(2)?.parse().ok()?;
        Some(if patch == 0 { format!("{major}.{minor}") } else { format!("{major}.{minor}.{patch}") })
    }
}

/// Look for library paths in a start script or args file.
fn scan_script(d: &mut Detected, text: &str, from: &str) {
    let t = text.replace('\\', "/");
    if let Some(s) = segment_after(&t, "libraries/net/minecraftforge/forge/") {
        if let Some((mc, v)) = split_mc_version(s) {
            d.set_mc(mc, from);
            d.set_loader(LoaderKind::Forge, Some(v), from);
        }
    }
    if let Some(v) = segment_after(&t, "libraries/net/neoforged/neoforge/") {
        d.set_loader(LoaderKind::Neoforge, Some(v), from);
    }
    if let Some(s) = segment_after(&t, "libraries/net/neoforged/forge/") {
        if let Some((mc, v)) = split_mc_version(s) {
            d.set_mc(mc, from);
            d.set_loader(LoaderKind::Neoforge, Some(v), from);
        }
    }
    if let Some(s) = segment_after(&t, "fabric-server-mc.") {
        parse_fabric_launcher_name(d, &format!("fabric-server-mc.{s}"), from);
    }
}

/// fabric-server-mc.26.3-loader.0.20.1-launcher.1.1.2.jar
fn parse_fabric_launcher_name(d: &mut Detected, name: &str, from: &str) {
    let Some(rest) = name.strip_prefix("fabric-server-mc.") else { return };
    let Some((mc, rest)) = rest.split_once("-loader.") else { return };
    let lv = rest.split("-launcher").next().unwrap_or("");
    d.set_mc(mc, from);
    d.set_loader(LoaderKind::Fabric, Some(lv), from);
}

/// KEY=value / KEY: value from simple config files.
fn kv<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| {
        let l = l.trim();
        if l.starts_with('#') {
            return None;
        }
        let rest = l.strip_prefix(key)?.trim_start();
        let rest = rest.strip_prefix('=').or_else(|| rest.strip_prefix(':'))?;
        Some(rest.trim().trim_matches(|c| c == '"' || c == '\''))
    })
    .filter(|v| !v.is_empty())
}

fn loader_from_name(s: &str) -> Option<LoaderKind> {
    match s.trim().to_ascii_lowercase().as_str() {
        "forge" => Some(LoaderKind::Forge),
        "neoforge" | "neoforged" => Some(LoaderKind::Neoforge),
        "fabric" => Some(LoaderKind::Fabric),
        "quilt" => Some(LoaderKind::Quilt),
        "vanilla" => Some(LoaderKind::Vanilla),
        _ => None,
    }
}

fn newest(mut v: Vec<String>) -> Option<String> {
    v.sort_by(|a, b| crate::util::cmp_versions(b, a));
    v.into_iter().next()
}

fn detect(src: &mut Source) -> Detected {
    let mut d = Detected::default();
    let root = src.list("");

    // 1. ServerPackCreator variables.txt and ServerStarter config.
    if let Some(t) = src.read_text("variables.txt") {
        if let Some(v) = kv(&t, "MINECRAFT_VERSION") {
            d.set_mc(v, "variables.txt");
        }
        if let Some(k) = kv(&t, "MODLOADER").and_then(loader_from_name) {
            d.set_loader(k, kv(&t, "MODLOADER_VERSION"), "variables.txt");
        }
    }
    if let Some(t) = src.read_text("server-setup-config.yaml") {
        if let Some(v) = kv(&t, "mcVersion") {
            d.set_mc(v, "server-setup-config.yaml");
        }
        if let Some(k) = kv(&t, "modloader").or_else(|| kv(&t, "type")).and_then(loader_from_name) {
            d.set_loader(k, kv(&t, "loaderVersion"), "server-setup-config.yaml");
        }
    }

    // 2. Start scripts (only read, never executed).
    for name in &root {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".bat") || lower.ends_with(".sh") || lower.ends_with(".cmd") || lower.ends_with(".ps1") {
            if let Some(t) = src.read_text(name) {
                scan_script(&mut d, &t, name);
            }
        }
    }

    // 3. Installed libraries.
    for s in src.list("libraries/net/minecraftforge/forge") {
        if let Some((mc, v)) = split_mc_version(&s) {
            d.set_mc(mc, "libraries");
            d.set_loader(LoaderKind::Forge, Some(v), "libraries");
        }
    }
    if let Some(v) = newest(src.list("libraries/net/neoforged/neoforge")) {
        d.set_loader(LoaderKind::Neoforge, Some(&v), "libraries");
    }
    for s in src.list("libraries/net/neoforged/forge") {
        if let Some((mc, v)) = split_mc_version(&s) {
            d.set_mc(mc, "libraries");
            d.set_loader(LoaderKind::Neoforge, Some(v), "libraries");
        }
    }
    if let Some(v) = newest(src.list("libraries/net/fabricmc/fabric-loader")) {
        d.set_loader(LoaderKind::Fabric, Some(&v), "libraries");
    }
    if let Some(v) = newest(src.list("libraries/org/quiltmc/quilt-loader")) {
        d.set_loader(LoaderKind::Quilt, Some(&v), "libraries");
    }
    for s in src.list("libraries/net/minecraft/server") {
        // "1.20.1-20230612.114412" (Forge) or "1.20.1"
        let mc = s.split('-').next().unwrap_or(&s);
        d.set_mc(mc, "libraries");
    }

    // 4. Jars in the root folder.
    for name in &root {
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".jar") {
            continue;
        }
        let stem = &name[..name.len() - 4];
        if lower.starts_with("fabric-server-mc.") {
            parse_fabric_launcher_name(&mut d, name, name);
        } else if lower == "fabric-server-launch.jar" {
            d.set_loader(LoaderKind::Fabric, None, name);
        } else if lower == "quilt-server-launch.jar" {
            d.set_loader(LoaderKind::Quilt, None, name);
        } else if let Some(rest) = stem.strip_prefix("neoforge-") {
            let v = rest.trim_end_matches("-installer");
            d.set_loader(LoaderKind::Neoforge, Some(v), name);
        } else if let Some(rest) = stem.strip_prefix("forge-") {
            let rest = rest
                .trim_end_matches("-installer")
                .trim_end_matches("-universal")
                .trim_end_matches("-shim");
            if let Some((mc, v)) = split_mc_version(rest) {
                d.set_mc(mc, name);
                d.set_loader(LoaderKind::Forge, Some(v), name);
            }
        } else if let Some(mc) = stem.strip_prefix("minecraft_server.") {
            d.set_mc(mc, name);
        }
    }
    if let Some(v) = newest(src.list("versions")) {
        d.set_mc(&v, "versions");
    }
    for name in src.list(".fabric/server") {
        // fabric-loader-server-0.20.1-minecraft-26.3.jar
        if let Some(rest) = name.strip_prefix("fabric-loader-server-") {
            if let Some((lv, mc)) = rest.trim_end_matches(".jar").split_once("-minecraft-") {
                d.set_mc(mc, ".fabric");
                d.set_loader(LoaderKind::Fabric, Some(lv), ".fabric");
            }
        }
    }

    // 5. The last server log.
    if let Some(log) = src.read_text("logs/latest.log") {
        for line in log.lines().take(400) {
            if let Some(i) = line.find("Loading Minecraft ") {
                // "Loading Minecraft 26.3 with Fabric Loader 0.20.1"
                let rest = &line[i + "Loading Minecraft ".len()..];
                let mc = rest.split_whitespace().next().unwrap_or("");
                d.set_mc(mc, "logs/latest.log");
                if let Some(lv) = rest.split("Fabric Loader ").nth(1) {
                    d.set_loader(LoaderKind::Fabric, lv.split_whitespace().next(), "logs/latest.log");
                }
            } else if let Some(i) = line.find("Starting minecraft server version ") {
                let mc = line[i + "Starting minecraft server version ".len()..].trim();
                d.set_mc(mc, "logs/latest.log");
            }
        }
    }

    // 6. Vanilla server.jar carries version.json inside.
    if d.mc.is_none() && src.exists("server.jar") {
        if let Some(bytes) = src.read_bytes("server.jar", 200 * 1024 * 1024) {
            if let Ok(mut z) = ZipArchive::new(std::io::Cursor::new(bytes)) {
                if let Ok(mut e) = z.by_name("version.json") {
                    let mut s = String::new();
                    if e.read_to_string(&mut s).is_ok() {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                            if let Some(id) = v["id"].as_str() {
                                d.set_mc(id, "server.jar");
                            }
                        }
                    }
                }
            }
        }
    }

    // 7. NeoForge version implies the Minecraft version.
    if d.mc.is_none() && d.loader == Some(LoaderKind::Neoforge) {
        if let Some(mc) = d.loader_version.as_deref().and_then(mc_from_neoforge) {
            d.set_mc(&mc, "версия NeoForge");
        }
    }
    if d.loader.is_none() && (src.exists("server.jar") || d.mc.is_some()) {
        d.set_loader(LoaderKind::Vanilla, None, "нет признаков загрузчика модов");
    }
    d
}

/// -Xmx8192m / -Xmx8G → megabytes.
fn parse_xmx(arg: &str) -> Option<u32> {
    let v = arg.strip_prefix("-Xmx")?;
    let (num, unit) = v.split_at(v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len()));
    let n: u64 = num.parse().ok()?;
    let mb = match unit.to_ascii_lowercase().as_str() {
        "g" => n * 1024,
        "m" => n,
        "k" => n / 1024,
        "" => n / (1024 * 1024),
        _ => return None,
    };
    u32::try_from(mb).ok()
}

/// JVM arguments the pack suggests: (memory in MB, the other arguments).
fn pack_jvm_args(src: &mut Source) -> (Option<u32>, Option<String>) {
    let mut lines = Vec::new();
    if let Some(t) = src.read_text("user_jvm_args.txt") {
        lines.extend(
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(str::to_string),
        );
    }
    if let Some(t) = src.read_text("variables.txt") {
        if let Some(a) = kv(&t, "JAVA_ARGS") {
            lines.push(a.to_string());
        }
    }
    let mut mem = None;
    let mut rest = Vec::new();
    for arg in crate::util::split_args(&lines.join(" ")) {
        if let Some(m) = parse_xmx(&arg) {
            mem = Some(m);
        } else if !arg.starts_with("-Xms") {
            rest.push(arg);
        }
    }
    (mem, (!rest.is_empty()).then(|| rest.join(" ")))
}

/// Pack name without "server"/"serverpack" words: "Craft to Exile 2 SERVER-2.1.4" → "Craft to Exile 2-2.1.4".
fn clean_name(raw: &str) -> String {
    let words: Vec<&str> = raw.split(' ').collect();
    let mut out: Vec<String> = Vec::new();
    for w in words {
        let lower = w.to_ascii_lowercase();
        let stripped = ["serverpack", "server-pack", "server_pack", "server"]
            .iter()
            .find_map(|s| lower.strip_prefix(s).map(|r| &w[w.len() - r.len()..]));
        match stripped {
            Some(r) if r.is_empty() => {}
            Some(r) if r.starts_with(['-', '_']) => {
                if let Some(last) = out.last_mut() {
                    last.push_str(r);
                } else {
                    out.push(r.trim_start_matches(['-', '_']).to_string());
                }
            }
            _ => out.push(w.to_string()),
        }
    }
    let name = out.join(" ").trim().trim_matches(['-', '_']).trim().to_string();
    if name.is_empty() { raw.trim().to_string() } else { name }
}

// ---------- analysis ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerAnalysis {
    pub source: String,
    /// "dir" or "zip"
    pub kind: String,
    pub name: String,
    pub mc_version: Option<String>,
    pub loader: Option<LoaderKind>,
    pub loader_version: Option<String>,
    /// Where each detected value came from.
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
    pub mod_count: usize,
    pub has_world: bool,
    /// The folder can be launched as is (no loader installation needed).
    pub ready: bool,
    pub pack_memory: Option<u32>,
    pub pack_jvm_args: Option<String>,
    pub suggested_memory: u32,
}

pub fn analyze(path: &Path) -> Result<ServerAnalysis> {
    let mut src = Source::open(path)?;
    let det = detect(&mut src);
    let (pack_memory, pack_jvm_args) = pack_jvm_args(&mut src);
    let mod_count = src
        .list("mods")
        .iter()
        .filter(|n| n.to_ascii_lowercase().ends_with(".jar"))
        .count();
    let level = src
        .read_text("server.properties")
        .and_then(|t| kv(&t, "level-name").map(str::to_string))
        .unwrap_or_else(|| "world".into());
    let has_world = src.exists(&format!("{level}/level.dat"));
    let (kind, ready, stem) = match &src {
        Source::Dir(root) => (
            "dir",
            crate::loaders::launch_ready(root),
            root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        ),
        Source::Zip { .. } => (
            "zip",
            false,
            path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        ),
    };

    let mut warnings = Vec::new();
    if det.mc.is_none() {
        warnings.push("Не удалось определить версию Minecraft — выберите её вручную.".into());
    }
    if det.loader.is_some_and(|l| l != LoaderKind::Vanilla) && det.loader_version.is_none() {
        warnings.push("Версия загрузчика не найдена — будет установлена рекомендуемая.".into());
    }
    if det.loader.is_some_and(|l| l != LoaderKind::Vanilla) && mod_count == 0 {
        warnings.push(
            "В папке mods нет модов. Возможно, это установщик, который скачивает моды сам при запуске \
             (ServerStarter) — такие сборки пока не поддерживаются."
                .into(),
        );
    }

    let base_mem = match mod_count {
        0 => 2048,
        1..=99 => 4096,
        100..=249 => 6144,
        _ => 8192,
    };
    Ok(ServerAnalysis {
        source: path.to_string_lossy().to_string(),
        kind: kind.into(),
        name: clean_name(&stem),
        mc_version: det.mc,
        loader: det.loader,
        loader_version: det.loader_version,
        notes: det.notes,
        warnings,
        mod_count,
        has_world,
        ready,
        suggested_memory: pack_memory.unwrap_or(base_mem).clamp(1024, 32768),
        pack_memory,
        pack_jvm_args,
    })
}

// ---------- import ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerImportRequest {
    pub source: String,
    pub name: String,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub memory_mb: u32,
    pub jvm_args: Option<String>,
    /// Use the folder where it is instead of copying it (folders only).
    pub in_place: bool,
}

/// What the installer has to do with the files before installing the loader.
pub enum Plan {
    CopyDir(PathBuf),
    ExtractZip(PathBuf),
    InPlace,
}

/// Validate the request and turn it into a plan plus the server folder to use in place.
pub fn plan(req: &ServerImportRequest) -> Result<(Plan, Option<PathBuf>)> {
    let path = PathBuf::from(req.source.trim());
    if req.mc_version.trim().is_empty() {
        bail!("Укажите версию Minecraft");
    }
    if path.is_dir() {
        let dir = unwrap_single_dir(path);
        if req.in_place {
            Ok((Plan::InPlace, Some(dir)))
        } else {
            Ok((Plan::CopyDir(dir), None))
        }
    } else if path.is_file() && is_zip(&path) {
        Ok((Plan::ExtractZip(path), None))
    } else {
        Err(anyhow!("Путь не найден или это не папка/архив .zip: {}", path.display()))
    }
}

fn skip_top(rel_first: &str) -> bool {
    SKIP_TOP.iter().any(|s| s.eq_ignore_ascii_case(rel_first))
}

fn copy_tree(src: &Path, dst: &Path, top: bool, count: &mut u64, p: &Progress) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let name = e.file_name();
        if top && skip_top(&name.to_string_lossy()) {
            continue;
        }
        let ty = e.file_type()?;
        let to = dst.join(&name);
        if ty.is_dir() {
            copy_tree(&e.path(), &to, false, count, p)?;
        } else if ty.is_file() {
            std::fs::copy(e.path(), &to)
                .with_context(|| format!("Не удалось скопировать {}", e.path().display()))?;
            *count += 1;
            if *count % 200 == 0 {
                p.status(format!("Копирую файлы: {count}"));
            }
        }
    }
    Ok(())
}

fn extract_zip(zip_path: &Path, dst: &Path, p: &Progress) -> Result<()> {
    let f = File::open(zip_path)?;
    let mut archive = ZipArchive::new(BufReader::new(f))?;
    let raw: Vec<String> = archive.file_names().map(|n| n.replace('\\', "/")).collect();
    let prefix = common_prefix(&raw);
    let total = archive.len();
    for i in 0..total {
        let mut entry = archive.by_index(i)?;
        // enclosed_name() rejects absolute paths and "..": no writing outside `dst`.
        let Some(name) = entry.enclosed_name() else { continue };
        let name = name.to_string_lossy().replace('\\', "/");
        let Some(rel) = name.strip_prefix(prefix.as_str()) else { continue };
        if rel.is_empty() || skip_top(rel.split('/').next().unwrap_or("")) {
            continue;
        }
        let out = dst.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut f = File::create(&out).with_context(|| format!("Не удалось создать {}", out.display()))?;
            std::io::copy(&mut entry, &mut f)?;
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
            }
        }
        if i % 200 == 0 {
            p.status(format!("Распаковываю: {} из {total}", i + 1));
        }
    }
    Ok(())
}

/// Put the server files into `dir` according to the plan.
pub async fn materialize(plan: Plan, dir: PathBuf, p: Progress) -> Result<()> {
    match plan {
        Plan::InPlace => Ok(()),
        Plan::CopyDir(src) => {
            p.msg(format!("Копирую сервер из {}…", src.display()));
            tokio::task::spawn_blocking(move || {
                let mut count = 0;
                copy_tree(&src, &dir, true, &mut count, &p)?;
                p.msg(format!("Скопировано файлов: {count}"));
                Ok(())
            })
            .await?
        }
        Plan::ExtractZip(zip) => {
            p.msg(format!("Распаковываю {}…", zip.display()));
            tokio::task::spawn_blocking(move || {
                extract_zip(&zip, &dir, &p)?;
                p.msg("Архив распакован");
                Ok(())
            })
            .await?
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name("Craft to Exile 2 SERVER-2.1.4"), "Craft to Exile 2-2.1.4");
        assert_eq!(clean_name("Immersive-Create-Era-26.3"), "Immersive-Create-Era-26.3");
        assert_eq!(clean_name("ATM9 Server Pack"), "ATM9 Pack");
        assert_eq!(clean_name("ServerFiles-1.2"), "ServerFiles-1.2");
    }

    #[test]
    fn neo_mc() {
        assert_eq!(mc_from_neoforge("21.1.77").as_deref(), Some("1.21.1"));
        assert_eq!(mc_from_neoforge("21.0.5-beta").as_deref(), Some("1.21"));
        assert_eq!(mc_from_neoforge("26.1.0.3").as_deref(), Some("26.1"));
    }

    #[test]
    fn xmx() {
        assert_eq!(parse_xmx("-Xmx8192m"), Some(8192));
        assert_eq!(parse_xmx("-Xmx6G"), Some(6144));
    }

    #[test]
    fn script() {
        let mut d = Detected::default();
        scan_script(
            &mut d,
            "java @user_jvm_args.txt @libraries/net/minecraftforge/forge/1.20.1-47.4.23/win_args.txt nogui %*",
            "run.bat",
        );
        assert_eq!(d.mc.as_deref(), Some("1.20.1"));
        assert_eq!(d.loader, Some(LoaderKind::Forge));
        assert_eq!(d.loader_version.as_deref(), Some("47.4.23"));
        let mut d = Detected::default();
        parse_fabric_launcher_name(&mut d, "fabric-server-mc.26.3-loader.0.20.1-launcher.1.1.2.jar", "x");
        assert_eq!(d.mc.as_deref(), Some("26.3"));
        assert_eq!(d.loader_version.as_deref(), Some("0.20.1"));
    }

    /// `MCSRV_IMPORT="path1;path2" cargo test real_import -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_import() {
        let Ok(paths) = std::env::var("MCSRV_IMPORT") else { return };
        for p in paths.split(';') {
            let a = analyze(Path::new(p)).unwrap();
            println!(
                "{p}\n  name={} kind={} mc={:?} loader={:?} {:?} mods={} world={} ready={} mem={:?}/{}\n  notes={:?}\n  warnings={:?}\n  jvm={:?}",
                a.name, a.kind, a.mc_version, a.loader, a.loader_version, a.mod_count, a.has_world,
                a.ready, a.pack_memory, a.suggested_memory, a.notes, a.warnings, a.pack_jvm_args
            );
        }
    }
}
