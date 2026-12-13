//! Установка сервера в фоне с сообщениями о ходе работы.

use anyhow::Result;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{java, loaders, mojang, prism, servers, AppState};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct InstallEvent {
    id: String,
    message: String,
    done: bool,
    error: Option<String>,
}

/// Сообщения о ходе установки/запуска конкретного сервера.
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

    /// Только строка статуса (например, проценты загрузки).
    pub fn status(&self, m: impl Into<String>) {
        self.emit(m.into(), false, None);
    }

    /// Только строка в консоли.
    pub fn log(&self, m: impl Into<String>) {
        let st = self.app.state::<AppState>();
        st.runner.log(&self.app, &self.id, m);
    }

    /// Шаг установки: и в консоль, и в статус.
    pub fn msg(&self, m: impl Into<String>) {
        let m = m.into();
        self.log(format!("[Лаунчер] {m}"));
        self.status(m);
    }
}

pub fn spawn_install(app: AppHandle, id: String, import: Option<prism::ImportPlan>) {
    app.state::<AppState>().installing.lock().unwrap().insert(id.clone());
    tauri::async_runtime::spawn(async move {
        let p = Progress::new(app.clone(), id.clone());
        let res = do_install(&app, &id, import, &p).await;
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
                p.log("[Лаунчер] Установка завершена. Сервер готов к запуску!");
                p.emit("Готово".into(), true, None);
            }
            Err(e) => {
                let text = format!("{e:#}");
                p.log(format!("[Лаунчер] ОШИБКА установки: {text}"));
                p.emit("Ошибка".into(), true, Some(text));
            }
        }
    });
}

async fn do_install(
    app: &AppHandle,
    id: &str,
    import: Option<prism::ImportPlan>,
    p: &Progress,
) -> Result<()> {
    let st = app.state::<AppState>();
    let base = st.servers_dir();
    let mut cfg = servers::load(&base, id)?;
    let dir = servers::server_path(&base, id);
    std::fs::create_dir_all(&dir)?;

    let mut prism_java = None;
    if let Some(mut plan) = import {
        prism_java = plan.java.take();
        prism::copy_files(plan, dir.clone(), p.clone()).await?;
    }

    p.msg(format!("Получаю данные о Minecraft {}…", cfg.mc_version));
    let info = mojang::version_info(&st, &cfg.mc_version).await?;
    cfg.java_major = Some(info.java_major);
    // Та же Java, что у инстанса в Prism — если версия подходит.
    if cfg.java_path.is_none() {
        if let Some(j) = prism_java.as_deref().and_then(|j| java::runtime_at(std::path::Path::new(j))) {
            if j.major == info.java_major {
                p.log(format!("Беру Java из настроек инстанса Prism: {}", j.path));
                cfg.java_path = Some(j.path);
            }
        }
    }
    servers::save(&base, id, &cfg)?;

    let java = match cfg.java_path.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(j) => j.into(),
        None => java::ensure(&st, info.java_major, p).await?,
    };

    let lv = loaders::install(
        &st.http,
        cfg.loader,
        &cfg.mc_version,
        cfg.loader_version.as_deref(),
        &info,
        &dir,
        &java,
        p,
    )
    .await?;

    let mut cfg = servers::load(&base, id)?;
    if lv.is_some() {
        cfg.loader_version = lv;
    }
    servers::save(&base, id, &cfg)?;
    servers::write_default_properties(&dir, &cfg)?;
    Ok(())
}
