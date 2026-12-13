//! Запуск серверов: процесс java, консоль, статус, игроки, остановка.

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::oneshot;

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Stopped,
    Starting,
    Running,
    Stopping,
}

struct Proc {
    generation: u64,
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    status: Status,
    kill: Option<oneshot::Sender<()>>,
    players: BTreeSet<String>,
    /// Похоже, сервер сломался при запуске (строка из лога).
    problem: Option<String>,
}

/// Текущее состояние сервера.
pub struct Snapshot {
    pub status: Status,
    pub players: Vec<String>,
    pub problem: Option<String>,
}

/// Строки лога, после которых сервер обычно не запускается или зависает.
const FATAL_MARKERS: &[&str] = &[
    "Caught exception in thread",
    "Exception generating new chunk",
    "Encountered an unexpected exception",
    "Failed to start the minecraft server",
    "This crash report has been saved to",
    "Crash report saved to",
    "Incompatible mods found",
    "Mod resolution failed",
    "OutOfMemoryError",
];

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StatusEvent {
    pub id: String,
    pub status: Status,
    pub players: Vec<String>,
    pub exit_code: Option<i32>,
    pub problem: Option<String>,
}

#[derive(Serialize, Clone)]
struct LogEvent<'a> {
    id: &'a str,
    line: &'a str,
}

const MAX_LOG: usize = 5000;

#[derive(Clone, Default)]
pub struct Runner {
    procs: Arc<Mutex<HashMap<String, Proc>>>,
    logs: Arc<Mutex<HashMap<String, VecDeque<String>>>>,
    generation: Arc<AtomicU64>,
}

impl Runner {
    /// Добавить строку в консоль сервера и отправить её в интерфейс.
    pub fn log(&self, app: &AppHandle, id: &str, line: impl Into<String>) {
        let line = line.into();
        {
            let mut logs = self.logs.lock().unwrap();
            let q = logs.entry(id.to_string()).or_default();
            q.push_back(line.clone());
            while q.len() > MAX_LOG {
                q.pop_front();
            }
        }
        let _ = app.emit("server-log", LogEvent { id, line: &line });
    }

