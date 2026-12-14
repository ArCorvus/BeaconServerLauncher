//! Mods from Modrinth and CurseForge: search, picking a compatible file, installing it
//! with its required dependencies (like Prism's mod downloader).
//!
//! What was installed from where is kept in `mods-index.json` next to mcsrv.json,
//! so the browser can show "installed" and dependencies are not downloaded twice.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::{loaders::LoaderKind, util};

const MODRINTH: &str = "https://api.modrinth.com/v2";
const CURSEFORGE: &str = "https://api.curseforge.com/v1";
/// CurseForge ids: the game and the "Mods" class.
const CF_MINECRAFT: u32 = 432;
const CF_MODS_CLASS: u32 = 6;
pub const PAGE_SIZE: u32 = 20;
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

/// The Minecraft version and loader the server runs.
pub struct Target<'a> {
    pub mc: &'a str,
    pub loader: LoaderKind,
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

// ---------- search ----------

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
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub hits: Vec<ModHit>,
    pub total: u64,
}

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

pub async fn search(
    http: &reqwest::Client,
    source: Source,
    api_key: Option<&str>,
    target: &Target<'_>,
    query: &str,
    offset: u32,
) -> Result<SearchPage> {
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
                })
                .collect();
            Ok(SearchPage { hits, total: v["total_hits"].as_u64().unwrap_or(0) })
        }
        Source::Curseforge => {
            let api_key = cf_key(api_key)?;
            let v = cf_get(
                http,
                api_key,
                &format!("{CURSEFORGE}/mods/search"),
                &[
                    ("gameId", CF_MINECRAFT.to_string()),
                    ("classId", CF_MODS_CLASS.to_string()),
                    ("searchFilter", query.trim().to_string()),
                    ("gameVersion", target.mc.to_string()),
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
                })
                .collect();
            // CurseForge serves at most 10 000 results per query.
            let total = v["pagination"]["totalCount"].as_u64().unwrap_or(0).min(10_000);
            Ok(SearchPage { hits, total })
        }
    }
}

// ---------- picking a file ----------

/// A downloadable file of a project, compatible with the server.
#[derive(Debug, Clone)]
struct Release {
    title: String,
    page_url: Option<String>,
    version: String,
    file: String,
    url: Option<String>,
    sha1: Option<String>,
    /// Projects this file needs.
    requires: Vec<String>,
}

/// Prefer the newest release; betas and alphas only if there is nothing else.
fn pick_newest<'a>(files: &'a [Value], is_release: impl Fn(&Value) -> bool) -> Option<&'a Value> {
    files.iter().find(|f| is_release(f)).or_else(|| files.first())
}

/// A file name from an API must stay inside mods/ and be a jar.
fn safe_file_name(name: &str) -> Result<String> {
    let ok = !name.is_empty()
        && !name.contains(['/', '\\', ':'])
        && !name.contains("..")
        && name.to_lowercase().ends_with(".jar");
    if ok { Ok(name.to_string()) } else { bail!(t!("mods.badFileName")) }
}

