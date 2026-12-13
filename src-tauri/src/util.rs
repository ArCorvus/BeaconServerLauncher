//! Shared helpers: downloads, version comparison, copying, hashes.

use anyhow::{bail, Context, Result};
use sha1::{Digest, Sha1};
use std::cmp::Ordering;
use std::io::Read;
use std::path::Path;
use tokio::io::AsyncWriteExt;

use crate::install::Progress;

/// Download a file to `dest` (via a temporary `.part`), reporting progress.
pub async fn download(
    http: &reqwest::Client,
    url: &str,
    dest: &Path,
    progress: Option<&Progress>,
    label: &str,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut resp = http
        .get(url)
        .send()
        .await
        .with_context(|| t!("net.downloadFailed", url = url))?;
    if !resp.status().is_success() {
        bail!(t!("net.httpError", url = url, status = resp.status()));
    }
    let total = resp.content_length();
    let tmp = dest.with_file_name(format!(
        "{}.part",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut done: u64 = 0;
    let mut last_pct: i64 = -1;
    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk).await?;
        done += chunk.len() as u64;
        if let (Some(p), Some(t)) = (progress, total) {
            let pct = (done * 100 / t.max(1)) as i64;
            if pct / 5 != last_pct / 5 {
                last_pct = pct;
                p.status(format!("{label}: {pct}%"));
            }
        }
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp, dest).await?;
    Ok(())
}

pub async fn get_json<T: serde::de::DeserializeOwned>(http: &reqwest::Client, url: &str) -> Result<T> {
    let resp = http
        .get(url)
        .send()
        .await
        .with_context(|| t!("net.noConnection", url = url))?;
    if !resp.status().is_success() {
        bail!("{url}: HTTP {}", resp.status());
    }
    Ok(resp.json::<T>().await?)
}

pub async fn get_text(http: &reqwest::Client, url: &str) -> Result<String> {
    let resp = http
        .get(url)
        .send()
        .await
        .with_context(|| t!("net.noConnection", url = url))?;
    if !resp.status().is_success() {
        bail!("{url}: HTTP {}", resp.status());
    }
    Ok(resp.text().await?)
}

/// Compare versions like `1.20.1`, `47.4.23`, `0.16.10` by their numeric parts.
pub fn cmp_versions(a: &str, b: &str) -> Ordering {
    let split = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (pa, pb) = (split(a), split(b));
    for (x, y) in pa.iter().zip(pb.iter()) {
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(nx), Ok(ny)) => nx.cmp(&ny),
            (Ok(_), Err(_)) => Ordering::Greater,
            (Err(_), Ok(_)) => Ordering::Less,
            _ => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    pa.len().cmp(&pb.len())
}

/// Recursive folder copy. Returns the number of files.
pub fn copy_dir(src: &Path, dst: &Path) -> Result<u64> {
    let mut count = 0;
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            count += copy_dir(&entry.path(), &to)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &to)
                .with_context(|| t!("util.copyFailed", path = entry.path().display()))?;
            count += 1;
        }
    }
    Ok(count)
}

pub fn sha1_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Safe folder name from a server name (ASCII letters/digits only).
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "server".into()
    } else {
        out.chars().take(40).collect()
    }
}

/// Split an argument string, honoring quotes.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut has = false;
    for c in s.chars() {
        match c {
            '"' => {
                in_q = !in_q;
                has = true;
            }
            c if c.is_whitespace() && !in_q => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

pub fn java_exe_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

/// Whether some program is already listening on this TCP port.
/// Checks the IPv4 and IPv6 wildcard addresses, as a Minecraft server binds to "*".
pub fn port_busy(port: u16) -> bool {
    use std::io::ErrorKind;
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
    let taken = |r: std::io::Result<TcpListener>| {
        matches!(r, Err(e) if matches!(e.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied))
    };
    taken(TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))) || taken(TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_port() {
        let l = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(port_busy(port));
        drop(l);
        assert!(!port_busy(port));
        let l6 = std::net::TcpListener::bind(("::", 0)).unwrap();
        assert!(port_busy(l6.local_addr().unwrap().port()));
    }

    #[test]
    fn versions() {
        assert_eq!(cmp_versions("1.20.1", "1.9"), Ordering::Greater);
        assert_eq!(cmp_versions("47.4.23", "47.4.3"), Ordering::Greater);
        assert_eq!(cmp_versions("21.1.77", "21.1.77"), Ordering::Equal);
    }

    #[test]
    fn args() {
        assert_eq!(
            split_args(r#"java @a.txt "x y" %*"#),
            vec!["java", "@a.txt", "x y", "%*"]
        );
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Craft to Exile 2-2.1.4"), "craft-to-exile-2-2-1-4");
        assert_eq!(slug("Мой сервер"), "server");
    }
}
