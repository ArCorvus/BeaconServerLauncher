//! Mods from Modrinth and CurseForge: search, compatible versions, installing a mod
//! with its required dependencies (like Prism's mod downloader).
//!
//! Compatibility is checked at three levels:
//! 1. a search hit is shown only if it has a file for the server's Minecraft version and loader
//!    (the sites' own search filters work per project, not per file, so every hit is verified);
//! 2. only such files are offered in the version list;
//! 3. after download the file's own requirement on the loader version (fabric.mod.json,
//!    mods.toml) is checked against the server's loader; an automatic pick then falls back
//!    to an older file.
//!
//! What was installed from where is kept in `mods-index.json` next to mcsrv.json,
//! so the browser can show "installed" and dependencies are not downloaded twice.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::{loaders::LoaderKind, modmeta, util};

const MODRINTH: &str = "https://api.modrinth.com/v2";
const CURSEFORGE: &str = "https://api.curseforge.com/v1";
/// CurseForge ids: the game and the "Mods" class.
const CF_MINECRAFT: u32 = 432;
const CF_MODS_CLASS: u32 = 6;
pub const PAGE_SIZE: u32 = 20;
/// Search pages fetched in a row when none of their hits fit the server.
const MAX_EMPTY_PAGES: u32 = 3;
/// Versions listed per mod in the version picker.
const MAX_VERSIONS: usize = 50;
/// Files tried by an automatic pick when newer ones need a newer loader.
const MAX_TRIES: usize = 4;
/// Safety limit for dependency chains.
const MAX_MODS_PER_INSTALL: usize = 40;
pub const INDEX_FILE: &str = "mods-index.json";

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Modrinth,
    Curseforge,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Modrinth => "modrinth",
            Source::Curseforge => "curseforge",
        }
    }
}

/// Identifies a project of a source: "modrinth:AANobbMI", "curseforge:238222".
pub fn key(source: Source, project: &str) -> String {
    format!("{}:{project}", source.name())
}

/// What the server runs: mods must fit all of it.
#[derive(Clone, Debug)]
pub struct Target {
    pub mc: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
}

fn modrinth_loaders(loader: LoaderKind) -> Result<&'static [&'static str]> {
    Ok(match loader {
        LoaderKind::Fabric => &["fabric"],
        // Quilt runs most Fabric mods.
        LoaderKind::Quilt => &["quilt", "fabric"],
        LoaderKind::Forge => &["forge"],
        LoaderKind::Neoforge => &["neoforge"],
        LoaderKind::Vanilla => bail!(t!("modsrc.vanilla")),
    })
}

fn cf_loader(loader: LoaderKind) -> Result<u32> {
    Ok(match loader {
        LoaderKind::Forge => 1,
        // CurseForge tags most Quilt-compatible mods as Fabric.
        LoaderKind::Fabric | LoaderKind::Quilt => 4,
        LoaderKind::Neoforge => 6,
        LoaderKind::Vanilla => bail!(t!("modsrc.vanilla")),
    })
}

// ---------- index of installed mods ----------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct IndexEntry {
    /// File name in mods/ (without ".disabled").
    pub file: String,
    pub source: Source,
    pub project: String,
    pub version: String,
    pub title: String,
}