async fn modrinth_release(http: &reqwest::Client, project: &str, target: &Target<'_>) -> Result<(Release, bool)> {
    let p = modrinth_get(http, &format!("{MODRINTH}/project/{project}"), &[]).await?;
    let title = s(&p["title"]);
    let client_only = p["server_side"].as_str() == Some("unsupported");
    let loaders = serde_json::json!(modrinth_loaders(target.loader)?);
    let versions = modrinth_get(
        http,
        &format!("{MODRINTH}/project/{project}/version"),
        &[("loaders", loaders.to_string()), ("game_versions", serde_json::json!([target.mc]).to_string())],
    )
    .await?;
    let list = versions.as_array().cloned().unwrap_or_default();
    let v = pick_newest(&list, |v| v["version_type"].as_str() == Some("release"))
        .ok_or_else(|| anyhow!(t!("modsrc.noCompatible", name = title, mc = target.mc, loader = target.loader.title())))?;
    let files = v["files"].as_array().cloned().unwrap_or_default();
    let f = files
        .iter()
        .find(|f| f["primary"].as_bool() == Some(true))
        .or_else(|| files.first())
        .ok_or_else(|| anyhow!(t!("modsrc.noCompatible", name = title, mc = target.mc, loader = target.loader.title())))?;
    let requires = v["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["dependency_type"].as_str() == Some("required"))
        .filter_map(|d| d["project_id"].as_str().map(str::to_string))
        .collect();
    Ok((
        Release {
            page_url: p["slug"].as_str().map(|slug| format!("https://modrinth.com/mod/{slug}")),
            title,
            version: s(&v["id"]),
            file: safe_file_name(f["filename"].as_str().unwrap_or_default())?,
            url: f["url"].as_str().map(str::to_string),
            sha1: f["hashes"]["sha1"].as_str().map(str::to_string),
            requires,
        },
        client_only,
    ))
}

async fn cf_release(http: &reqwest::Client, api_key: &str, project: &str, target: &Target<'_>) -> Result<Release> {
    let p = cf_get(http, api_key, &format!("{CURSEFORGE}/mods/{project}"), &[]).await?;
    let title = s(&p["data"]["name"]);
    let files = cf_get(
        http,
        api_key,
        &format!("{CURSEFORGE}/mods/{project}/files"),
        &[
            ("gameVersion", target.mc.to_string()),
            ("modLoaderType", cf_loader(target.loader)?.to_string()),
            ("pageSize", "50".into()),
        ],
    )
    .await?;
    let mut list: Vec<Value> = files["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["isServerPack"].as_bool() != Some(true))
        .cloned()
        .collect();
    // ISO dates sort as strings; newest first.
    list.sort_by(|a, b| s(&b["fileDate"]).cmp(&s(&a["fileDate"])));
    let f = pick_newest(&list, |f| f["releaseType"].as_u64() == Some(1))
        .ok_or_else(|| anyhow!(t!("modsrc.noCompatible", name = title, mc = target.mc, loader = target.loader.title())))?;
    let requires = f["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        // 3 = required dependency
        .filter(|d| d["relationType"].as_u64() == Some(3))
        .filter_map(|d| d["modId"].as_u64().map(|id| id.to_string()))
        .collect();
    let sha1 = f["hashes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|h| h["algo"].as_u64() == Some(1))
        .and_then(|h| h["value"].as_str().map(str::to_string));
    Ok(Release {
        page_url: p["data"]["links"]["websiteUrl"].as_str().map(str::to_string),
        title,
        version: f["id"].as_u64().unwrap_or(0).to_string(),
        file: safe_file_name(f["fileName"].as_str().unwrap_or_default())?,
        // Empty when the author does not allow downloads from other apps.
        url: f["downloadUrl"].as_str().filter(|u| !u.is_empty()).map(str::to_string),
        sha1,
        requires,
    })
}

// ---------- install ----------

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub title: String,
    pub file: String,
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

async fn fetch(http: &reqwest::Client, rel: &Release, mods: &Path) -> Result<()> {
    let url = rel
        .url
        .as_deref()
        .ok_or_else(|| anyhow!(t!("modsrc.cfBlocked", name = rel.title)))?;
    let dest = mods.join(&rel.file);
    util::download(http, url, &dest, None, &rel.title).await?;
    if let Some(want) = &rel.sha1 {
        let got = util::sha1_file(&dest)?;
        if !got.eq_ignore_ascii_case(want) {
            let _ = std::fs::remove_file(&dest);
            bail!(t!("modsrc.badHash", name = rel.title));
        }
    }
    Ok(())
}

/// Install a project and the projects it requires into `mods`.
/// `present` holds the keys already installed; those projects are skipped.
pub async fn install(
    http: &reqwest::Client,
    source: Source,
    api_key: Option<&str>,
    target: &Target<'_>,
    project: &str,
    root: &Path,
    mods: &Path,
    mut present: HashSet<String>,
) -> Result<InstallResult> {
    let _guard = INSTALL_LOCK.lock().await;
    std::fs::create_dir_all(mods)?;
    let mut index = read_index(root);
    let mut result = InstallResult::default();
    let mut queue: VecDeque<(String, bool)> = VecDeque::from([(project.to_string(), false)]);
    let mut seen: HashSet<String> = HashSet::new();

    while let Some((id, dependency)) = queue.pop_front() {
        let k = key(source, &id);
        // Already there (also the mod itself: a second copy of a mod would crash the server).
        if !seen.insert(k.clone()) || present.contains(&k) {
            continue;
        }
        if seen.len() > MAX_MODS_PER_INSTALL {
            break;
        }
        let picked = match source {
            Source::Modrinth => modrinth_release(http, &id, target).await,
            Source::Curseforge => cf_release(http, cf_key(api_key)?, &id, target).await.map(|r| (r, false)),
        };
        let (rel, client_only) = match picked {
            Ok(r) => r,
            Err(e) if dependency => {
                result.failed.push(FailedMod { title: id.clone(), error: e.to_string(), page_url: None });
                continue;
            }
            Err(e) => return Err(e),
        };
        // A client-only library is not needed on the server.
        if dependency && client_only {
            continue;
        }
        if !mod_present(mods, &rel.file) {
            if let Err(e) = fetch(http, &rel, mods).await {
                if !dependency {
                    return Err(e);
                }
                result.failed.push(FailedMod { title: rel.title.clone(), error: e.to_string(), page_url: rel.page_url.clone() });
                continue;
            }
        }
        index.retain(|e| !(e.source == source && e.project == id) && e.file != rel.file);
        index.push(IndexEntry {
            file: rel.file.clone(),
            source,
            project: id.clone(),
            version: rel.version.clone(),
            title: rel.title.clone(),
        });
        present.insert(k);
        result.installed.push(InstalledMod { title: rel.title.clone(), file: rel.file.clone(), dependency });
        for dep in &rel.requires {
            queue.push_back((dep.clone(), true));
        }
    }
    write_index(root, &index)?;
    result.keys = present.into_iter().collect();
    Ok(result)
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
        assert!(safe_file_name("sodium-0.5.jar").is_ok());
        assert!(safe_file_name("../evil.jar").is_err());
        assert!(safe_file_name("a/b.jar").is_err());
        assert!(safe_file_name("C:x.jar").is_err());
        assert!(safe_file_name("readme.txt").is_err());
    }

    #[test]
    fn newest_release_first() {
        let files = vec![
            serde_json::json!({"v": "beta", "t": "beta"}),
            serde_json::json!({"v": "rel", "t": "release"}),
        ];
        assert_eq!(pick_newest(&files, |f| f["t"] == "release").unwrap()["v"], "rel");
        let only_beta = vec![serde_json::json!({"v": "beta", "t": "beta"})];
        assert_eq!(pick_newest(&only_beta, |f| f["t"] == "release").unwrap()["v"], "beta");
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
        let target = Target { mc: "1.20.1", loader: LoaderKind::Fabric };
        let page = search(&http, Source::Modrinth, None, &target, "lithium", 0).await.unwrap();
        println!("total {}", page.total);
        for h in page.hits.iter().take(5) {
            println!("  {} ({}) by {}: {}", h.title, h.id, h.author, h.downloads);
        }
        let first = &page.hits[0];
        let (rel, client_only) = modrinth_release(&http, &first.id, &target).await.unwrap();
        println!("  -> {} {} client_only={} requires={:?}", rel.file, rel.version, client_only, rel.requires);

        // A mod with a required dependency (Origins needs Fabric API), into a temp folder.
        let dir = std::env::temp_dir().join(format!("mcsrv-modinstall-{}", std::process::id()));
        let mods = dir.join("mods");
        let r = install(&http, Source::Modrinth, None, &target, "origins", &dir, &mods, HashSet::new()).await.unwrap();
        println!("  installed {:?}\n  failed {:?}", r.installed, r.failed);
        assert!(r.installed.iter().any(|m| m.dependency));
        assert_eq!(read_index(&dir).len(), r.installed.len());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
