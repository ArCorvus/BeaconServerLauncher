//! Mod loaders: version lists, server installation and a uniform way to launch.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use crate::{install::Progress, mojang::VersionInfo, util};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    #[default]
    Vanilla,
    Fabric,
    Forge,
    Neoforge,
    Quilt,
}

impl LoaderKind {
    pub fn title(&self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "Vanilla",
            LoaderKind::Fabric => "Fabric",
            LoaderKind::Forge => "Forge",
            LoaderKind::Neoforge => "NeoForge",
            LoaderKind::Quilt => "Quilt",
        }
    }
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoaderVersions {
    /// Newest first.
    pub versions: Vec<String>,
    pub recommended: Option<String>,
}

const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
const QUILT_META: &str = "https://meta.quiltmc.org/v3";
const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const NEO_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged";
const NEO_API: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged";

fn sort_desc(v: &mut Vec<String>) {
    v.sort_by(|a, b| util::cmp_versions(b, a));
    v.dedup();
}

/// Extract all `<version>…</version>` values from maven-metadata.xml.
fn maven_versions(xml: &str) -> Vec<String> {
    xml.split("<version>")
        .skip(1)
        .filter_map(|s| s.split("</version>").next())
        .map(|s| s.trim().to_string())
        .collect()
}

/// NeoForge version prefix for a Minecraft version: 1.21.1 → "21.1.", 1.21 → "21.0.".
fn neoforge_prefix(mc: &str) -> String {
    let parts: Vec<&str> = mc.split('.').collect();
    if parts.first() == Some(&"1") {
        match parts.len() {
            2 => format!("{}.0.", parts[1]),
            _ => format!("{}.{}.", parts[1], parts[2]),
        }
    } else {
        match parts.len() {
            2 => format!("{mc}.0."),
            _ => format!("{mc}."),
        }
    }
}

