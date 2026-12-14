//! Launch settings of a server: the java command line, environment variables and
//! custom commands (pre-launch, wrapper, post-exit), in the spirit of Prism Launcher.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;

use crate::runner::Runner;
use crate::servers::ServerConfig;
use crate::util::split_args;

/// Initial heap when the user did not set -Xms.
pub fn default_min_memory(cfg: &ServerConfig) -> u32 {
    cfg.memory_mb.min(1024)
}

/// JVM options built from the settings (memory, PermGen, encoding, extra arguments).
pub fn jvm_args(cfg: &ServerConfig, java_major: Option<u32>) -> Vec<String> {
    let min = cfg
        .min_memory_mb
        .filter(|m| *m > 0)
        .unwrap_or_else(|| default_min_memory(cfg))
        .min(cfg.memory_mb);
    let mut args = vec![format!("-Xmx{}M", cfg.memory_mb), format!("-Xms{min}M")];
    // PermGen exists only up to Java 7; newer Java refuses to start with it.
    if let Some(perm) = cfg.perm_gen_mb.filter(|p| *p > 0) {
        if java_major.is_some_and(|m| m < 8) {
            args.push(format!("-XX:PermSize={perm}M"));
        }
    }
    args.extend(
        [
            "-Dfile.encoding=UTF-8",
            "-Dstdout.encoding=UTF-8",
            "-Dstderr.encoding=UTF-8",
            "-Dsun.stdout.encoding=UTF-8",
            "-Dsun.stderr.encoding=UTF-8",
        ]
        .map(String::from),
    );
    args.extend(split_args(&cfg.jvm_args));
    args
}

/// The program to run and its arguments: java (or the wrapper command in front of it),
/// JVM options, the loader's launch arguments, `nogui` and the server arguments.
pub fn command_line(
    cfg: &ServerConfig,
    java: &Path,
    java_major: Option<u32>,
    launch: Vec<String>,
) -> (PathBuf, Vec<String>) {
    let mut args = jvm_args(cfg, java_major);
    args.extend(launch);
    args.push("nogui".into());
    args.extend(split_args(&cfg.server_args));
    let mut wrapper = split_args(&cfg.wrapper);
    if wrapper.is_empty() {
        return (java.to_path_buf(), args);
    }
    let program = PathBuf::from(wrapper.remove(0));
    wrapper.push(java.to_string_lossy().to_string());
    wrapper.extend(args);
    (program, wrapper)
}

/// Command line as text, for the log and the preview.
pub fn display(program: &Path, args: &[String]) -> String {
    std::iter::once(program.to_string_lossy().to_string())
        .chain(args.iter().cloned())
        .map(|a| if a.is_empty() || a.contains(' ') { format!("\"{a}\"") } else { a })
        .collect::<Vec<_>>()
        .join(" ")
}

