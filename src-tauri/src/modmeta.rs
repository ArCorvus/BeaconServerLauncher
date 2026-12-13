//! Reading mod metadata from a .jar: name, version and "client only" hints.

use std::io::{Read, Seek};
use std::path::Path;
use zip::ZipArchive;

#[derive(Default, Clone, Debug)]
pub struct ModMeta {
    pub id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    /// Why the mod looks client-only.
    pub client_hint: Option<String>,
    /// The hint is reliable (declared by the author) rather than a guess.
    pub client_certain: bool,
}

fn entry<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Option<String> {
    let mut e = zip.by_name(name).ok()?;
    let mut buf = Vec::new();
    e.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).to_string())
}

fn str_of(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(str::to_string).filter(|s| !s.is_empty())
}

fn toml_str(v: Option<&toml::Value>) -> Option<String> {
    v.and_then(|x| x.as_str()).map(str::to_string).filter(|s| !s.is_empty())
}

/// Value of `key="..."` via plain line scanning (when the TOML does not parse).
fn scan_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
        let v = rest.trim_matches(|c| c == '"' || c == '\'');
        let v = v.split(['"', '\'']).next().unwrap_or(v).trim();
        (!v.is_empty()).then(|| v.to_string())
    })
}

pub fn read(path: &Path) -> ModMeta {
    let mut meta = ModMeta::default();
    let Ok(f) = std::fs::File::open(path) else { return meta };
    let Ok(mut zip) = ZipArchive::new(std::io::BufReader::new(f)) else { return meta };

    if let Some(text) = entry(&mut zip, "fabric.mod.json") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            meta.id = str_of(&v["id"]);
            meta.name = str_of(&v["name"]);
            meta.version = str_of(&v["version"]);
            if v["environment"].as_str() == Some("client") {
                meta.client_hint = Some("fabric.mod.json: environment = client".into());
                meta.client_certain = true;
            }
        }
    } else if let Some(text) = entry(&mut zip, "quilt.mod.json") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            let q = &v["quilt_loader"];
            meta.id = str_of(&q["id"]);
            meta.name = str_of(&q["metadata"]["name"]);
            meta.version = str_of(&q["version"]);
            if v["minecraft"]["environment"].as_str() == Some("client") {
                meta.client_hint = Some("quilt.mod.json: environment = client".into());
                meta.client_certain = true;
            }
        }
    } else if let Some(text) = entry(&mut zip, "META-INF/neoforge.mods.toml")
        .or_else(|| entry(&mut zip, "META-INF/mods.toml"))
    {
        let display_test;
        let mut client_only = false;
        match toml::from_str::<toml::Value>(&text) {
            Ok(v) => {
                let m = v.get("mods").and_then(|m| m.as_array()).and_then(|a| a.first());
                meta.id = toml_str(m.and_then(|m| m.get("modId")));
                meta.name = toml_str(m.and_then(|m| m.get("displayName")));
                meta.version = toml_str(m.and_then(|m| m.get("version")));
                display_test = toml_str(m.and_then(|m| m.get("displayTest")))
                    .or_else(|| toml_str(v.get("displayTest")));
                client_only = v.get("clientSideOnly").and_then(|x| x.as_bool()).unwrap_or(false);
            }
            Err(_) => {
                meta.id = scan_value(&text, "modId");
                meta.name = scan_value(&text, "displayName");
                display_test = scan_value(&text, "displayTest");
            }
        }
        if client_only {
            meta.client_hint = Some("mods.toml: clientSideOnly = true".into());
            meta.client_certain = true;
        } else if display_test.as_deref() == Some("IGNORE_ALL_VERSION") {
            meta.client_hint = Some("mods.toml: displayTest = IGNORE_ALL_VERSION".into());
        }
        if meta.version.as_deref().map_or(true, |v| v.contains("${")) {
            meta.version = entry(&mut zip, "META-INF/MANIFEST.MF").and_then(|mf| {
                mf.lines()
                    .find_map(|l| l.strip_prefix("Implementation-Version:"))
                    .map(|v| v.trim().to_string())
            });
        }
    } else if let Some(text) = entry(&mut zip, "mcmod.info") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            let first = if v.is_array() { &v[0] } else { &v["modList"][0] };
            meta.id = str_of(&first["modid"]);
            meta.name = str_of(&first["name"]);
            meta.version = str_of(&first["version"]);
        }
    }
    meta
}

/// Known client-only mods (fallback when there is no other data).
pub const KNOWN_CLIENT_MODS: &[&str] = &[
    "oculus", "iris", "sodium", "embeddium", "rubidium", "magnesium", "optifine",
    "xaerominimap", "xaeroworldmap", "entityculling", "entity_model_features",
    "entity_texture_features", "notenoughanimations", "betterf3", "fpsreducer",
    "legendarytooltips", "toastcontrol", "chat_heads", "skinlayers3d", "dynamiclights",
    "lambdynlights", "fancymenu", "drippyloadingscreen", "mousetweaks",
    "controlling", "searchables", "immediatelyfast", "moreculling", "particlerain",
    "presencefootsteps", "ambientsounds", "ding", "visuality", "rrls", "cullleaves",
    "betterthirdperson", "shoulder_surfing", "itemphysiclite", "blur", "zoomify",
    "okzoomer", "smoothboot", "loadingbackgrounds", "customskinloader", "physicsmod",
    "effective", "falling_leaves", "torohealth", "enhancedvisuals", "betterclouds",
    "continuity", "indium", "sodiumextra", "reeses_sodium_options", "modmenu",
    "embeddiumplus", "screenshot_viewer", "clickadv",
];
