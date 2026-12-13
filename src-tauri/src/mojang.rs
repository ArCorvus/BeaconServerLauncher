//! Minecraft version data from Mojang.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

use crate::{util, AppState};

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Deserialize, Clone)]
pub struct Manifest {
    pub versions: Vec<VersionRef>,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct VersionRef {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub release_time: String,
}

pub struct VersionInfo {
    pub server_url: Option<String>,
    pub java_major: u32,
}

pub async fn manifest(st: &AppState) -> Result<Manifest> {
    let mut cache = st.manifest.lock().await;
    if let Some(m) = cache.as_ref() {
        return Ok(m.clone());
    }
    let m: Manifest = util::get_json(&st.http, MANIFEST_URL).await?;
    *cache = Some(m.clone());
    Ok(m)
}

pub async fn version_info(st: &AppState, id: &str) -> Result<VersionInfo> {
    let m = manifest(st).await?;
    let v = m
        .versions
        .iter()
        .find(|v| v.id == id)
        .ok_or_else(|| anyhow!(t!("mojang.versionNotFound", id = id)))?;
    let json: serde_json::Value = util::get_json(&st.http, &v.url).await?;
    let server_url = json["downloads"]["server"]["url"].as_str().map(str::to_string);
    let java_major = json["javaVersion"]["majorVersion"].as_u64().unwrap_or(8) as u32;
    Ok(VersionInfo {
        server_url,
        java_major,
    })
}
