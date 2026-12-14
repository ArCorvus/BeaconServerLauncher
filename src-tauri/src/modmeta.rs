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

// ---------- loader version a mod needs ----------

/// The loader version a mod file declares it needs.
#[derive(Debug, Clone, PartialEq)]
pub struct LoaderNeed {
    /// "fabricloader", "forge" or "neoforge".
    pub loader: String,
    /// The requirement as the author wrote it (shown to the user).
    pub text: String,
    /// Fabric version predicates (`>=0.15`, `0.16.x`) rather than a Maven range (`[47,)`).
    fabric: bool,
}

/// Read the loader requirement of a mod: `depends.fabricloader` in fabric.mod.json,
/// or the `forge`/`neoforge` dependency in mods.toml.
pub fn loader_need(path: &Path) -> Option<LoaderNeed> {
    let f = std::fs::File::open(path).ok()?;
    let mut zip = ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    if let Some(text) = entry(&mut zip, "fabric.mod.json") {
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let dep = &v["depends"]["fabricloader"];
        let preds: Vec<String> = match dep {
            serde_json::Value::String(s) => vec![s.clone()],
            serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            _ => return None,
        };
        return (!preds.is_empty()).then(|| LoaderNeed { loader: "fabricloader".into(), text: preds.join(" || "), fabric: true });
    }
    let text = entry(&mut zip, "META-INF/neoforge.mods.toml").or_else(|| entry(&mut zip, "META-INF/mods.toml"))?;
    let v: toml::Value = toml::from_str(&text).ok()?;
    for deps in v.get("dependencies")?.as_table()?.values() {
        for d in deps.as_array().into_iter().flatten() {
            let id = d.get("modId").and_then(|x| x.as_str()).unwrap_or_default();
            if id != "forge" && id != "neoforge" {
                continue;
            }
            let optional = d.get("mandatory").and_then(|x| x.as_bool()) == Some(false)
                || d.get("type").and_then(|x| x.as_str()).is_some_and(|t| !t.eq_ignore_ascii_case("required"));
            let range = d.get("versionRange").and_then(|x| x.as_str()).unwrap_or_default();
            if optional || range.trim().is_empty() {
                continue;
            }
            return Some(LoaderNeed { loader: id.into(), text: range.trim().into(), fabric: false });
        }
    }
    None
}

