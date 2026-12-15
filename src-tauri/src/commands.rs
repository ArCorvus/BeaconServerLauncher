//! Commands invoked by the UI.

use anyhow::{anyhow, bail};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::error::CmdResult;
use crate::install::{self, Progress};
use crate::loaders::{self, LoaderKind, LoaderVersions};
use crate::launch::{self, HookKind};
use crate::runner::{ExitInfo, StartSpec, Status, MAX_RESTARTS};
use crate::servers::{self, ModEntry, ServerConfig};
use crate::settings::{self, Settings};
use crate::modsource::{self, Source};
use crate::{java, mojang, prism, server_import, AppState};

// ---------- servers ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub id: String,
    pub path: String,
    #[serde(flatten)]
    pub config: ServerConfig,
    pub status: Status,
    pub players: Vec<String>,
    /// Log line with the error that apparently broke the startup.
    pub problem: Option<String>,
    /// Plain-language explanation of the problem, when the cause is known.
    pub hint: Option<String>,
    pub installing: bool,
    pub eula: bool,
    pub port: u16,
    pub address: Option<String>,
    /// Custom icon picture (data: URL) when `icon` is "custom".
    pub icon_data: Option<String>,
}

fn server_info(st: &AppState, base: &Path, id: &str, ip: Option<&str>) -> anyhow::Result<ServerInfo> {
    let config = servers::load(base, id)?;
    let dir = servers::server_path(base, id);
    let snap = st.runner.status(id);
    let port = port_of(&dir);
    let icon_data = servers::icon_data(base, id, &config);
    Ok(ServerInfo {
        id: id.to_string(),
        path: dir.to_string_lossy().to_string(),
        config,
        status: snap.status,
        players: snap.players,
        problem: snap.problem,
        hint: snap.hint,
        installing: st.installing.lock().unwrap().contains(id),
        eula: servers::eula_accepted(&dir),
        port,
        address: ip.map(|ip| if port == 25565 { ip.to_string() } else { format!("{ip}:{port}") }),
        icon_data,
    })
}

fn local_ip() -> Option<String> {
    local_ip_address::local_ip().ok().map(|ip| ip.to_string())
}

#[tauri::command]
pub fn list_servers(state: State<'_, AppState>) -> CmdResult<Vec<ServerInfo>> {
    let base = state.servers_dir();
    let ip = local_ip();
    Ok(servers::list_ids(&base)
        .iter()
        .filter_map(|id| server_info(&state, &base, id, ip.as_deref()).ok())
        .collect())
}

