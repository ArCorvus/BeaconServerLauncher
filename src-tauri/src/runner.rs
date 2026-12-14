//! Running servers: java process, console, status, players, stopping.

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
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
    /// The server apparently broke during startup (line from the log).
    problem: Option<String>,
    /// Plain-language explanation of the problem, when the cause is known.
    hint: Option<String>,
    /// The server thread has died; the process is being watched so it can be closed if it hangs.
    crashed: bool,
    last_line: Instant,
    /// The user asked to stop or kill the server (no automatic restart then).
    stop_requested: bool,
    /// The server has finished starting at least once.
    was_running: bool,
}

/// How a server process ended.
pub struct ExitInfo {
    pub code: Option<i32>,
    /// It ended by itself after a successful start (crash), not on the user's request.
    pub unexpected: bool,
}

/// Everything needed to start a server process.
pub struct StartSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Called once the process has exited.
    pub on_exit: Option<Box<dyn FnOnce(ExitInfo) + Send>>,
}

/// Automatic restarts: at most this many…
pub const MAX_RESTARTS: usize = 3;
/// …within this time.
const RESTART_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Current server state.
pub struct Snapshot {
    pub status: Status,
    pub players: Vec<String>,
    pub problem: Option<String>,
    pub hint: Option<String>,
}

/// Log lines after which the server usually fails to start or hangs.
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
    "FAILED TO BIND TO PORT",
];

/// Lines (from the main or server thread) after which the server is dead for sure.
/// Mods often leave non-daemon threads behind, so the java process may hang instead of exiting.
const CRASH_MARKERS: &[&str] = &[
    "Encountered an unexpected exception",
    "This crash report has been saved to",
    "Failed to start the minecraft server",
];

/// After a crash, close the process once it has been silent this long…
const CRASH_SILENCE: Duration = Duration::from_secs(20);
/// …or this long after the crash at the latest.
const CRASH_MAX_WAIT: Duration = Duration::from_secs(180);


