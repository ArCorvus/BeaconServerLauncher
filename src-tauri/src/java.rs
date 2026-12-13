//! Java discovery (Prism, own folder, JAVA_HOME) and Temurin download when needed.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::{install::Progress, util, AppState};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct JavaRuntime {
    pub path: String,
    pub major: u32,
    pub version: String,
    /// prism | launcher | java_home | custom
    pub source: String,
    /// hotspot | openj9
    pub vm: String,
}

/// Major version number: "1.8.0_382" → 8, "17.0.15" → 17, "25" → 25.
pub fn parse_major(v: &str) -> Option<u32> {
    let v = v.trim().trim_matches('"');
    let mut parts = v.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty());
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// Find java executables inside a folder (up to the given depth).
fn find_java_bins(root: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let candidate = root.join("bin").join(util::java_exe_name());
    if candidate.is_file() {
        out.push(candidate);
        return;
    }
    if depth == 0 {
        return;
    }
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                find_java_bins(&e.path(), depth - 1, out);
            }
        }
    }
}

/// Value of `KEY="..."` from the `release` file next to bin.
fn release_value(bin: &Path, key: &str) -> Option<String> {
    let home = bin.parent()?.parent()?;
    let text = std::fs::read_to_string(home.join("release")).ok()?;
    let prefix = format!("{key}=");
    text.lines()
        .find_map(|l| l.strip_prefix(prefix.as_str()))
        .map(|v| v.trim().trim_matches('"').to_string())
}

fn version_from_release(bin: &Path) -> Option<String> {
    release_value(bin, "JAVA_VERSION")
}

/// Virtual machine: hotspot or openj9. Some mods misbehave on OpenJ9
/// (e.g. world generation optimizers), so it is picked last.
fn vm_of(bin: &Path) -> String {
    let variant = release_value(bin, "JVM_VARIANT").unwrap_or_default().to_lowercase();
    let j9 = bin.parent().map(|b| b.join("j9vm").is_dir()).unwrap_or(false);
    if variant.contains("openj9") || j9 {
        "openj9".into()
    } else {
        "hotspot".into()
    }
}