pub async fn versions(http: &reqwest::Client, kind: LoaderKind, mc: &str) -> Result<LoaderVersions> {
    match kind {
        LoaderKind::Vanilla => Ok(LoaderVersions::default()),
        LoaderKind::Fabric | LoaderKind::Quilt => {
            let base = if kind == LoaderKind::Fabric { FABRIC_META } else { QUILT_META };
            let list: Vec<serde_json::Value> =
                util::get_json(http, &format!("{base}/versions/loader/{mc}")).await?;
            let mut versions = Vec::new();
            let mut recommended = None;
            for item in &list {
                if let Some(v) = item["loader"]["version"].as_str() {
                    versions.push(v.to_string());
                    let stable = item["loader"]["stable"].as_bool().unwrap_or(!v.contains("beta"));
                    if recommended.is_none() && stable {
                        recommended = Some(v.to_string());
                    }
                }
            }
            if recommended.is_none() {
                recommended = versions.first().cloned();
            }
            Ok(LoaderVersions { versions, recommended })
        }
        LoaderKind::Forge => {
            let xml = util::get_text(http, &format!("{FORGE_MAVEN}/maven-metadata.xml")).await?;
            let prefix = format!("{mc}-");
            let mut versions: Vec<String> = maven_versions(&xml)
                .into_iter()
                .filter_map(|v| v.strip_prefix(&prefix).map(str::to_string))
                // old builds like 1.7.10-10.13.4.1614-1.7.10 are not supported
                .filter(|v| !v.contains('-'))
                .collect();
            sort_desc(&mut versions);
            let promos: serde_json::Value = util::get_json(
                http,
                "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
            )
            .await
            .unwrap_or_default();
            let recommended = promos["promos"][format!("{mc}-recommended")]
                .as_str()
                .or_else(|| promos["promos"][format!("{mc}-latest")].as_str())
                .map(str::to_string)
                .or_else(|| versions.first().cloned());
            Ok(LoaderVersions { versions, recommended })
        }
        LoaderKind::Neoforge => {
            let (artifact, prefix, strip) = if mc == "1.20.1" {
                ("forge", "1.20.1-".to_string(), true)
            } else {
                ("neoforge", neoforge_prefix(mc), false)
            };
            let json: serde_json::Value =
                util::get_json(http, &format!("{NEO_API}/{artifact}")).await?;
            let mut versions: Vec<String> = json["versions"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str())
                        .filter(|v| v.starts_with(&prefix))
                        .map(|v| {
                            if strip {
                                v.trim_start_matches(&prefix).to_string()
                            } else {
                                v.to_string()
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            sort_desc(&mut versions);
            let recommended = versions
                .iter()
                .find(|v| !v.contains("beta") && !v.contains("alpha"))
                .or(versions.first())
                .cloned();
            Ok(LoaderVersions { versions, recommended })
        }
    }
}

/// Install the server files. Returns the actual loader version.
pub async fn install(
    http: &reqwest::Client,
    kind: LoaderKind,
    mc: &str,
    loader_version: Option<&str>,
    info: &VersionInfo,
    dir: &Path,
    java: &Path,
    p: &Progress,
) -> Result<Option<String>> {
    tokio::fs::create_dir_all(dir).await?;
    let resolve = |lv: Option<&str>| lv.filter(|v| !v.is_empty()).map(str::to_string);
    let lv = match (kind, resolve(loader_version)) {
        (LoaderKind::Vanilla, _) => None,
        (_, Some(v)) => Some(v),
        (_, None) => {
            p.msg(format!("Ищу версию {} для Minecraft {mc}…", kind.title()));
            let list = versions(http, kind, mc).await?;
            Some(list.recommended.ok_or_else(|| {
                anyhow!("{} не поддерживает Minecraft {mc}", kind.title())
            })?)
        }
    };

    let vanilla_jar = |p: &Progress| {
        let url = info.server_url.clone();
        let dest = dir.join("server.jar");
        let p = p.clone();
        async move {
            if dest.exists() {
                return Ok(());
            }
            let url = url.ok_or_else(|| anyhow!("Для Minecraft {mc} нет серверной версии"))?;
            p.msg(format!("Скачиваю сервер Minecraft {mc}…"));
            util::download(http, &url, &dest, Some(&p), "server.jar").await
        }
    };

    match kind {
        LoaderKind::Vanilla => {
            vanilla_jar(p).await?;
        }
        LoaderKind::Fabric => {
            let lv = lv.as_deref().unwrap();
            vanilla_jar(p).await?;
            let installers: Vec<serde_json::Value> =
                util::get_json(http, &format!("{FABRIC_META}/versions/installer")).await?;
            let iv = installers
                .iter()
                .find(|i| i["stable"].as_bool().unwrap_or(false))
                .or(installers.first())
                .and_then(|i| i["version"].as_str())
                .ok_or_else(|| anyhow!("Не найден установщик Fabric"))?;
            p.msg(format!("Скачиваю Fabric {lv}…"));
            util::download(
                http,
                &format!("{FABRIC_META}/versions/loader/{mc}/{lv}/{iv}/server/jar"),
                &dir.join("fabric-server-launch.jar"),
                Some(p),
                "Fabric",
            )
            .await?;
        }
        LoaderKind::Quilt => {
            let lv = lv.as_deref().unwrap();
            let xml = util::get_text(
                http,
                "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/maven-metadata.xml",
            )
            .await?;
            let iv = xml
                .split("<release>")
                .nth(1)
                .and_then(|s| s.split("</release>").next())
                .ok_or_else(|| anyhow!("Не найден установщик Quilt"))?;
            let installer = dir.join("quilt-installer.jar");
            p.msg(format!("Скачиваю установщик Quilt {iv}…"));
            util::download(
                http,
                &format!("https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/{iv}/quilt-installer-{iv}.jar"),
                &installer,
                Some(p),
                "Quilt",
            )
            .await?;
            p.msg(format!("Устанавливаю Quilt {lv}…"));
            run_java(
                java,
                &[
                    "-jar".into(),
                    "quilt-installer.jar".into(),
                    "install".into(),
                    "server".into(),
                    mc.into(),
                    lv.into(),
                    "--download-server".into(),
                    "--install-dir=.".into(),
                ],
                dir,
                p,
            )
            .await?;
            let _ = std::fs::remove_file(&installer);
        }
        LoaderKind::Forge | LoaderKind::Neoforge => {
            let lv = lv.as_deref().unwrap();
            let url = match kind {
                LoaderKind::Forge => {
                    format!("{FORGE_MAVEN}/{mc}-{lv}/forge-{mc}-{lv}-installer.jar")
                }
                _ if mc == "1.20.1" => {
                    format!("{NEO_MAVEN}/forge/{mc}-{lv}/forge-{mc}-{lv}-installer.jar")
                }
                _ => format!("{NEO_MAVEN}/neoforge/{lv}/neoforge-{lv}-installer.jar"),
            };
            let installer = dir.join("installer.jar");
            p.msg(format!("Скачиваю установщик {} {lv}…", kind.title()));
            util::download(http, &url, &installer, Some(p), kind.title()).await?;
            p.msg(format!(
                "Устанавливаю {} {lv} (может занять несколько минут)…",
                kind.title()
            ));
            run_java(
                java,
                &["-jar".into(), "installer.jar".into(), "--installServer".into()],
                dir,
                p,
            )
            .await?;
            let _ = std::fs::remove_file(&installer);
            let _ = std::fs::remove_file(dir.join("installer.jar.log"));
        }
    }
    Ok(lv)
}

async fn pipe_lines<R: AsyncRead + Unpin>(r: R, p: Progress) {
    let mut reader = BufReader::new(r);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf);
                let line = line.trim_end();
                if !line.is_empty() {
                    p.log(line.to_string());
                }
            }
        }
    }
}