#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StatusEvent {
    pub id: String,
    pub status: Status,
    pub players: Vec<String>,
    pub exit_code: Option<i32>,
    pub problem: Option<String>,
    pub hint: Option<String>,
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
    /// Times of recent automatic restarts per server.
    restarts: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl Runner {
    /// Append a line to the server console and send it to the UI.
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
                hint: p.hint.clone(),
            },
            None => Snapshot { status: Status::Stopped, players: vec![], problem: None, hint: None },
        }
    }

    pub fn any_running(&self) -> bool {
        !self.procs.lock().unwrap().is_empty()
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.procs.lock().unwrap().contains_key(id)
    }

    pub fn running_ids(&self) -> Vec<String> {
        self.procs.lock().unwrap().keys().cloned().collect()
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
                hint: s.hint,
            },
        );
    }

    fn set_status(&self, app: &AppHandle, id: &str, st: Status) {
        if let Some(p) = self.procs.lock().unwrap().get_mut(id) {
            p.status = st;
        }
        self.emit_status(app, id);
    }

    /// Register an automatic restart; returns its number, or None when the limit is reached.
    pub fn allow_restart(&self, id: &str) -> Option<usize> {
        let mut all = self.restarts.lock().unwrap();
        let times = all.entry(id.to_string()).or_default();
        times.retain(|t| t.elapsed() < RESTART_WINDOW);
        if times.len() >= MAX_RESTARTS {
            return None;
        }
        times.push(Instant::now());
        Some(times.len())
    }

    /// A start by the user resets the automatic restart counter.
    pub fn reset_restarts(&self, id: &str) {
        self.restarts.lock().unwrap().remove(id);
    }

    pub fn start(&self, app: AppHandle, id: String, spec: StartSpec) -> Result<()> {
        if self.is_running(&id) {
            bail!(t!("runner.alreadyRunning"));
        }
        let StartSpec { program, args, cwd, env, on_exit } = spec;
        let mut cmd = Command::new(&program);
        cmd.args(&args)
            .envs(env)
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        self.log(
            &app,
            &id,
            format!("{} {}", t!("log.tag"), t!("runner.launch", cmd = crate::launch::display(&program, &args))),
        );
        let mut child = cmd
            .spawn()
            .with_context(|| t!("runner.javaStartFailed", path = program.display()))?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
        let stderr = child.stderr.take().ok_or_else(|| anyhow!("no stderr"))?;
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
                hint: None,
                crashed: false,
                last_line: Instant::now(),
                stop_requested: false,
                was_running: false,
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
            // Keep the reason of a failed start in the final event so the UI can explain it.
            let last = me.procs.lock().unwrap().remove(&id);
            let unexpected = last
                .as_ref()
                .is_some_and(|p| !p.stop_requested && p.was_running && (code != Some(0) || p.crashed));
            let (problem, hint) = last.map(|p| (p.problem, p.hint)).unwrap_or_default();
            me.log(
                &app,
                &id,
                format!(
                    "{} {}",
                    t!("log.tag"),
                    t!("runner.stopped", code = code.map(|c| c.to_string()).unwrap_or_else(|| "?".into()))
                ),
            );
            let _ = app.emit(
                "server-status",
                StatusEvent { id, status: Status::Stopped, players: vec![], exit_code: code, problem, hint },
            );
            if let Some(f) = on_exit {
                f(ExitInfo { code, unexpected });
            }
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

    /// Parse log lines: server ready, player joined/left.
    fn on_line(&self, app: &AppHandle, id: &str, line: &str) {
        let msg = line.rsplit_once("]: ").map(|(_, m)| m).unwrap_or(line).trim();
        let mut changed = false;
        let mut crashed = None;
        if let Some(p) = self.procs.lock().unwrap().get_mut(id) {
            p.last_line = Instant::now();
            if !p.crashed
                && (line.contains("Server thread/") || line.contains("main/"))
                && CRASH_MARKERS.iter().any(|m| line.contains(m))
            {
                p.crashed = true;
                crashed = Some(p.generation);
            }
            if p.status == Status::Starting && msg.starts_with("Done (") {
                p.status = Status::Running;
                p.was_running = true;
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
                if line.contains("FAILED TO BIND TO PORT") {
                    p.hint = Some(t!("runner.portHint"));
                }
                changed = true;
            }
        }
        if changed {
            self.emit_status(app, id);
        }
        if let Some(generation) = crashed {
            self.watch_crashed(app.clone(), id.to_string(), generation);
        }
    }

    /// The server has crashed: wait for the process to exit by itself, close it if it hangs.
    fn watch_crashed(&self, app: AppHandle, id: String, generation: u64) {
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            let since = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                let silent = match me.procs.lock().unwrap().get(&id) {
                    Some(p) if p.generation == generation => p.last_line.elapsed(),
                    _ => return,
                };
                if silent >= CRASH_SILENCE || since.elapsed() >= CRASH_MAX_WAIT {
                    break;
                }
            }
            me.log(&app, &id, format!("{} {}", t!("log.tag"), t!("runner.hungKill")));
            me.kill(&id);
        });
    }

    pub async fn send(&self, id: &str, command: &str) -> Result<()> {
        let stdin = self
            .procs
            .lock()
            .unwrap()
            .get(id)
            .map(|p| p.stdin.clone())
            .ok_or_else(|| anyhow!(t!("runner.notRunning")))?;
        let mut s = stdin.lock().await;
        s.write_all(format!("{command}\n").as_bytes()).await?;
        s.flush().await?;
        Ok(())
    }

    /// Graceful stop (the stop command); forced after 2 minutes.
    pub async fn stop(&self, app: &AppHandle, id: &str) -> Result<()> {
        let generation = match self.procs.lock().unwrap().get_mut(id) {
            Some(p) => {
                p.stop_requested = true;
                p.generation
            }
            None => return Ok(()),
        };
        self.set_status(app, id, Status::Stopping);
        self.log(app, id, format!("{} {}", t!("log.tag"), t!("runner.stopping")));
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

    /// Forced stop asked by the user (no automatic restart afterwards).
    pub fn kill_by_user(&self, id: &str) {
        if let Some(p) = self.procs.lock().unwrap().get_mut(id) {
            p.stop_requested = true;
        }
        self.kill(id);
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
            self.kill_by_user(&id);
        }
    }
}