/// Leading numeric parts of a version: "0.15.11+build" → [0, 15, 11], "21.0.0-beta" → [21, 0, 0].
fn nums(v: &str) -> Option<Vec<u64>> {
    let head: String = v.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let parts: Option<Vec<u64>> = head.split('.').filter(|p| !p.is_empty()).map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

/// Compare numeric parts, missing parts count as zero (0.15 == 0.15.0).
fn cmp_nums(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let n = a.len().max(b.len());
    (0..n)
        .map(|i| a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0)))
        .find(|o| o.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// One Fabric comparator such as `>=0.15.0`, `~0.14`, `0.16.x` or `*`. None: cannot tell.
fn fabric_comparator(c: &str, have: &[u64]) -> Option<bool> {
    use std::cmp::Ordering::*;
    let c = c.trim();
    if c.is_empty() || c == "*" {
        return Some(true);
    }
    let op = [">=", "<=", ">", "<", "=", "~", "^"].into_iter().find(|op| c.starts_with(op)).unwrap_or("");
    let v = c[op.len()..].trim();
    if v.contains(['x', 'X', '*']) {
        // Wildcards: only "same prefix" is meaningful.
        let prefix = nums(v.split(['x', 'X', '*']).next().unwrap_or_default())?;
        return matches!(op, "" | "=").then(|| have.len() >= prefix.len() && have[..prefix.len()] == prefix[..]);
    }
    let want = nums(v)?;
    let ord = cmp_nums(have, &want);
    Some(match op {
        ">=" => ord != Less,
        ">" => ord == Greater,
        "<=" => ord != Greater,
        "<" => ord == Less,
        "" | "=" => ord == Equal,
        // ~1.2.3: same major.minor; ^1.2.3: same major (^0.15: same minor), and not older.
        "~" => ord != Less && have.first() == want.first() && (want.len() < 2 || have.get(1) == want.get(1)),
        _ => {
            let same = if want[0] > 0 { have.first() == want.first() } else { have.get(..2) == want.get(..2) };
            ord != Less && same
        }
    })
}

/// Fabric predicate: comparators separated by spaces must all hold.
fn fabric_predicate(p: &str, have: &[u64]) -> Option<bool> {
    let results: Vec<Option<bool>> = p.split_whitespace().map(|c| fabric_comparator(c, have)).collect();
    if results.contains(&Some(false)) {
        Some(false)
    } else if results.contains(&None) {
        None
    } else {
        Some(true)
    }
}

/// Maven range such as `[47,)`, `[47.1,48)`, `[1.0]`, `(,2.0],[3.0,)`. None: cannot tell.
fn maven_range(range: &str, have: &[u64]) -> Option<bool> {
    use std::cmp::Ordering::*;
    let range = range.trim();
    if range.contains("${") {
        return None;
    }
    if !range.starts_with(['[', '(']) {
        // A bare version is only a recommendation in Maven.
        return Some(true);
    }
    let mut any = false;
    let mut rest = range;
    while let Some(start) = rest.find(['[', '(']) {
        let end = rest[start..].find([']', ')'])? + start;
        let seg = &rest[start..=end];
        rest = &rest[end + 1..];
        let (open_inc, close_inc) = (seg.starts_with('['), seg.ends_with(']'));
        let inner = &seg[1..seg.len() - 1];
        let ok = match inner.split_once(',') {
            None => cmp_nums(have, &nums(inner)?) == Equal,
            Some((lo, hi)) => {
                let lo_ok = match lo.trim() {
                    "" => true,
                    lo => match cmp_nums(have, &nums(lo)?) {
                        Greater => true,
                        Equal => open_inc,
                        Less => false,
                    },
                };
                let hi_ok = match hi.trim() {
                    "" => true,
                    hi => match cmp_nums(have, &nums(hi)?) {
                        Less => true,
                        Equal => close_inc,
                        Greater => false,
                    },
                };
                lo_ok && hi_ok
            }
        };
        any |= ok;
    }
    Some(any)
}

/// Does a loader version satisfy the requirement? None: the requirement cannot be read.
pub fn need_met(need: &LoaderNeed, version: &str) -> Option<bool> {
    let have = nums(version)?;
    if !need.fabric {
        return maven_range(&need.text, &have);
    }
    let results: Vec<Option<bool>> = need.text.split(" || ").map(|p| fabric_predicate(p, &have)).collect();
    if results.contains(&Some(true)) {
        Some(true)
    } else if results.contains(&None) {
        None
    } else {
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fabric(text: &str) -> LoaderNeed {
        LoaderNeed { loader: "fabricloader".into(), text: text.into(), fabric: true }
    }
    fn maven(text: &str) -> LoaderNeed {
        LoaderNeed { loader: "forge".into(), text: text.into(), fabric: false }
    }

    #[test]
    fn fabric_predicates() {
        assert_eq!(need_met(&fabric(">=0.15.0"), "0.16.10"), Some(true));
        assert_eq!(need_met(&fabric(">=0.16.0"), "0.15.11"), Some(false));
        assert_eq!(need_met(&fabric(">=0.14 <0.16"), "0.15.3"), Some(true));
        assert_eq!(need_met(&fabric(">=0.14 <0.16"), "0.16.0"), Some(false));
        assert_eq!(need_met(&fabric("*"), "0.1"), Some(true));
        assert_eq!(need_met(&fabric("0.15.x"), "0.15.7"), Some(true));
        assert_eq!(need_met(&fabric("0.15.x"), "0.16.0"), Some(false));
        assert_eq!(need_met(&fabric("~0.15.2"), "0.15.9"), Some(true));
        assert_eq!(need_met(&fabric("^0.15.0"), "0.16.0"), Some(false));
        assert_eq!(need_met(&fabric(">=0.17 || >=0.15.0"), "0.15.1"), Some(true));
        assert_eq!(need_met(&fabric(">=0.15.0+build.1"), "0.15.0"), Some(true));
    }

    #[test]
    fn maven_ranges() {
        assert_eq!(need_met(&maven("[47,)"), "47.4.23"), Some(true));
        assert_eq!(need_met(&maven("[47.2,)"), "47.1.3"), Some(false));
        assert_eq!(need_met(&maven("[47,48)"), "48.0.1"), Some(false));
        assert_eq!(need_met(&maven("[47,48]"), "48"), Some(true));
        assert_eq!(need_met(&maven("(,46],[47.1,)"), "47.3.0"), Some(true));
        assert_eq!(need_met(&maven("[21.0.0-beta,)"), "21.1.77"), Some(true));
        assert_eq!(need_met(&maven("[${forge_version},)"), "47.1"), None);
        assert_eq!(need_met(&maven("47.1"), "40"), Some(true));
    }
}