#[tauri::command]
pub fn get_server(state: State<'_, AppState>, id: String) -> CmdResult<ServerInfo> {
    let base = state.servers_dir();
    Ok(server_info(&state, &base, &id, local_ip().as_deref())?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRequest {
    pub name: String,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub memory_mb: Option<u32>,
    pub icon: Option<String>,
}

#[tauri::command]
pub fn create_server(app: AppHandle, state: State<'_, AppState>, req: CreateRequest) -> CmdResult<ServerInfo> {
    if req.name.trim().is_empty() {
        return Err(anyhow!(t!("err.enterServerName")).into());
    }
    let base = state.servers_dir();
    let cfg = ServerConfig {
        name: req.name.trim().to_string(),
        mc_version: req.mc_version,
        loader: req.loader,
        loader_version: req.loader_version.filter(|v| !v.is_empty()),
        memory_mb: req
            .memory_mb
            .unwrap_or(if req.loader == LoaderKind::Vanilla { 2048 } else { 4096 }),
        icon: req.icon.unwrap_or_else(|| "grass".into()),
        ..Default::default()
    };
    let id = servers::create(&base, cfg)?;
    install::spawn_install(app, id.clone(), install::Job::Fresh);
    Ok(server_info(&state, &base, &id, None)?)
}

#[tauri::command]
pub fn reinstall_server(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    if state.runner.is_running(&id) {
        return Err(anyhow!(t!("err.stopServerFirst")).into());
    }
    if state.installing.lock().unwrap().contains(&id) {
        return Err(anyhow!(t!("err.installRunning")).into());
    }
    servers::load(&state.servers_dir(), &id)?;
    install::spawn_install(app, id, install::Job::Fresh);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerPatch {
    pub name: Option<String>,
    pub memory_mb: Option<u32>,
    /// Empty string means automatic selection.
    pub java_path: Option<String>,
    pub jvm_args: Option<String>,
    pub icon: Option<String>,
    /// -Xms in MB; 0 means automatic.
    pub min_memory_mb: Option<u32>,
    /// -XX:PermSize in MB; 0 means not set.
    pub perm_gen_mb: Option<u32>,
    pub server_args: Option<String>,
    pub env_vars: Option<String>,
    pub pre_launch: Option<String>,
    pub wrapper: Option<String>,
    pub post_exit: Option<String>,
    pub auto_restart: Option<bool>,
    /// server-port in server.properties.
    pub port: Option<u16>,
}

#[tauri::command]
pub fn update_server(state: State<'_, AppState>, id: String, patch: ServerPatch) -> CmdResult<ServerInfo> {
    let base = state.servers_dir();
    let mut cfg = servers::load(&base, &id)?;
    if let Some(n) = patch.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
        cfg.name = n;
    }
    if let Some(m) = patch.memory_mb {
        cfg.memory_mb = m.clamp(512, 65536);
    }
    if let Some(j) = patch.java_path {
        cfg.java_path = Some(j.trim().to_string()).filter(|j| !j.is_empty());
    }
    if let Some(a) = patch.jvm_args {
        cfg.jvm_args = a;
    }
    if let Some(i) = patch.icon {
        cfg.icon = i;
    }
    if let Some(m) = patch.min_memory_mb {
        cfg.min_memory_mb = (m > 0).then_some(m.clamp(128, 65536));
    }
    if let Some(p) = patch.perm_gen_mb {
        cfg.perm_gen_mb = (p > 0).then_some(p.clamp(32, 4096));
    }
    for (field, value) in [
        (&mut cfg.server_args, patch.server_args),
        (&mut cfg.env_vars, patch.env_vars),
        (&mut cfg.pre_launch, patch.pre_launch),
        (&mut cfg.wrapper, patch.wrapper),
        (&mut cfg.post_exit, patch.post_exit),
    ] {
        if let Some(v) = value {
            *field = v.trim().to_string();
        }
    }
    if let Some(r) = patch.auto_restart {
        cfg.auto_restart = r;
    }
    if let Some(port) = patch.port.filter(|p| *p > 0) {
        servers::write_properties(&servers::server_path(&base, &id), &[("server-port".into(), port.to_string())])?;
    }
    servers::save(&base, &id, &cfg)?;
    Ok(server_info(&state, &base, &id, local_ip().as_deref())?)
}

#[tauri::command]
pub fn delete_server(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    if state.runner.is_running(&id) {
        return Err(anyhow!(t!("err.stopServerFirst")).into());
    }
    if id.contains(['/', '\\']) || id.contains("..") || id.is_empty() {
        return Err(anyhow!(t!("err.invalidId")).into());
    }
    let root = servers::server_root(&state.servers_dir(), &id);
    if !root.join(servers::CONFIG_FILE).is_file() {
        return Err(anyhow!(t!("err.serverNotFound")).into());
    }
    // Move to the recycle bin so an accidentally deleted world can be restored.
    trash::delete(&root).map_err(|e| anyhow!(t!("err.deleteFailed", error = e)))?;
    state.runner.clear_log(&id);
    Ok(())
}

// ---------- running ----------

#[tauri::command]
pub async fn start_server(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.runner.reset_restarts(&id);
    launch_server(app, id).await?;
    Ok(())
}

/// Java for a server: the one chosen by the user, or a suitable one (downloaded if needed).
/// Also returns its major version when known.
async fn resolve_java(
    state: &AppState,
    app: &AppHandle,
    id: &str,
    cfg: &ServerConfig,
) -> anyhow::Result<(PathBuf, Option<u32>)> {
    if let Some(custom) = cfg.java_path.as_deref().filter(|j| !j.trim().is_empty()) {
        let path = PathBuf::from(custom);
        let probe = path.clone();
        let runtime = tokio::task::spawn_blocking(move || java::runtime_at(&probe)).await?;
        return match runtime {
            Some(r) => Ok((PathBuf::from(r.path), Some(r.major))),
            None => bail!(t!("launch.javaMissing", path = custom)),
        };
    }
    let major = match cfg.java_major {
        Some(m) => m,
        None => mojang::version_info(state, &cfg.mc_version).await?.java_major,
    };
    let path = java::ensure(state, major, &Progress::new(app.clone(), id.to_string())).await?;
    Ok((path, Some(major)))
}

/// Start a server: pre-launch command, the process itself, and on exit the post-exit
/// command and the automatic restart. Boxed because the restart calls it again.
fn launch_server(app: AppHandle, id: String) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send>> {
    Box::pin(async move {
        let state = app.state::<AppState>();
        let base = state.servers_dir();
        let cfg = servers::load(&base, &id)?;
        if state.installing.lock().unwrap().contains(&id) {
            return Err(anyhow!(t!("err.stillInstalling")).into());
        }
        if !cfg.installed {
            return Err(anyhow!(t!("err.notInstalled")).into());
        }
        let dir = servers::server_path(&base, &id);
        if !servers::eula_accepted(&dir) {
            return Err(anyhow!("EULA_REQUIRED").into());
        }
        if state.runner.is_running(&id) {
            bail!(t!("runner.alreadyRunning"));
        }
        let (java, java_major) = resolve_java(&state, &app, &id, &cfg).await?;
        check_port(&state, &base, &id, &dir)?;
        let (program, args) = launch::command_line(&cfg, &java, java_major, loaders::detect_launch(&dir)?);
        let vars = launch::variables(&id, &cfg, &dir, &java, port_of(&dir));
        let env = launch::env_vars(&cfg.env_vars);
        if !cfg.pre_launch.trim().is_empty() {
            let code = launch::run_hook(&state.runner, &app, &id, HookKind::PreLaunch, &cfg.pre_launch, &vars, &env, &dir).await?;
            if code != Some(0) {
                bail!(t!("launch.preLaunchFailed", code = code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())));
            }
        }
        let on_exit = {
            let (app, id, dir, env) = (app.clone(), id.clone(), dir.clone(), env.clone());
            let (post_exit, auto_restart) = (cfg.post_exit.clone(), cfg.auto_restart);
            Box::new(move |info: ExitInfo| {
                tauri::async_runtime::spawn(after_exit(app, id, dir, vars, env, post_exit, auto_restart, info));
            })
        };
        state.runner.start(
            app.clone(),
            id,
            StartSpec { program, args, cwd: dir, env, on_exit: Some(on_exit) },
        )?;
        Ok(())
    })
}

/// After the server process has exited: post-exit command, then the automatic restart.
async fn after_exit(
    app: AppHandle,
    id: String,
    dir: PathBuf,
    mut vars: Vec<(String, String)>,
    env: Vec<(String, String)>,
    post_exit: String,
    auto_restart: bool,
    info: ExitInfo,
) {
    let state = app.state::<AppState>();
    let log = |line: String| state.runner.log(&app, &id, format!("{} {line}", t!("log.tag")));
    if !post_exit.trim().is_empty() {
        let code = info.code.map(|c| c.to_string()).unwrap_or_default();
        vars.push(("INST_EXIT_CODE".into(), code));
        if let Err(e) = launch::run_hook(&state.runner, &app, &id, HookKind::PostExit, &post_exit, &vars, &env, &dir).await {
            log(format!("{e:#}"));
        }
    }
    if !(auto_restart && info.unexpected) {
        return;
    }
    let Some(n) = state.runner.allow_restart(&id) else {
        log(t!("launch.restartGaveUp", max = MAX_RESTARTS));
        return;
    };
    const DELAY: u64 = 10;
    log(t!("launch.restarting", seconds = DELAY, n = n, max = MAX_RESTARTS));
    tokio::time::sleep(std::time::Duration::from_secs(DELAY)).await;
    if let Err(e) = launch_server(app.clone(), id.clone()).await {
        log(t!("launch.restartFailed", error = format!("{e:#}")));
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPreview {
    /// Java that will be used; None when it still has to be downloaded.
    pub java: Option<String>,
    pub java_version: Option<String>,
    /// Java chosen automatically (not set by the user).
    pub java_auto: bool,
    pub java_required: Option<u32>,
    /// The full command line, when the server is installed.
    pub command: Option<String>,
    pub error: Option<String>,
}

/// What the launch will look like with the saved settings (nothing is downloaded or started).
#[tauri::command]
pub async fn launch_preview(state: State<'_, AppState>, id: String) -> CmdResult<LaunchPreview> {
    let base = state.servers_dir();
    let cfg = servers::load(&base, &id)?;
    let dir = servers::server_path(&base, &id);
    let custom = cfg.java_path.clone().filter(|j| !j.trim().is_empty());
    let required = cfg.java_major;
    let prism = state.prism_root();
    let java_dir = state.java_dir();
    let custom_probe = custom.clone();
    let runtime = tokio::task::spawn_blocking(move || match custom_probe {
        Some(p) => java::runtime_at(Path::new(&p)),
        None => required.and_then(|m| java::pick(&java::discover(prism.as_deref(), &java_dir), m)),
    })
    .await?;
    let mut error = None;
    if custom.is_some() && runtime.is_none() {
        error = Some(t!("launch.javaMissing", path = custom.clone().unwrap_or_default()));
    }
    let java_path = runtime
        .as_ref()
        .map(|r| PathBuf::from(&r.path))
        .or_else(|| custom.as_ref().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(crate::util::java_exe_name()));
    let major = runtime.as_ref().map(|r| r.major).or(required);
    let command = match loaders::detect_launch(&dir) {
        Ok(launch) => {
            let (program, args) = launch::command_line(&cfg, &java_path, major, launch);
            Some(launch::display(&program, &args))
        }
        Err(e) => {
            error.get_or_insert(format!("{e:#}"));
            None
        }
    };
    Ok(LaunchPreview {
        java: runtime.as_ref().map(|r| r.path.clone()),
        java_version: runtime.map(|r| r.version),
        java_auto: custom.is_none(),
        java_required: required,
        command,
        error,
    })
}

/// Check a Java picked by the user (a java/javaw file).
#[tauri::command]
pub async fn check_java(path: String) -> CmdResult<java::JavaRuntime> {
    let probe = path.clone();
    tokio::task::spawn_blocking(move || java::runtime_at(Path::new(&probe)))
        .await?
        .ok_or_else(|| anyhow!(t!("launch.notJava", path = path)).into())
}

fn port_of(dir: &Path) -> u16 {
    servers::get_property(dir, "server-port")
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or(25565)
}

/// Refuse to start when the server's port is taken, since Minecraft would crash on it.
/// The error is "PORT_BUSY:<port>:<suggested free port>:<name of the launcher server holding it, or empty>";
/// the UI turns it into a dialog that offers to switch the port.
fn check_port(st: &AppState, base: &Path, id: &str, dir: &Path) -> anyhow::Result<()> {
    let port = port_of(dir);
    let owner = st
        .runner
        .running_ids()
        .into_iter()
        .filter(|other| other != id)
        .find(|other| port_of(&servers::server_path(base, other)) == port)
        .map(|other| servers::load(base, &other).map(|c| c.name).unwrap_or(other));
    if owner.is_none() && !crate::util::port_busy(port) {
        return Ok(());
    }
    // Suggest a port that no other launcher server is configured with and that is free right now.
    let configured: Vec<u16> = servers::list_ids(base)
        .iter()
        .filter(|other| *other != id)
        .map(|other| port_of(&servers::server_path(base, other)))
        .collect();
    let suggest = (1..=100u16)
        .filter_map(|d| port.checked_add(d))
        .find(|p| !configured.contains(p) && !crate::util::port_busy(*p))
        .unwrap_or(0);
    Err(anyhow!("PORT_BUSY:{port}:{suggest}:{}", owner.unwrap_or_default()))
}

#[tauri::command]
pub async fn stop_server(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.runner.stop(&app, &id).await?;
    Ok(())
}

#[tauri::command]
pub fn kill_server(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.runner.kill_by_user(&id);
    Ok(())
}

#[tauri::command]
pub async fn send_command(app: AppHandle, state: State<'_, AppState>, id: String, command: String) -> CmdResult<()> {
    let command = command.trim().trim_start_matches('/').to_string();
    if command.is_empty() {
        return Ok(());
    }
    state.runner.log(&app, &id, format!("> {command}"));
    state.runner.send(&id, &command).await?;
    Ok(())
}

#[tauri::command]
pub fn get_log(state: State<'_, AppState>, id: String) -> Vec<String> {
    state.runner.get_log(&id)
}

#[tauri::command]
pub fn accept_eula(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    servers::accept_eula(&servers::server_path(&state.servers_dir(), &id))?;
    Ok(())
}

#[tauri::command]
pub async fn stop_all_and_exit(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    state.runner.stop_all(&app).await;
    for _ in 0..180 {
        if !state.runner.any_running() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    state.runner.kill_all();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    app.exit(0);
    Ok(())
}

// ---------- server settings ----------

#[tauri::command]
pub fn get_properties(state: State<'_, AppState>, id: String) -> Vec<(String, String)> {
    servers::read_properties(&servers::server_path(&state.servers_dir(), &id))
}

#[tauri::command]
pub fn set_properties(state: State<'_, AppState>, id: String, values: Vec<(String, String)>) -> CmdResult<()> {
    for (k, _) in &values {
        if k.is_empty() || k.contains(['=', ':', '\n', '#']) {
            return Err(anyhow!(t!("err.invalidKey", key = k)).into());
        }
    }
    servers::write_properties(&servers::server_path(&state.servers_dir(), &id), &values)?;
    Ok(())
}

// ---------- icon ----------

#[tauri::command]
pub async fn set_server_icon(state: State<'_, AppState>, id: String, path: String) -> CmdResult<ServerInfo> {
    let base = state.servers_dir();
    let (b, i) = (base.clone(), id.clone());
    tokio::task::spawn_blocking(move || servers::set_custom_icon(&b, &i, Path::new(&path))).await??;
    Ok(server_info(&state, &base, &id, local_ip().as_deref())?)
}

// ---------- worlds ----------

#[tauri::command]
pub fn list_worlds(state: State<'_, AppState>, id: String) -> Vec<servers::WorldInfo> {
    servers::list_worlds(&servers::server_path(&state.servers_dir(), &id))
}

#[tauri::command]
pub fn select_world(state: State<'_, AppState>, id: String, name: String, seed: Option<String>) -> CmdResult<String> {
    if state.runner.is_running(&id) {
        return Err(anyhow!(t!("err.stopToChangeWorld")).into());
    }
    let dir = servers::server_path(&state.servers_dir(), &id);
    Ok(servers::select_world(&dir, &name, seed.as_deref())?)
}

// ---------- mods ----------

#[tauri::command]
pub async fn list_mods(state: State<'_, AppState>, id: String) -> CmdResult<Vec<ModEntry>> {
    let dir = servers::server_path(&state.servers_dir(), &id);
    Ok(tokio::task::spawn_blocking(move || servers::list_mods(&dir)).await?)
}

#[tauri::command]
pub fn set_mod_enabled(state: State<'_, AppState>, id: String, file: String, enabled: bool) -> CmdResult<String> {
    Ok(servers::set_mod_enabled(&servers::server_path(&state.servers_dir(), &id), &file, enabled)?)
}

#[tauri::command]
pub fn delete_mod(state: State<'_, AppState>, id: String, file: String) -> CmdResult<()> {
    Ok(servers::remove_mod(&servers::server_path(&state.servers_dir(), &id), &file)?)
}

#[tauri::command]
pub fn add_mods(state: State<'_, AppState>, id: String, files: Vec<String>) -> CmdResult<usize> {
    Ok(servers::add_mods(&servers::server_path(&state.servers_dir(), &id), &files)?)
}

/// The server's Minecraft version and loader, its folders, and the CurseForge key.
fn mod_context(state: &AppState, id: &str) -> anyhow::Result<(modsource::Target, PathBuf, PathBuf, Option<String>)> {
    let base = state.servers_dir();
    let cfg = servers::load(&base, id)?;
    let key = state.settings.lock().unwrap().curseforge_api_key.clone();
    let mods = modsource::mods_dir(&servers::server_path(&base, id));
    let target = modsource::Target { mc: cfg.mc_version, loader: cfg.loader, loader_version: cfg.loader_version };
    Ok((target, servers::server_root(&base, id), mods, key))
}

#[tauri::command]
pub async fn mod_search(
    state: State<'_, AppState>,
    id: String,
    source: Source,
    query: String,
    offset: u32,
) -> CmdResult<modsource::SearchPage> {
    let (target, _, _, key) = mod_context(&state, &id)?;
    Ok(modsource::search(&state.http, source, key.as_deref(), &target, &query, offset).await?)
}

/// Keys ("modrinth:<id>", "curseforge:<id>") of the projects the server already has.
#[tauri::command]
pub async fn mod_installed(state: State<'_, AppState>, id: String) -> CmdResult<Vec<String>> {
    let (_, root, mods, _) = mod_context(&state, &id)?;
    modsource::prune_index(&root, &mods);
    Ok(modsource::installed(&state.http, &root, &mods).await.into_iter().collect())
}

#[tauri::command]
pub async fn mod_install(
    state: State<'_, AppState>,
    id: String,
    source: Source,
    project: String,
    version: Option<String>,
) -> CmdResult<modsource::InstallResult> {
    let (target, root, mods, key) = mod_context(&state, &id)?;
    let present = modsource::installed(&state.http, &root, &mods).await;
    let version = version.as_deref().filter(|v| !v.is_empty());
    Ok(modsource::install(&state.http, source, key.as_deref(), &target, &project, version, &root, &mods, present).await?)
}

// ---------- versions ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McVersion {
    pub id: String,
    pub kind: String,
}

#[tauri::command]
pub async fn mc_versions(state: State<'_, AppState>, snapshots: bool) -> CmdResult<Vec<McVersion>> {
    let m = mojang::manifest(&state).await?;
    Ok(m.versions
        .into_iter()
        .filter(|v| v.kind == "release" || (snapshots && v.kind == "snapshot"))
        .map(|v| McVersion { id: v.id, kind: v.kind })
        .collect())
}

#[tauri::command]
pub async fn loader_versions(state: State<'_, AppState>, loader: LoaderKind, mc: String) -> CmdResult<LoaderVersions> {
    Ok(loaders::versions(&state.http, loader, &mc).await?)
}

// ---------- launcher settings, Prism, Java ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(flatten)]
    pub settings: Settings,
    pub effective_servers_dir: String,
    pub prism_found: Option<String>,
    pub prism_detected_by: Option<String>,
    /// Set in portable mode: the folder that holds everything.
    pub portable_dir: Option<String>,
}

fn settings_view(state: &AppState) -> SettingsView {
    let s = state.settings.lock().unwrap().clone();
    let found = prism::detect(settings::prism_path(&s).as_deref());
    SettingsView {
        effective_servers_dir: settings::servers_dir(&s).to_string_lossy().to_string(),
        prism_found: found.as_ref().map(|(p, _)| p.to_string_lossy().to_string()),
        prism_detected_by: found.map(|(_, how)| how.to_string()),
        portable_dir: settings::portable_root().map(|p| p.to_string_lossy().to_string()),
        settings: s,
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> SettingsView {
    settings_view(&state)
}

#[tauri::command]
pub fn save_settings(state: State<'_, AppState>, settings: Settings) -> CmdResult<SettingsView> {
    let settings = settings.for_storage();
    settings.save(&state.settings_path())?;
    crate::i18n::set_language(settings.language.as_deref());
    *state.settings.lock().unwrap() = settings;
    Ok(settings_view(&state))
}

#[tauri::command]
pub async fn list_java(state: State<'_, AppState>) -> CmdResult<Vec<java::JavaRuntime>> {
    let prism = state.prism_root();
    let dir = state.java_dir();
    Ok(tokio::task::spawn_blocking(move || java::discover(prism.as_deref(), &dir)).await?)
}

fn prism_root_or_err(state: &AppState) -> anyhow::Result<PathBuf> {
    state
        .prism_root()
        .ok_or_else(|| anyhow!(t!("err.prismNotFound")))
}

#[tauri::command]
pub fn prism_instances(state: State<'_, AppState>) -> CmdResult<Vec<prism::InstanceInfo>> {
    Ok(prism::list_instances(&prism_root_or_err(&state)?))
}

#[tauri::command]
pub async fn prism_analyze(state: State<'_, AppState>, instance: String) -> CmdResult<prism::Analysis> {
    let root = prism_root_or_err(&state)?;
    Ok(prism::analyze(&state.http, &root, &instance).await?)
}

#[tauri::command]
pub fn prism_import(app: AppHandle, state: State<'_, AppState>, req: prism::ImportRequest) -> CmdResult<ServerInfo> {
    let root = prism_root_or_err(&state)?;
    let (info, plan) = prism::plan(&root, &req)?;
    let name = if req.name.trim().is_empty() { info.name.clone() } else { req.name.trim().to_string() };
    let base = state.servers_dir();
    let cfg = ServerConfig {
        name,
        mc_version: info.mc_version.clone().unwrap_or_default(),
        loader: info.loader.unwrap_or_default(),
        loader_version: info.loader_version.clone(),
        memory_mb: req.memory_mb.clamp(1024, 65536),
        source: Some(format!("prism:{}", info.id)),
        icon: info.block_icon.clone().unwrap_or_else(|| "chest".into()),
        ..Default::default()
    };
    let id = servers::create(&base, cfg)?;
    // The instance picture becomes the server icon; a broken picture just keeps the block icon.
    if let Some(pic) = &info.icon_file {
        let _ = servers::set_custom_icon(&base, &id, pic);
    }
    install::spawn_install(app, id.clone(), install::Job::Prism(plan));
    Ok(server_info(&state, &base, &id, None)?)
}

// ---------- import of an existing server (folder or zip) ----------

#[tauri::command]
pub async fn server_analyze(path: String) -> CmdResult<server_import::ServerAnalysis> {
    let p = PathBuf::from(path.trim().trim_matches('"'));
    Ok(tokio::task::spawn_blocking(move || server_import::analyze(&p)).await??)
}

#[tauri::command]
pub fn server_import(
    app: AppHandle,
    state: State<'_, AppState>,
    req: server_import::ServerImportRequest,
) -> CmdResult<ServerInfo> {
    let (plan, location) = server_import::plan(&req)?;
    let base = state.servers_dir();
    if let Some(loc) = &location {
        // One folder must not be managed by two servers at once.
        let same = |a: &Path, b: &Path| {
            std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(x, y)| x == y)
        };
        for id in servers::list_ids(&base) {
            if same(&servers::server_path(&base, &id), loc) {
                return Err(anyhow!(t!("err.folderAlreadyAdded", id = id)).into());
            }
        }
    }
    let name = req.name.trim().to_string();
    let cfg = ServerConfig {
        name: if name.is_empty() { t!("server.defaultName") } else { name },
        mc_version: req.mc_version.trim().to_string(),
        loader: req.loader,
        loader_version: req.loader_version.clone().filter(|v| !v.trim().is_empty()),
        memory_mb: req.memory_mb.clamp(1024, 65536),
        jvm_args: req.jvm_args.clone().unwrap_or_default(),
        source: Some(format!("import:{}", req.source.trim())),
        location: location.map(|l| l.to_string_lossy().to_string()),
        icon: "tnt".into(),
        ..Default::default()
    };
    let id = servers::create(&base, cfg)?;
    install::spawn_install(app, id.clone(), install::Job::Server(plan));
    Ok(server_info(&state, &base, &id, None)?)
}

// ---------- open folder / link ----------

#[tauri::command]
pub fn open_server_folder(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let dir = servers::server_path(&state.servers_dir(), &id);
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn open_path(app: AppHandle, path: String) -> CmdResult<()> {
    app.opener().open_path(path, None::<&str>).map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> CmdResult<()> {
    if !url.starts_with("https://") {
        return Err(anyhow!(t!("err.httpsOnly")).into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

/// A newer launcher release, if there is one and checking is on. Network problems are not
/// reported: the check is a background courtesy and quietly tries again later.
#[tauri::command]
pub async fn check_update(state: State<'_, AppState>) -> CmdResult<Option<crate::update::UpdateInfo>> {
    if !state.settings.lock().unwrap().check_updates {
        return Ok(None);
    }
    match crate::update::check(&state.http).await {
        Ok(found) => Ok(found),
        Err(e) => {
            eprintln!("update check: {e:#}");
            Ok(None)
        }
    }
}