pub fn read_index(root: &Path) -> Vec<IndexEntry> {
    std::fs::read_to_string(root.join(INDEX_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_index(root: &Path, index: &[IndexEntry]) -> Result<()> {
    std::fs::write(root.join(INDEX_FILE), serde_json::to_string_pretty(index)?)?;
    Ok(())
}

/// A mod file is present, enabled or disabled.
fn mod_present(mods: &Path, file: &str) -> bool {
    mods.join(file).is_file() || mods.join(format!("{file}.disabled")).is_file()
}

/// Keys of the projects present in mods/: from our index, and (for files that came from
/// elsewhere, e.g. a Prism instance) looked up on Modrinth by file hash.
pub async fn installed(http: &reqwest::Client, root: &Path, mods: &Path) -> HashSet<String> {
    let mut keys: HashSet<String> = read_index(root)
        .into_iter()
        .filter(|e| mod_present(mods, &e.file))
        .map(|e| key(e.source, &e.project))
        .collect();
    let dir = mods.to_path_buf();
    let hashes = tokio::task::spawn_blocking(move || {
        std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_lowercase();
                        n.ends_with(".jar") || n.ends_with(".jar.disabled")
                    })
                    .filter_map(|e| util::sha1_file(&e.path()).ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    if !hashes.is_empty() {
        let body = serde_json::json!({ "hashes": hashes, "algorithm": "sha1" });
        if let Ok(resp) = http.post(format!("{MODRINTH}/version_files")).json(&body).send().await {
            if let Ok(v) = resp.json::<Value>().await {
                for ver in v.as_object().into_iter().flat_map(|o| o.values()) {
                    if let Some(p) = ver["project_id"].as_str() {
                        keys.insert(key(Source::Modrinth, p));
                    }
                }
            }
        }
    }
    keys
}

// ---------- requests ----------

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

async fn cf_get(http: &reqwest::Client, api_key: &str, url: &str, query: &[(&str, String)]) -> Result<Value> {
    let resp = http
        .get(url)
        .query(query)
        .header("x-api-key", api_key)
        .header("Accept", "application/json")
        .send()
        .await
        .with_context(|| t!("net.noConnection", url = "api.curseforge.com"))?;
    match resp.status().as_u16() {
        200..=299 => Ok(resp.json().await?),
        401 | 403 => bail!(t!("modsrc.cfKeyRejected")),
        code => bail!(t!("net.httpError", url = url, status = code)),
    }
}

async fn modrinth_get(http: &reqwest::Client, url: &str, query: &[(&str, String)]) -> Result<Value> {
    let resp = http
        .get(url)
        .query(query)
        .send()
        .await
        .with_context(|| t!("net.noConnection", url = "api.modrinth.com"))?;
    if !resp.status().is_success() {
        bail!(t!("net.httpError", url = url, status = resp.status()));
    }
    Ok(resp.json().await?)
}

fn cf_key(api_key: Option<&str>) -> Result<&str> {
    api_key.map(str::trim).filter(|k| !k.is_empty()).ok_or_else(|| anyhow!(t!("modsrc.cfNoKey")))
}

// ---------- projects and their compatible files ----------

struct ProjectInfo {
    title: String,
    page_url: Option<String>,
    /// Modrinth says the mod does nothing on a server.
    client_only: bool,
}

/// A file of a project that fits the server's Minecraft version and loader.
#[derive(Debug, Clone)]
struct Release {
    /// Version id (Modrinth) or file id (CurseForge).
    id: String,
    name: String,
    /// release | beta | alpha
    kind: String,
    /// ISO 8601
    date: String,
    file: String,
    url: Option<String>,
    sha1: Option<String>,
    /// Projects this file needs.
    requires: Vec<String>,
}

/// A file name from an API must stay inside mods/ and be a jar.
fn safe_file_name(name: &str) -> Option<String> {
    let ok = !name.is_empty()
        && !name.contains(['/', '\\', ':'])
        && !name.contains("..")
        && name.to_lowercase().ends_with(".jar");
    ok.then(|| name.to_string())
}

async fn project_info(http: &reqwest::Client, source: Source, api_key: Option<&str>, id: &str) -> Result<ProjectInfo> {
    match source {
        Source::Modrinth => {
            let p = modrinth_get(http, &format!("{MODRINTH}/project/{id}"), &[]).await?;
            Ok(ProjectInfo {
                title: s(&p["title"]),
                page_url: p["slug"].as_str().map(|slug| format!("https://modrinth.com/mod/{slug}")),
                client_only: p["server_side"].as_str() == Some("unsupported"),
            })
        }
        Source::Curseforge => {
            let p = cf_get(http, cf_key(api_key)?, &format!("{CURSEFORGE}/mods/{id}"), &[]).await?;
            Ok(ProjectInfo {
                title: s(&p["data"]["name"]),
                page_url: p["data"]["links"]["websiteUrl"].as_str().map(str::to_string),
                client_only: false,
            })
        }
    }
}

/// Files of a project for the server's Minecraft version and loader, newest first.
async fn releases(
    http: &reqwest::Client,
    source: Source,
    api_key: Option<&str>,
    project: &str,
    target: &Target,
) -> Result<Vec<Release>> {
    let mut list: Vec<Release> = match source {
        Source::Modrinth => {
            let loaders = serde_json::json!(modrinth_loaders(target.loader)?);
            let versions = modrinth_get(
                http,
                &format!("{MODRINTH}/project/{project}/version"),
                &[("loaders", loaders.to_string()), ("game_versions", serde_json::json!([target.mc]).to_string())],
            )
            .await?;
            versions
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    let files = v["files"].as_array()?;
                    let f = files.iter().find(|f| f["primary"].as_bool() == Some(true)).or_else(|| files.first())?;
                    Some(Release {
                        id: s(&v["id"]),
                        name: v["version_number"].as_str().or(v["name"].as_str()).unwrap_or_default().to_string(),
                        kind: v["version_type"].as_str().unwrap_or("release").to_string(),
                        date: s(&v["date_published"]),
                        file: safe_file_name(f["filename"].as_str()?)?,
                        url: f["url"].as_str().map(str::to_string),
                        sha1: f["hashes"]["sha1"].as_str().map(str::to_string),
                        requires: v["dependencies"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|d| d["dependency_type"].as_str() == Some("required"))
                            .filter_map(|d| d["project_id"].as_str().map(str::to_string))
                            .collect(),
                    })
                })
                .collect()
        }
        Source::Curseforge => {
            let files = cf_get(
                http,
                cf_key(api_key)?,
                &format!("{CURSEFORGE}/mods/{project}/files"),
                &[
                    ("gameVersion", target.mc.clone()),
                    ("modLoaderType", cf_loader(target.loader)?.to_string()),
                    ("pageSize", "50".into()),
                ],
            )
            .await?;
            files["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|f| f["isServerPack"].as_bool() != Some(true))
                .filter_map(|f| {
                    Some(Release {
                        id: f["id"].as_u64()?.to_string(),
                        name: s(&f["displayName"]),
                        kind: match f["releaseType"].as_u64() {
                            Some(2) => "beta",
                            Some(3) => "alpha",
                            _ => "release",
                        }
                        .to_string(),
                        date: s(&f["fileDate"]),
                        file: safe_file_name(f["fileName"].as_str()?)?,
                        // Empty when the author does not allow downloads from other apps.
                        url: f["downloadUrl"].as_str().filter(|u| !u.is_empty()).map(str::to_string),
                        sha1: f["hashes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|h| h["algo"].as_u64() == Some(1))
                            .and_then(|h| h["value"].as_str().map(str::to_string)),
                        requires: f["dependencies"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            // 3 = required dependency
                            .filter(|d| d["relationType"].as_u64() == Some(3))
                            .filter_map(|d| d["modId"].as_u64().map(|id| id.to_string()))
                            .collect(),
                    })
                })
                .collect()
        }
    };
    // ISO dates sort as strings; newest first.
    list.sort_by(|a, b| b.date.cmp(&a.date));
    Ok(list)
}

/// Files for an automatic pick: releases first (newest first), then betas and alphas.
fn auto_order(list: &[Release]) -> Vec<Release> {
    let (rel, other): (Vec<&Release>, Vec<&Release>) = list.iter().partition(|r| r.kind == "release");
    rel.into_iter().chain(other).take(MAX_TRIES).cloned().collect()
}

// ---------- search ----------

/// A version offered in the version picker.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ModVersion {
    pub id: String,
    pub name: String,
    /// release | beta | alpha
    pub kind: String,
    pub date: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ModHit {
    pub id: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
    pub page_url: Option<String>,
    /// Files for the server's Minecraft version and loader, newest first. Never empty.
    pub versions: Vec<ModVersion>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub hits: Vec<ModHit>,
    pub total: u64,
    /// Offset for the next page (hits without a suitable file are skipped).
    pub next_offset: u32,
}

/// One page of the site's own search (filtered per project, not yet per file).
async fn raw_search(
    http: &reqwest::Client,
    source: Source,
    api_key: Option<&str>,
    target: &Target,
    query: &str,
    offset: u32,
) -> Result<(Vec<ModHit>, u64)> {
    match source {
        Source::Modrinth => {
            let loaders: Vec<String> =
                modrinth_loaders(target.loader)?.iter().map(|l| format!("categories:{l}")).collect();
            // Client-only mods (server_side = unsupported) are useless on a server.
            let facets = serde_json::json!([
                ["project_type:mod"],
                [format!("versions:{}", target.mc)],
                loaders,
                ["server_side:required", "server_side:optional"],
            ]);
            let index = if query.trim().is_empty() { "downloads" } else { "relevance" };
            let v = modrinth_get(
                http,
                &format!("{MODRINTH}/search"),
                &[
                    ("query", query.trim().to_string()),
                    ("facets", facets.to_string()),
                    ("index", index.into()),
                    ("limit", PAGE_SIZE.to_string()),
                    ("offset", offset.to_string()),
                ],
            )
            .await?;
            let hits = v["hits"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|h| ModHit {
                    id: s(&h["project_id"]),
                    title: s(&h["title"]),
                    description: s(&h["description"]),
                    author: s(&h["author"]),
                    downloads: h["downloads"].as_u64().unwrap_or(0),
                    icon_url: h["icon_url"].as_str().filter(|u| !u.is_empty()).map(str::to_string),
                    page_url: h["slug"].as_str().map(|slug| format!("https://modrinth.com/mod/{slug}")),
                    versions: Vec::new(),
                })
                .collect();
            Ok((hits, v["total_hits"].as_u64().unwrap_or(0)))
        }
        Source::Curseforge => {
            let v = cf_get(
                http,
                cf_key(api_key)?,
                &format!("{CURSEFORGE}/mods/search"),
                &[
                    ("gameId", CF_MINECRAFT.to_string()),
                    ("classId", CF_MODS_CLASS.to_string()),
                    ("searchFilter", query.trim().to_string()),
                    ("gameVersion", target.mc.clone()),
                    ("modLoaderType", cf_loader(target.loader)?.to_string()),
                    // 2 = popularity
                    ("sortField", "2".into()),
                    ("sortOrder", "desc".into()),
                    ("index", offset.to_string()),
                    ("pageSize", PAGE_SIZE.to_string()),
                ],
            )
            .await?;
            let hits = v["data"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|h| ModHit {
                    id: h["id"].as_u64().unwrap_or(0).to_string(),
                    title: s(&h["name"]),
                    description: s(&h["summary"]),
                    author: s(&h["authors"][0]["name"]),
                    downloads: h["downloadCount"].as_f64().unwrap_or(0.0) as u64,
                    icon_url: h["logo"]["thumbnailUrl"].as_str().filter(|u| !u.is_empty()).map(str::to_string),
                    page_url: h["links"]["websiteUrl"].as_str().map(str::to_string),
                    versions: Vec::new(),
                })
                .collect();
            // CurseForge serves at most 10 000 results per query.
            Ok((hits, v["pagination"]["totalCount"].as_u64().unwrap_or(0).min(10_000)))
        }
    }
}

/// Search, keeping only mods that have a file for the server; each hit lists those files.
pub async fn search(
    http: &reqwest::Client,
    source: Source,
    api_key: Option<&str>,
    target: &Target,
    query: &str,
    offset: u32,
) -> Result<SearchPage> {
    let mut offset = offset;
    let mut out = Vec::new();
    let mut total = 0;
    for _ in 0..MAX_EMPTY_PAGES {
        let (raw, t) = raw_search(http, source, api_key, target, query, offset).await?;
        total = t;
        offset += raw.len() as u32;
        let fetched = raw.len();
        // The versions of all hits at once.
        let mut tasks = tokio::task::JoinSet::new();
        for (i, hit) in raw.iter().enumerate() {
            let (http, target, key, id) = (http.clone(), target.clone(), api_key.map(str::to_string), hit.id.clone());
            tasks.spawn(async move { (i, releases(&http, source, key.as_deref(), &id, &target).await) });
        }
        let mut versions: Vec<Option<Vec<Release>>> = vec![None; fetched];
        while let Some(done) = tasks.join_next().await {
            if let Ok((i, Ok(list))) = done {
                versions[i] = Some(list);
            }
        }
        for (mut hit, list) in raw.into_iter().zip(versions) {
            let Some(list) = list.filter(|l| !l.is_empty()) else { continue };
            hit.versions = list
                .iter()
                .take(MAX_VERSIONS)
                .map(|r| ModVersion { id: r.id.clone(), name: r.name.clone(), kind: r.kind.clone(), date: r.date.clone() })
                .collect();
            out.push(hit);
        }
        if !out.is_empty() || fetched < PAGE_SIZE as usize || u64::from(offset) >= total {
            break;
        }
    }
    Ok(SearchPage { hits: out, total, next_offset: offset })
}

// ---------- install ----------

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub title: String,
    pub file: String,
    pub version: String,
    pub dependency: bool,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FailedMod {
    pub title: String,
    pub error: String,
    /// Page to download the mod by hand.
    pub page_url: Option<String>,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub installed: Vec<InstalledMod>,
    pub failed: Vec<FailedMod>,
    /// Keys of all projects now present (for the "installed" marks).
    pub keys: Vec<String>,
}

/// One install at a time, so two clicks never write the index at once.
static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The file's own requirement on the loader version must be met by the server's loader.
fn check_loader(path: &Path, target: &Target, title: &str, rel: &Release) -> Result<()> {
    let Some(have) = target.loader_version.as_deref().filter(|v| !v.trim().is_empty()) else { return Ok(()) };
    let Some(need) = modmeta::loader_need(path) else { return Ok(()) };
    // Quilt has its own version numbers; a Forge mod on NeoForge is not checked either.
    let relevant = matches!(
        (need.loader.as_str(), target.loader),
        ("fabricloader", LoaderKind::Fabric) | ("forge", LoaderKind::Forge) | ("neoforge", LoaderKind::Neoforge)
    );
    if relevant && modmeta::need_met(&need, have) == Some(false) {
        bail!(t!(
            "modsrc.needsLoader",
            name = format!("{title} {}", rel.name),
            loader = target.loader.title(),
            need = need.text,
            have = have
        ));
    }
    Ok(())
}

/// Download a file and check it (hash, loader version); a bad file is removed again.
async fn fetch(http: &reqwest::Client, title: &str, rel: &Release, target: &Target, mods: &Path) -> Result<()> {
    let url = rel.url.as_deref().ok_or_else(|| anyhow!(t!("modsrc.cfBlocked", name = title)))?;
    let dest = mods.join(&rel.file);
    util::download(http, url, &dest, None, title).await?;
    let checked = (|| {
        if let Some(want) = &rel.sha1 {
            if !util::sha1_file(&dest)?.eq_ignore_ascii_case(want) {
                bail!(t!("modsrc.badHash", name = title));
            }
        }
        check_loader(&dest, target, title, rel)
    })();
    if checked.is_err() {
        let _ = std::fs::remove_file(&dest);
    }
    checked
}

/// Install a project and the projects it requires into `mods`.
/// `version`: the file chosen by the user; None picks the newest file that fits.
/// `present` holds the keys already installed; those projects are skipped.
#[allow(clippy::too_many_arguments)]
pub async fn install(
    http: &reqwest::Client,
    source: Source,
    api_key: Option<&str>,
    target: &Target,
    project: &str,
    version: Option<&str>,
    root: &Path,
    mods: &Path,
    mut present: HashSet<String>,
) -> Result<InstallResult> {
    let _guard = INSTALL_LOCK.lock().await;
    std::fs::create_dir_all(mods)?;
    let mut index = read_index(root);
    let mut result = InstallResult::default();
    let mut queue: VecDeque<(String, bool, Option<String>)> =
        VecDeque::from([(project.to_string(), false, version.map(str::to_string))]);
    let mut seen: HashSet<String> = HashSet::new();

    while let Some((id, dependency, wanted)) = queue.pop_front() {
        let k = key(source, &id);
        // Already there (also the mod itself: a second copy of a mod would crash the server).
        if !seen.insert(k.clone()) || present.contains(&k) {
            continue;
        }
        if seen.len() > MAX_MODS_PER_INSTALL {
            break;
        }
        match install_one(http, source, api_key, target, &id, wanted.as_deref(), dependency, mods).await {
            Ok(None) => {}
            Ok(Some((info, rel))) => {
                index.retain(|e| !(e.source == source && e.project == id) && e.file != rel.file);
                index.push(IndexEntry {
                    file: rel.file.clone(),
                    source,
                    project: id.clone(),
                    version: rel.id.clone(),
                    title: info.title.clone(),
                });
                present.insert(k);
                result.installed.push(InstalledMod { title: info.title, file: rel.file, version: rel.name, dependency });
                for dep in rel.requires {
                    queue.push_back((dep, true, None));
                }
            }
            Err((e, _)) if !dependency => {
                write_index(root, &index)?;
                return Err(e);
            }
            Err((e, info)) => result.failed.push(FailedMod {
                title: info.as_ref().map(|i| i.title.clone()).unwrap_or(id),
                error: e.to_string(),
                page_url: info.and_then(|i| i.page_url),
            }),
        }
    }
    write_index(root, &index)?;
    result.keys = present.into_iter().collect();
    Ok(result)
}

/// Pick and download one project's file. Ok(None): skipped (a client-only library).
#[allow(clippy::too_many_arguments)]
async fn install_one(
    http: &reqwest::Client,
    source: Source,
    api_key: Option<&str>,
    target: &Target,
    id: &str,
    wanted: Option<&str>,
    dependency: bool,
    mods: &Path,
) -> std::result::Result<Option<(ProjectInfo, Release)>, (anyhow::Error, Option<ProjectInfo>)> {
    let info = project_info(http, source, api_key, id).await.map_err(|e| (e, None))?;
    // A client-only library is not needed on the server.
    if dependency && info.client_only {
        return Ok(None);
    }
    let list = match releases(http, source, api_key, id, target).await {
        Ok(l) => l,
        Err(e) => return Err((e, Some(info))),
    };
    let no_file = || {
        anyhow!(t!("modsrc.noCompatible", name = info.title, mc = target.mc, loader = target.loader.title()))
    };
    let candidates = match wanted {
        Some(v) => match list.iter().find(|r| r.id == v) {
            Some(r) => vec![r.clone()],
            None => return Err((anyhow!(t!("modsrc.versionUnfit", name = info.title)), Some(info))),
        },
        None => auto_order(&list),
    };
    if candidates.is_empty() {
        let e = no_file();
        return Err((e, Some(info)));
    }
    let mut last_error = None;
    for rel in candidates {
        if mod_present(mods, &rel.file) {
            return Ok(Some((info, rel)));
        }
        match fetch(http, &info.title, &rel, target, mods).await {
            Ok(()) => return Ok(Some((info, rel))),
            Err(e) => last_error = Some(e),
        }
    }
    Err((last_error.unwrap_or_else(no_file), Some(info)))
}

/// Forget index entries of mod files that are gone (deleted by hand or in the launcher).
pub fn prune_index(root: &Path, mods: &Path) {
    let index = read_index(root);
    let kept: Vec<IndexEntry> = index.iter().filter(|e| mod_present(mods, &e.file)).cloned().collect();
    if kept.len() != index.len() {
        let _ = write_index(root, &kept);
    }
}

/// Folder of a server's mods.
pub fn mods_dir(server_dir: &Path) -> PathBuf {
    server_dir.join("mods")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert!(safe_file_name("sodium-0.5.jar").is_some());
        assert!(safe_file_name("../evil.jar").is_none());
        assert!(safe_file_name("a/b.jar").is_none());
        assert!(safe_file_name("C:x.jar").is_none());
        assert!(safe_file_name("readme.txt").is_none());
    }

    #[test]
    fn releases_before_betas() {
        let r = |id: &str, kind: &str| Release {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
            date: String::new(),
            file: format!("{id}.jar"),
            url: None,
            sha1: None,
            requires: vec![],
        };
        let order = auto_order(&[r("b2", "beta"), r("r2", "release"), r("a1", "alpha"), r("r1", "release")]);
        let ids: Vec<&str> = order.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["r2", "r1", "b2", "a1"]);
    }

    #[test]
    fn index_roundtrip() {
        let dir = std::env::temp_dir().join(format!("mcsrv-index-{}", std::process::id()));
        let mods = dir.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("a.jar"), b"x").unwrap();
        let entry = |file: &str| IndexEntry {
            file: file.into(),
            source: Source::Modrinth,
            project: file.into(),
            version: "1".into(),
            title: file.into(),
        };
        write_index(&dir, &[entry("a.jar"), entry("gone.jar")]).unwrap();
        prune_index(&dir, &mods);
        let left = read_index(&dir);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].file, "a.jar");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Talks to Modrinth: `cargo test modrinth_live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn modrinth_live() {
        let http = reqwest::Client::builder().user_agent("BeaconServerLauncher-test").build().unwrap();
        let target = Target { mc: "1.20.1".into(), loader: LoaderKind::Forge, loader_version: Some("47.1.0".into()) };
        let page = search(&http, Source::Modrinth, None, &target, "", 0).await.unwrap();
        println!("total {} next {} shown {}", page.total, page.next_offset, page.hits.len());
        for h in page.hits.iter().take(5) {
            let v = &h.versions[0];
            println!("  {} ({}): {} versions, newest {} [{}] {}", h.title, h.id, h.versions.len(), v.name, v.kind, v.date);
        }
        assert!(page.hits.iter().all(|h| !h.versions.is_empty()));

        // Origins needs Fabric API; with an old Fabric Loader newer files are refused.
        let dir = std::env::temp_dir().join(format!("mcsrv-modinstall-{}", std::process::id()));
        let mods = dir.join("mods");
        let fabric = Target { mc: "1.20.1".into(), loader: LoaderKind::Fabric, loader_version: Some("0.16.10".into()) };
        let r = install(&http, Source::Modrinth, None, &fabric, "origins", None, &dir, &mods, HashSet::new()).await.unwrap();
        println!("  installed {:?}\n  failed {:?}", r.installed, r.failed);
        assert!(r.installed.iter().any(|m| m.dependency));
        assert_eq!(read_index(&dir).len(), r.installed.len());
        let old = Target { loader_version: Some("0.12.0".into()), ..fabric };
        let e = install(&http, Source::Modrinth, None, &old, "lithium", None, &dir, &mods, HashSet::new()).await;
        println!("  old loader: {:?}", e.as_ref().map(|r| &r.installed).map_err(|e| e.to_string()));
        assert!(e.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
