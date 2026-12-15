//! Checking GitHub for a newer published release of the launcher.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

use crate::util::cmp_versions;

/// The GitHub repository releases are published in.
pub const REPO: &str = "ArCorvus/BeaconServerLauncher";

/// This build's version (the same as in tauri.conf.json, kept in step by scripts/bump-version.mjs).
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// The newer version, like "0.1.2".
    pub version: String,
    /// The running version.
    pub current: String,
    /// The release page with the downloads.
    pub url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// The latest published release, if it is newer than this build.
/// Drafts and pre-releases are not offered (GitHub leaves them out of "latest" anyway).
pub async fn check(http: &reqwest::Client) -> Result<Option<UpdateInfo>> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = http
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await?;
    // No published release yet.
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        bail!("{url}: HTTP {}", resp.status());
    }
    let release: Release = resp.json().await?;
    Ok(newer(&release, CURRENT))
}

fn newer(release: &Release, current: &str) -> Option<UpdateInfo> {
    if release.draft || release.prerelease {
        return None;
    }
    let version = release.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    if version.is_empty() || !version.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if cmp_versions(&version, current) != Ordering::Greater {
        return None;
    }
    // Only a page of this repository is ever opened.
    let prefix = format!("https://github.com/{REPO}/");
    let url = if release.html_url.starts_with(&prefix) {
        release.html_url.clone()
    } else {
        format!("https://github.com/{REPO}/releases/latest")
    };
    Some(UpdateInfo { version, current: current.to_string(), url })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            html_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
            draft: false,
            prerelease: false,
        }
    }

    #[test]
    fn newer_versions() {
        let found = newer(&release("v0.1.2"), "0.1.1").unwrap();
        assert_eq!(found.version, "0.1.2");
        assert_eq!(found.current, "0.1.1");
        assert!(found.url.ends_with("/releases/tag/v0.1.2"));
        assert_eq!(newer(&release("v0.2.0"), "0.1.10").unwrap().version, "0.2.0");
        assert_eq!(newer(&release("0.1.10"), "0.1.9").unwrap().version, "0.1.10");
        assert!(newer(&release("v0.1.1"), "0.1.1").is_none());
        assert!(newer(&release("v0.1.0"), "0.1.1").is_none());
        assert!(newer(&release("nightly"), "0.1.1").is_none());
        let mut pre = release("v0.2.0");
        pre.prerelease = true;
        assert!(newer(&pre, "0.1.1").is_none());
        let mut odd = release("v0.2.0");
        odd.html_url = "https://example.com/x".into();
        assert_eq!(newer(&odd, "0.1.1").unwrap().url, format!("https://github.com/{REPO}/releases/latest"));
    }
}
