//! BeaconServerLauncher: a local Minecraft server launcher (in the spirit of Prism Launcher).

#[macro_use]
mod i18n;
mod commands;
mod error;
mod install;
mod java;
mod launch;
mod loaders;
mod modmeta;
mod modsource;
mod mojang;
mod prism;
mod runner;
mod server_import;
mod servers;
mod settings;
mod update;
mod util;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Emitter, Manager};

pub struct AppState {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub settings: Mutex<settings::Settings>,
    pub http: reqwest::Client,
    pub runner: runner::Runner,
    /// Servers that are being installed right now.
    pub installing: Mutex<HashSet<String>>,
    pub manifest: tokio::sync::Mutex<Option<mojang::Manifest>>,
}

impl AppState {
    pub fn settings_path(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    pub fn servers_dir(&self) -> PathBuf {
        settings::servers_dir(&self.settings.lock().unwrap())
    }

    pub fn prism_root(&self) -> Option<PathBuf> {
        let manual = settings::prism_path(&self.settings.lock().unwrap());
        prism::detect(manual.as_deref()).map(|(p, _)| p)
    }

    /// Folder for Java runtimes downloaded by the launcher.
    pub fn java_dir(&self) -> PathBuf {
        self.data_dir.join("java")
    }
}

/// App identifier used before the rename to BeaconServerLauncher ("MC Server Launcher").
const OLD_IDENTIFIER: &str = "dev.mcsrv.launcher";

/// Move settings (and downloaded Java) from the folder of the old app identifier,
/// so that the rename keeps the language, servers folder and so on.
fn migrate_old_dir(new_dir: &Path) {
    if new_dir.exists() {
        return;
    }
    let Some(old_dir) = new_dir.parent().map(|p| p.join(OLD_IDENTIFIER)) else {
        return;
    };
    if !old_dir.is_dir() || std::fs::rename(&old_dir, new_dir).is_ok() {
        return;
    }
    // The old folder may be in use: copy at least the settings.
    let old_settings = old_dir.join("settings.json");
    if old_settings.is_file() && std::fs::create_dir_all(new_dir).is_ok() {
        let _ = std::fs::copy(old_settings, new_dir.join("settings.json"));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Portable mode keeps everything in data\ next to the executable.
            let portable_data = settings::portable_root().map(|root| root.join("data"));
            let (config_dir, data_dir) = match &portable_data {
                Some(dir) => (dir.clone(), dir.clone()),
                None => (app.path().app_config_dir()?, app.path().app_data_dir()?),
            };
            if portable_data.is_none() {
                migrate_old_dir(&config_dir);
                migrate_old_dir(&data_dir);
            }
            std::fs::create_dir_all(&config_dir)?;
            std::fs::create_dir_all(&data_dir)?;
            let settings = settings::Settings::load(&config_dir.join("settings.json"));
            i18n::set_language(settings.language.as_deref());
            let http = reqwest::Client::builder()
                .user_agent(concat!("BeaconServerLauncher/", env!("CARGO_PKG_VERSION")))
                .build()?;
            // The window is created here (not from tauri.conf.json) so that in portable
            // mode the WebView keeps its own data next to the executable as well.
            let window_config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("no window in tauri.conf.json"))?;
            let mut window = tauri::WebviewWindowBuilder::from_config(app.handle(), &window_config)?;
            if let Some(dir) = &portable_data {
                window = window.data_directory(dir.join("webview"));
            }
            window.build()?;
            app.manage(AppState {
                config_dir,
                data_dir,
                settings: Mutex::new(settings),
                http,
                runner: runner::Runner::default(),
                installing: Mutex::new(HashSet::new()),
                manifest: tokio::sync::Mutex::new(None),
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Do not close silently while servers are running: ask in the UI.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if state.runner.any_running() {
                    api.prevent_close();
                    let _ = window.emit("confirm-exit", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_servers,
            commands::get_server,
            commands::create_server,
            commands::reinstall_server,
            commands::update_server,
            commands::delete_server,
            commands::start_server,
            commands::stop_server,
            commands::kill_server,
            commands::launch_preview,
            commands::check_java,
            commands::send_command,
            commands::get_log,
            commands::accept_eula,
            commands::stop_all_and_exit,
            commands::get_properties,
            commands::set_properties,
            commands::set_server_icon,
            commands::list_worlds,
            commands::select_world,
            commands::list_mods,
            commands::set_mod_enabled,
            commands::delete_mod,
            commands::add_mods,
            commands::mod_search,
            commands::mod_installed,
            commands::mod_install,
            commands::mc_versions,
            commands::loader_versions,
            commands::get_settings,
            commands::save_settings,
            commands::list_java,
            commands::prism_instances,
            commands::prism_analyze,
            commands::prism_import,
            commands::server_analyze,
            commands::server_import,
            commands::open_server_folder,
            commands::open_path,
            commands::open_url,
            commands::check_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
