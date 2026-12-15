//! Launcher settings (settings.json in the app config folder, or in data\ next to
//! the executable in portable mode).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Servers folder. Empty: `~/MCServers` (portable mode: `servers` next to the executable).
    /// In portable mode a relative path is relative to the portable folder.
    pub servers_dir: Option<String>,
    /// Prism Launcher path set manually. Empty: auto-detect. Relative in portable mode, as above.
    pub prism_path: Option<String>,
    /// UI language code (a file name in src/locales). Empty: English.
    pub language: Option<String>,
    /// Switch to the console tab when a server is started.
    pub open_console_on_start: bool,
    /// Personal CurseForge API key (console.curseforge.com) for mod search there.
    pub curseforge_api_key: Option<String>,
    /// Look for a newer launcher release on GitHub at start.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            servers_dir: None,
            prism_path: None,
            language: None,
            open_console_on_start: true,
            curseforge_api_key: None,
            check_updates: true,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// Marker file next to the executable that turns on portable mode.
pub const PORTABLE_MARKER: &str = "portable.txt";

/// Folders where `portable.txt` may lie: next to the program file the user sees.
/// - Windows / plain Linux binary: the folder of the executable;
/// - Linux AppImage: the folder of the .AppImage file (the executable itself runs from a
///   temporary mount; the AppImage runtime passes the file path in `APPIMAGE`);
/// - macOS: the folder that holds the .app bundle (the executable is in X.app/Contents/MacOS).
fn portable_candidates(exe: &Path, appimage: Option<PathBuf>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = appimage.as_deref().and_then(Path::parent) {
        dirs.push(dir.to_path_buf());
    }
    if let Some(dir) = exe.parent() {
        dirs.push(dir.to_path_buf());
        let bundle = dir
            .parent()
            .filter(|contents| dir.ends_with("Contents/MacOS") && contents.ends_with("Contents"))
            .and_then(Path::parent)
            .filter(|app| app.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")));
        if let Some(outer) = bundle.and_then(Path::parent) {
            dirs.push(outer.to_path_buf());
        }
    }
    dirs
}

/// Portable mode: the folder of the program when `portable.txt` lies next to it.
/// Settings, downloaded Java and (by default) servers are then kept in that folder,
/// so it can be moved to another computer or carried on a USB drive.
pub fn portable_root() -> Option<&'static Path> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
        portable_candidates(&exe, appimage).into_iter().find(|d| d.join(PORTABLE_MARKER).is_file())
    })
    .as_deref()
}