fn version_from_exec(bin: &Path) -> Option<String> {
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("-version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    let start = text.find('"')? + 1;
    let end = start + text[start..].find('"')?;
    Some(text[start..end].to_string())
}

fn runtime_from_bin(bin: &Path, source: &str) -> Option<JavaRuntime> {
    let version = version_from_release(bin).or_else(|| version_from_exec(bin))?;
    Some(JavaRuntime {
        path: bin.to_string_lossy().to_string(),
        major: parse_major(&version)?,
        version,
        source: source.to_string(),
        vm: vm_of(bin),
    })
}

/// Describe a single Java by its java/javaw path (javaw is replaced by java: console output is needed).
pub fn runtime_at(path: &Path) -> Option<JavaRuntime> {
    let bin = console_java(path);
    bin.is_file().then(|| runtime_from_bin(&bin, "custom")).flatten()
}

/// javaw.exe → the java.exe next to it (javaw has no console output).
pub fn console_java(path: &Path) -> PathBuf {
    let is_javaw = path
        .file_stem()
        .map(|s| s.to_string_lossy().eq_ignore_ascii_case("javaw"))
        .unwrap_or(false);
    if is_javaw {
        path.with_file_name(util::java_exe_name())
    } else {
        path.to_path_buf()
    }
}

/// All discovered Java runtimes: Prism first, then our own, then JAVA_HOME.
pub fn discover(prism_root: Option<&Path>, managed_dir: &Path) -> Vec<JavaRuntime> {
    let mut list = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |dir: &Path, depth: u32, source: &str, list: &mut Vec<JavaRuntime>| {
        let mut bins = Vec::new();
        find_java_bins(dir, depth, &mut bins);
        for b in bins {
            let key = std::fs::canonicalize(&b).unwrap_or(b.clone());
            if seen.insert(key) {
                if let Some(r) = runtime_from_bin(&b, source) {
                    list.push(r);
                }
            }
        }
    };
    if let Some(p) = prism_root {
        add(&p.join("java"), 4, "prism", &mut list);
    }
    add(managed_dir, 4, "launcher", &mut list);
    if let Some(home) = std::env::var_os("JAVA_HOME") {
        add(Path::new(&home), 0, "java_home", &mut list);
    }
    list
}

/// Suitable Java: exact major version match (Java 16 is replaced by 17),
/// HotSpot is preferred over OpenJ9.
pub fn pick(list: &[JavaRuntime], required: u32) -> Option<JavaRuntime> {
    let want = if required == 16 { 17 } else { required };
    list.iter()
        .filter(|j| j.major == required || j.major == want)
        .min_by_key(|j| j.vm == "openj9")
        .cloned()
}

/// Find the required Java or download it.
pub async fn ensure(st: &AppState, required: u32, p: &Progress) -> Result<PathBuf> {
    let prism = st.prism_root();
    let list = discover(prism.as_deref(), &st.java_dir());
    let found = pick(&list, required);
    if let Some(j) = &found {
        if j.vm == "hotspot" {
            p.log(format!("Java {}: {} ({})", j.major, j.path, j.source));
            return Ok(PathBuf::from(&j.path));
        }
        // Only OpenJ9 is available: downloading a regular (HotSpot) Java is safer.
        p.log(format!("Java {} есть только на OpenJ9 ({}), скачиваю обычную", j.major, j.path));
    }
    let major = if required == 16 { 17 } else { required };
    match download_temurin(st, major, p).await {
        Ok(path) => Ok(path),
        Err(e) => match found {
            Some(j) => {
                p.log(format!("Не удалось скачать Java ({e:#}), использую {}", j.path));
                Ok(PathBuf::from(j.path))
            }
            None => Err(e),
        },
    }
}

async fn download_temurin(st: &AppState, major: u32, p: &Progress) -> Result<PathBuf> {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x64"
    };
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let url = format!(
        "https://api.adoptium.net/v3/binary/latest/{major}/ga/{os}/{arch}/jre/hotspot/normal/eclipse?project=jdk"
    );
    let java_dir = st.java_dir();
    let archive = java_dir.join(format!("temurin-{major}.{ext}"));
    let target = java_dir.join(format!("temurin-{major}"));
    let tmp = java_dir.join(format!("temurin-{major}.tmp"));
    p.msg(format!("Скачиваю Java {major} (Eclipse Temurin)…"));
    util::download(&st.http, &url, &archive, Some(p), &format!("Java {major}"))
        .await
        .with_context(|| format!("Не удалось скачать Java {major}"))?;
    p.msg(format!("Распаковываю Java {major}…"));
    let (a, t) = (archive.clone(), tmp.clone());
    tokio::task::spawn_blocking(move || -> Result<()> {
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t)?;
        let f = std::fs::File::open(&a)?;
        if a.to_string_lossy().ends_with(".zip") {
            zip::ZipArchive::new(f)?.extract(&t)?;
        } else {
            tar::Archive::new(flate2::read::GzDecoder::new(f)).unpack(&t)?;
        }
        Ok(())
    })
    .await??;
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&tmp, &target)?;
    let _ = std::fs::remove_file(&archive);
    let mut bins = Vec::new();
    find_java_bins(&target, 4, &mut bins);
    match bins.into_iter().next() {
        Some(b) => {
            p.msg(format!("Java {major} установлена"));
            Ok(b)
        }
        None => bail!("В скачанном архиве Java {major} не найден файл java"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn majors() {
        assert_eq!(parse_major("1.8.0_382"), Some(8));
        assert_eq!(parse_major("17.0.15"), Some(17));
        assert_eq!(parse_major("\"25\""), Some(25));
    }
}