    pub fn get_log(&self, id: &str) -> Vec<String> {
        self.logs
            .lock()
            .unwrap()
            .get(id)
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_log(&self, id: &str) {
        self.logs.lock().unwrap().remove(id);
    }

    pub fn status(&self, id: &str) -> Snapshot {
        match self.procs.lock().unwrap().get(id) {
            Some(p) => Snapshot {
                status: p.status,
                players: p.players.iter().cloned().collect(),
                problem: p.problem.clone(),
            },
            None => Snapshot { status: Status::Stopped, players: vec![], problem: None },
        }
    }

    pub fn any_running(&self) -> bool {
        !self.procs.lock().unwrap().is_empty()
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.procs.lock().unwrap().contains_key(id)
    }

    fn emit_status(&self, app: &AppHandle, id: &str) {
        let s = self.status(id);
        let _ = app.emit(
            "server-status",
            StatusEvent {
                id: id.to_string(),
                status: s.status,
                players: s.players,
                exit_code: None,
                problem: s.problem,
            },
        );
    }

    fn set_status(&self, app: &AppHandle, id: &str, st: Status) {
        if let Some(p) = self.procs.lock().unwrap().get_mut(id) {
            p.status = st;
        }
        self.emit_status(app, id);
    }

    pub fn start(
        &self,
        app: AppHandle,
        id: String,
        java: PathBuf,
        args: Vec<String>,
        cwd: PathBuf,
    ) -> Result<()> {
        if self.is_running(&id) {
            bail!("Сервер уже запущен");
        }
        let mut cmd = Command::new(&java);
        cmd.args(&args)
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        self.log(&app, &id, format!("[Лаунчер] Запуск: {} {}", java.display(), args.join(" ")));
        let mut child = cmd
            .spawn()
            .with_context(|| format!("Не удалось запустить Java: {}", java.display()))?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow!("нет stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("нет stdout"))?;
        let stderr = child.stderr.take().ok_or_else(|| anyhow!("нет stderr"))?;
        let (kill_tx, kill_rx) = oneshot::channel::<()>();
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.procs.lock().unwrap().insert(
            id.clone(),
            Proc {
                generation,
                stdin: Arc::new(tokio::sync::Mutex::new(stdin)),
                status: Status::Starting,
                kill: Some(kill_tx),
                players: BTreeSet::new(),
                problem: None,
            },
        );
        self.emit_status(&app, &id);
        self.spawn_reader(app.clone(), id.clone(), stdout);
        self.spawn_reader(app.clone(), id.clone(), stderr);

        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            let waited = tokio::select! {
                r = child.wait() => Some(r),
                _ = kill_rx => None,
            };
            let status = match waited {
                Some(r) => r.ok(),
                None => {
                    let _ = child.kill().await;
                    child.wait().await.ok()
                }
            };
            let code = status.and_then(|s| s.code());
            me.procs.lock().unwrap().remove(&id);
            me.log(
                &app,
                &id,
                format!(
                    "[Лаунчер] Сервер остановлен (код выхода {})",
                    code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())
                ),
            );
            let _ = app.emit(
                "server-status",
                StatusEvent { id, status: Status::Stopped, players: vec![], exit_code: code, problem: None },
            );
        });
        Ok(())
    }

    fn spawn_reader<R: AsyncRead + Unpin + Send + 'static>(&self, app: AppHandle, id: String, r: R) {
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut reader = BufReader::new(r);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf);
                        let line = line.trim_end_matches(['\r', '\n']).to_string();
                        me.on_line(&app, &id, &line);
                        me.log(&app, &id, line);
                    }
                }
            }
        });
    }

    /// Разбор строк лога: сервер готов, игрок зашёл/вышел.
    fn on_line(&self, app: &AppHandle, id: &str, line: &str) {
        let msg = line.rsplit_once("]: ").map(|(_, m)| m).unwrap_or(line).trim();
        let mut changed = false;
        if let Some(p) = self.procs.lock().unwrap().get_mut(id) {
            if p.status == Status::Starting && msg.starts_with("Done (") {
                p.status = Status::Running;
                changed = true;
            } else if let Some(name) = msg.strip_suffix(" joined the game") {
                changed = p.players.insert(name.to_string());
            } else if let Some(name) = msg.strip_suffix(" left the game") {
                changed = p.players.remove(name);
            } else if p.status == Status::Starting
                && p.problem.is_none()
                && FATAL_MARKERS.iter().any(|m| line.contains(m))
            {
                p.problem = Some(line.trim().to_string());
                changed = true;
            }
        }
        if changed {
            self.emit_status(app, id);
        }
    }

    pub async fn send(&self, id: &str, command: &str) -> Result<()> {
        let stdin = self
            .procs
            .lock()
            .unwrap()
            .get(id)
            .map(|p| p.stdin.clone())
            .ok_or_else(|| anyhow!("Сервер не запущен"))?;
        let mut s = stdin.lock().await;
        s.write_all(format!("{command}\n").as_bytes()).await?;
        s.flush().await?;
        Ok(())
    }

    /// Корректная остановка (команда stop), через 2 минуты — принудительно.
    pub async fn stop(&self, app: &AppHandle, id: &str) -> Result<()> {
        let generation = match self.procs.lock().unwrap().get(id) {
            Some(p) => p.generation,
            None => return Ok(()),
        };
        self.set_status(app, id, Status::Stopping);
        self.log(app, id, "[Лаунчер] Останавливаю сервер…");
        self.send(id, "stop").await?;
        let me = self.clone();
        let id = id.to_string();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(120)).await;
            let still = me
                .procs
                .lock()
                .unwrap()
                .get(&id)
                .map(|p| p.generation == generation)
                .unwrap_or(false);
            if still {
                me.kill(&id);
            }
        });
        Ok(())
    }

    pub fn kill(&self, id: &str) {
        if let Some(p) = self.procs.lock().unwrap().get_mut(id) {
            if let Some(tx) = p.kill.take() {
                let _ = tx.send(());
            }
        }
    }

    pub async fn stop_all(&self, app: &AppHandle) {
        let ids: Vec<String> = self.procs.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.stop(app, &id).await;
        }
    }

    pub fn kill_all(&self) {
        let ids: Vec<String> = self.procs.lock().unwrap().keys().cloned().collect();
        for id in ids {
            self.kill(&id);
        }
    }
}