pub fn default_servers_dir() -> PathBuf {
    if let Some(root) = portable_root() {
        return root.join("servers");
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("MCServers")
}

/// A path from the settings. In portable mode a relative path is relative to the
/// portable folder.
pub fn resolve_path(p: &str) -> PathBuf {
    resolve_in(portable_root(), p)
}

fn resolve_in(root: Option<&Path>, p: &str) -> PathBuf {
    let path = PathBuf::from(p);
    match root {
        Some(root) if path.is_relative() => root.join(path),
        _ => path,
    }
}

/// In portable mode, store paths inside the portable folder (or next to it, for
/// example a portable Prism on the same USB drive) as relative ones, so they still
/// work after the folder is moved or the drive letter changes.
pub fn relativize(p: &str) -> String {
    relativize_in(portable_root(), p)
}

fn relativize_in(root: Option<&Path>, p: &str) -> String {
    let Some(root) = root else { return p.to_string() };
    let path = Path::new(p.trim());
    if path.is_relative() {
        return p.to_string();
    }
    let rel = if let Ok(inside) = path.strip_prefix(root) {
        inside.to_path_buf()
    } else if let Some(sibling) = root.parent().and_then(|parent| path.strip_prefix(parent).ok()) {
        // Only one level up; anything farther stays absolute.
        if sibling.as_os_str().is_empty() {
            return p.to_string();
        }
        Path::new("..").join(sibling)
    } else {
        return p.to_string();
    };
    if rel.as_os_str().is_empty() {
        ".".to_string()
    } else {
        rel.to_string_lossy().to_string()
    }
}

fn non_empty(p: Option<&str>) -> Option<&str> {
    p.map(str::trim).filter(|p| !p.is_empty())
}

pub fn servers_dir(s: &Settings) -> PathBuf {
    match non_empty(s.servers_dir.as_deref()) {
        Some(p) => resolve_path(p),
        None => default_servers_dir(),
    }
}

/// Prism Launcher folder set manually, resolved to a full path.
pub fn prism_path(s: &Settings) -> Option<String> {
    non_empty(s.prism_path.as_deref()).map(|p| resolve_path(p).to_string_lossy().to_string())
}

impl Settings {
    /// Prepare settings for saving: relative paths in portable mode.
    pub fn for_storage(mut self) -> Self {
        self.servers_dir = non_empty(self.servers_dir.as_deref()).map(relativize);
        self.prism_path = non_empty(self.prism_path.as_deref()).map(relativize);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_places() {
        let p = |s: &str| PathBuf::from(s);
        // Plain executable
        assert_eq!(portable_candidates(&p("/opt/beacon/BeaconServerLauncher"), None), [p("/opt/beacon")]);
        // macOS bundle: also the folder with the .app
        assert_eq!(
            portable_candidates(&p("/Users/a/Beacon/BeaconServerLauncher.app/Contents/MacOS/BeaconServerLauncher"), None),
            [p("/Users/a/Beacon/BeaconServerLauncher.app/Contents/MacOS"), p("/Users/a/Beacon")]
        );
        // AppImage: the folder of the .AppImage file first
        assert_eq!(
            portable_candidates(&p("/tmp/.mount_x/usr/bin/BeaconServerLauncher"), Some(p("/home/a/Beacon/Beacon.AppImage")))[0],
            p("/home/a/Beacon")
        );
    }

    #[test]
    #[cfg(windows)]
    fn portable_paths() {
        let root = Path::new(r"E:\Tools\McSrv");
        let r = Some(root);
        assert_eq!(relativize_in(r, r"E:\Tools\McSrv\servers"), "servers");
        assert_eq!(
            relativize_in(r, r"E:\Tools\PrismLauncher"),
            Path::new("..").join("PrismLauncher").to_string_lossy()
        );
        assert_eq!(relativize_in(r, r"D:\Other\Servers"), r"D:\Other\Servers");
        assert_eq!(relativize_in(r, r"E:\Tools"), r"E:\Tools");
        assert_eq!(relativize_in(r, r"E:\Tools\McSrv"), ".");
        assert_eq!(relativize_in(None, r"E:\Tools\McSrv\servers"), r"E:\Tools\McSrv\servers");
        assert_eq!(resolve_in(r, "servers"), root.join("servers"));
        assert_eq!(resolve_in(r, r"..\PrismLauncher"), root.join(r"..\PrismLauncher"));
        assert_eq!(resolve_in(r, r"D:\Other\Servers"), PathBuf::from(r"D:\Other\Servers"));
        assert_eq!(resolve_in(None, "servers"), PathBuf::from("servers"));
    }

    #[test]
    #[cfg(unix)]
    fn portable_paths() {
        let root = Path::new("/media/usb/McSrv");
        let r = Some(root);
        assert_eq!(relativize_in(r, "/media/usb/McSrv/servers"), "servers");
        assert_eq!(relativize_in(r, "/media/usb/PrismLauncher"), "../PrismLauncher");
        assert_eq!(relativize_in(r, "/home/a/Servers"), "/home/a/Servers");
        assert_eq!(relativize_in(r, "/media/usb"), "/media/usb");
        assert_eq!(relativize_in(r, "/media/usb/McSrv"), ".");
        assert_eq!(resolve_in(r, "servers"), root.join("servers"));
        assert_eq!(resolve_in(r, "/home/a/Servers"), PathBuf::from("/home/a/Servers"));
    }
}
