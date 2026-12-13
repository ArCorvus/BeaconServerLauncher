//! Background server installation with progress reporting.

use anyhow::Result;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{java, loaders, mojang, prism, server_import, servers, AppState};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct InstallEvent {
    id: String,
    message: String,
    done: bool,
    error: Option<String>,
}

/// Progress messages for installing/starting a particular server.
#[derive(Clone)]
pub struct Progress {
    app: AppHandle,
    id: String,
}

impl Progress {
    pub fn new(app: AppHandle, id: String) -> Self {
        Self { app, id }
    }

    fn emit(&self, message: String, done: bool, error: Option<String>) {
        let _ = self.app.emit(
            "install-progress",
            InstallEvent { id: self.id.clone(), message, done, error },
        );
    }

    /// Status line only (e.g. download percentage).
    pub fn status(&self, m: impl Into<String>) {
        self.emit(m.into(), false, None);
    }

    /// Console line only.
    pub fn log(&self, m: impl Into<String>) {
        let st = self.app.state::<AppState>();
        st.runner.log(&self.app, &self.id, m);
    }

    /// Installation step: both to the console and to the status line.
    pub fn msg(&self, m: impl Into<String>) {
        let m = m.into();
        self.log(format!("{} {m}", t!("log.tag")));
        self.status(m);
    }
}

/// What to do before installing the loader.
pub enum Job {
    /// New server or reinstall: just install the loader.
    Fresh,
    /// Copy mods, folders and the world from a Prism instance.
    Prism(prism::ImportPlan),
    /// Copy/extract an existing server; skip the loader install when it is already complete.
    Server(server_import::Plan),
}

pub fn spawn_install(app: AppHandle, id: String, job: Job) {
    app.state::<AppState>().installing.lock().unwrap().insert(id.clone());
    tauri::async_runtime::spawn(async move {
        let p = Progress::new(app.clone(), id.clone());
        let res = do_install(&app, &id, job, &p).await;
        let st = app.state::<AppState>();
        let base = st.servers_dir();
        if let Ok(mut cfg) = servers::load(&base, &id) {
            match &res {
                Ok(()) => {
                    cfg.installed = true;
                    cfg.install_error = None;
                }
                Err(e) => cfg.install_error = Some(format!("{e:#}")),
            }
            let _ = servers::save(&base, &id, &cfg);
        }
        st.installing.lock().unwrap().remove(&id);
        match res {
            Ok(()) => {
                p.log(format!("{} {}", t!("log.tag"), t!("install.done")));
                p.emit(t!("install.doneShort"), true, None);
            }
            Err(e) => {
                let text = format!("{e:#}");
                p.log(format!("{} {}", t!("log.tag"), t!("install.failed", error = text)));
                p.emit(t!("install.failedShort"), true, Some(text));
            }
        }
    });
}

async fn do_install(
    app: &AppHandle,
    id: &str,
    job: Job,
    p: &Progress,
) -> Result<()> {
    let st = app.state::<AppState>();
    let base = st.servers_dir();
    let mut cfg = servers::load(&base, id)?;
    let dir = servers::server_path(&base, id);
    std::fs::create_dir_all(&dir)?;

    let mut prism_java = None;
    let mut skip_loader = false;
    match job {
        Job::Fresh => {}
        Job::Prism(mut plan) => {
            prism_java = plan.java.take();
            prism::copy_files(plan, dir.clone(), p.clone()).await?;
        }
        Job::Server(plan) => {
            server_import::materialize(plan, dir.clone(), p.clone()).await?;
            if servers::adopt_server_icon(&base, id) {
                cfg.icon = servers::CUSTOM_ICON.into();
            }
            skip_loader = loaders::launch_ready(&dir);
            if skip_loader {
                p.msg(t!("install.filesReady"));
            }
        }
    }

    p.msg(t!("install.fetchingMc", version = cfg.mc_version));
    let info = mojang::version_info(&st, &cfg.mc_version).await?;
    cfg.java_major = Some(info.java_major);
    // Reuse the Java of the Prism instance if its version matches.
    if cfg.java_path.is_none() {
        if let Some(j) = prism_java.as_deref().and_then(|j| java::runtime_at(std::path::Path::new(j))) {
            if j.major == info.java_major {
                p.log(t!("install.prismJava", path = j.path));
                cfg.java_path = Some(j.path);
            }
        }
    }
    servers::save(&base, id, &cfg)?;

    let java = match cfg.java_path.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(j) => j.into(),
        None => java::ensure(&st, info.java_major, p).await?,
    };

    let lv = if skip_loader {
        None
    } else {
        loaders::install(
            &st.http,
            cfg.loader,
            &cfg.mc_version,
            cfg.loader_version.as_deref(),
            &info,
            &dir,
            &java,
            p,
        )
        .await?
    };

    let mut cfg = servers::load(&base, id)?;
    if lv.is_some() {
        cfg.loader_version = lv;
    }
    servers::save(&base, id, &cfg)?;
    servers::write_default_properties(&dir, &cfg)?;
    Ok(())
}