/// User environment variables: one `NAME=value` per line, `#` starts a comment.
pub fn env_vars(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

/// Variables available to custom commands, as in Prism ($INST_NAME, $INST_DIR, ...).
pub fn variables(
    id: &str,
    cfg: &ServerConfig,
    dir: &Path,
    java: &Path,
    port: u16,
) -> Vec<(String, String)> {
    vec![
        ("INST_NAME".into(), cfg.name.clone()),
        ("INST_ID".into(), id.to_string()),
        ("INST_DIR".into(), dir.to_string_lossy().to_string()),
        ("INST_MC_VER".into(), cfg.mc_version.clone()),
        ("INST_LOADER".into(), cfg.loader.title().to_string()),
        ("INST_JAVA".into(), java.to_string_lossy().to_string()),
        ("INST_PORT".into(), port.to_string()),
    ]
}

/// Replace `$NAME` and `${NAME}` with the variable values (the same on every OS).
pub fn expand(cmd: &str, vars: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = vars.iter().collect();
    // Longer names first, so that $INST_DIR does not eat the start of $INST_DIRS.
    sorted.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    let mut out = cmd.to_string();
    for (k, v) in sorted {
        out = out.replace(&format!("${{{k}}}"), v).replace(&format!("${k}"), v);
    }
    out
}

/// Custom commands that hang are stopped after this time.
const HOOK_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Run a custom command through the system shell, with its output in the server console.
/// Returns the exit code (None if it was killed).
pub async fn run_hook(
    runner: &Runner,
    app: &AppHandle,
    id: &str,
    kind: HookKind,
    cmd: &str,
    vars: &[(String, String)],
    env: &[(String, String)],
    cwd: &Path,
) -> Result<Option<i32>> {
    let cmd = expand(cmd.trim(), vars);
    let title = match kind {
        HookKind::PreLaunch => t!("launch.preLaunch", cmd = cmd),
        HookKind::PostExit => t!("launch.postExit", cmd = cmd),
    };
    runner.log(app, id, format!("{} {title}", t!("log.tag")));
    let mut command = shell(&cmd);
    command
        .current_dir(cwd)
        .envs(env.iter().cloned())
        .envs(vars.iter().cloned())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .with_context(|| t!("launch.hookFailed", cmd = cmd))?;
    let out = child.stdout.take().map(|o| pipe(runner.clone(), app.clone(), id.to_string(), o));
    let err = child.stderr.take().map(|e| pipe(runner.clone(), app.clone(), id.to_string(), e));
    let code = match tokio::time::timeout(HOOK_TIMEOUT, child.wait()).await {
        Ok(status) => status?.code(),
        Err(_) => {
            let _ = child.kill().await;
            runner.log(
                app,
                id,
                format!("{} {}", t!("log.tag"), t!("launch.hookTimeout", minutes = HOOK_TIMEOUT.as_secs() / 60)),
            );
            None
        }
    };
    for task in [out, err].into_iter().flatten() {
        let _ = task.await;
    }
    runner.log(
        app,
        id,
        format!(
            "{} {}",
            t!("log.tag"),
            t!("launch.hookExit", code = code.map(|c| c.to_string()).unwrap_or_else(|| "?".into()))
        ),
    );
    Ok(code)
}

#[derive(Clone, Copy)]
pub enum HookKind {
    PreLaunch,
    PostExit,
}

fn shell(cmd: &str) -> Command {
    #[cfg(windows)]
    {
        let mut c = Command::new("cmd");
        c.arg("/C").raw_arg(cmd).creation_flags(0x0800_0000);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    }
}

fn pipe<R: AsyncRead + Unpin + Send + 'static>(
    runner: Runner,
    app: AppHandle,
    id: String,
    r: R,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut lines = BufReader::new(r).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            runner.log(&app, &id, line);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> ServerConfig {
        ServerConfig { memory_mb: 4096, ..Default::default() }
    }

    #[test]
    fn memory_and_permgen() {
        let mut c = cfg();
        let a = jvm_args(&c, Some(21));
        assert_eq!(&a[..2], ["-Xmx4096M", "-Xms1024M"]);
        c.min_memory_mb = Some(8192); // never above -Xmx
        c.perm_gen_mb = Some(256);
        let a = jvm_args(&c, Some(21));
        assert_eq!(&a[..2], ["-Xmx4096M", "-Xms4096M"]);
        assert!(!a.iter().any(|x| x.contains("PermSize")), "Java 8+ must not get PermSize");
        let a = jvm_args(&c, Some(7));
        assert!(a.contains(&"-XX:PermSize=256M".to_string()));
    }

    #[test]
    fn wrapper_and_server_args() {
        let mut c = cfg();
        c.server_args = "--forceUpgrade".into();
        c.jvm_args = "-XX:+UseG1GC".into();
        let (p, a) = command_line(&c, Path::new("/j/java"), Some(21), vec!["-jar".into(), "server.jar".into()]);
        assert_eq!(p, PathBuf::from("/j/java"));
        assert_eq!(&a[a.len() - 4..], ["-jar", "server.jar", "nogui", "--forceUpgrade"]);
        assert!(a.contains(&"-XX:+UseG1GC".to_string()));

        c.wrapper = "nice -n 10".into();
        let (p, a) = command_line(&c, Path::new("/j/java"), Some(21), vec![]);
        assert_eq!(p, PathBuf::from("nice"));
        assert_eq!(&a[..3], ["-n", "10", "/j/java"]);
    }

    #[test]
    fn env_and_variables() {
        let env = env_vars("A=1\n# comment\n\n B = two words \nbroken\n=x");
        assert_eq!(env, [("A".into(), "1".into()), ("B".into(), "two words".into())]);
        let vars = vec![("INST_DIR".to_string(), "/srv".to_string()), ("INST_DIRS".to_string(), "x".to_string())];
        assert_eq!(expand("cd $INST_DIR && ls ${INST_DIR}/w $INST_DIRS", &vars), "cd /srv && ls /srv/w x");
        assert_eq!(display(Path::new("java"), &["-a".into(), "b c".into()]), "java -a \"b c\"");
    }
}