/// Run java with arguments, forwarding all output to the server console.
async fn run_java(java: &Path, args: &[String], cwd: &Path, p: &Progress) -> Result<()> {
    let mut cmd = tokio::process::Command::new(java);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("Не удалось запустить {}", java.display()))?;
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let (a, b) = (p.clone(), p.clone());
    let t1 = tokio::spawn(pipe_lines(out, a));
    let t2 = tokio::spawn(pipe_lines(err, b));
    let status = child.wait().await?;
    let _ = t1.await;
    let _ = t2.await;
    if !status.success() {
        bail!(
            "Установщик завершился с ошибкой (код {}). Подробности — в консоли сервера.",
            status.code().map(|c| c.to_string()).unwrap_or("?".into())
        );
    }
    Ok(())
}

/// Parse the run.bat / run.sh created by Forge and NeoForge.
fn parse_run_script(path: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let l = line.trim();
        let lower = l.to_ascii_lowercase();
        if lower.starts_with("java ") || lower.starts_with("\"java\"") {
            let args: Vec<String> = util::split_args(l)
                .into_iter()
                .skip(1)
                .filter(|a| {
                    !matches!(a.as_str(), "@user_jvm_args.txt" | "%*" | "$@" | "nogui" | "--nogui")
                })
                .collect();
            if !args.is_empty() {
                return Some(args);
            }
        }
    }
    None
}

fn find_jar(dir: &Path, pred: impl Fn(&str) -> bool) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            n.ends_with(".jar") && !n.contains("installer") && pred(&n)
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Uniform launch: determine the arguments that follow the JVM options (without nogui).
pub fn detect_launch(dir: &Path) -> Result<Vec<String>> {
    let script = dir.join(if cfg!(windows) { "run.bat" } else { "run.sh" });
    if let Some(args) = parse_run_script(&script) {
        return Ok(args);
    }
    let jar_args = |p: PathBuf| {
        vec![
            "-jar".to_string(),
            p.file_name().unwrap().to_string_lossy().to_string(),
        ]
    };
    for name in ["fabric-server-launch.jar", "quilt-server-launch.jar"] {
        if dir.join(name).is_file() {
            return Ok(jar_args(dir.join(name)));
        }
    }
    // Fabric's standalone launcher from fabricmc.net, e.g.
    // fabric-server-mc.26.3-loader.0.20.1-launcher.1.1.2.jar
    if let Some(j) = find_jar(dir, |n| n.starts_with("fabric-server") || n.starts_with("quilt-server")) {
        return Ok(jar_args(j));
    }
    if let Some(j) = find_jar(dir, |n| n.starts_with("forge-") || n.starts_with("neoforge-")) {
        return Ok(jar_args(j));
    }
    if dir.join("server.jar").is_file() {
        return Ok(jar_args(dir.join("server.jar")));
    }
    if let Some(j) = find_jar(dir, |n| n.starts_with("minecraft_server")) {
        return Ok(jar_args(j));
    }
    bail!("Не найден файл запуска сервера. Попробуйте переустановить сервер.")
}

/// True when the folder already has everything needed to launch:
/// the launch target exists and every `@args-file` / `-jar` file it references is present.
pub fn launch_ready(dir: &Path) -> bool {
    let Ok(args) = detect_launch(dir) else { return false };
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        if let Some(file) = a.strip_prefix('@') {
            if !dir.join(file).is_file() {
                return false;
            }
        } else if a == "-jar" {
            match it.next() {
                Some(jar) if dir.join(jar).is_file() => {}
                _ => return false,
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neo_prefix() {
        assert_eq!(neoforge_prefix("1.21.1"), "21.1.");
        assert_eq!(neoforge_prefix("1.21"), "21.0.");
        assert_eq!(neoforge_prefix("26.1"), "26.1.0.");
    }

    #[test]
    fn run_script() {
        let dir = std::env::temp_dir().join("mcsrv-test-run");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("run.bat");
        std::fs::write(
            &f,
            "@echo off\nREM Forge requires...\njava @user_jvm_args.txt @libraries/net/minecraftforge/forge/1.20.1-47.4.23/win_args.txt %*\npause\n",
        )
        .unwrap();
        assert_eq!(
            parse_run_script(&f).unwrap(),
            vec!["@libraries/net/minecraftforge/forge/1.20.1-47.4.23/win_args.txt"]
        );
    }
}
