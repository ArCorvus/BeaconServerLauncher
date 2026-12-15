import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, describe, errText, ServerInfo, SettingsView, Status, UpdateInfo } from "./api";
import { ServerIcon } from "./components/BlockIcon";
import { CreateDialog } from "./components/CreateDialog";
import { ImportDialog } from "./components/ImportDialog";
import { ServerImportDialog } from "./components/ServerImportDialog";
import { ServerView } from "./components/ServerView";
import { SettingsDialog } from "./components/SettingsDialog";
import { Modal } from "./components/ui";
import { setLanguage, t, tx } from "./i18n";
import logo from "./assets/logo.png";
import "./App.css";

type Dialog = null | "create" | "import" | "serverImport" | "settings" | "eula" | "exit" | "delete" | "port";

interface LogEvent {
  id: string;
  line: string;
}
interface StatusEvent {
  id: string;
  status: Status;
  players: string[];
  exitCode?: number | null;
  problem?: string | null;
  hint?: string | null;
}
/** Parsed PORT_BUSY error of start_server. */
interface PortBusy {
  port: number;
  /** A free port to switch to, 0 if none was found. */
  suggest: number;
  /** Name of the launcher server holding the port, empty for another program. */
  owner: string;
}
interface InstallEvent {
  id: string;
  message: string;
  done: boolean;
  error?: string | null;
}

export default function App() {
  const [servers, setServers] = useState<ServerInfo[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [settings, setSettings] = useState<SettingsView | null>(null);
  const [dialog, setDialog] = useState<Dialog>(null);
  const [portBusy, setPortBusy] = useState<PortBusy | null>(null);
  const [progress, setProgress] = useState<Record<string, string>>({});
  const [toast, setToast] = useState("");
  const [exiting, setExiting] = useState(false);
  const logs = useRef<Record<string, string[]>>({});
  const lastLogAt = useRef<Record<string, number>>({});
  const [, setLogTick] = useState(0);
  /** Bumped on every successful start: the server page then shows its console. */
  const [consoleSignal, setConsoleSignal] = useState(0);
  const tickTimer = useRef<number | null>(null);
  /** A newer launcher release, and the version the user put off for this session. */
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [updateLater, setUpdateLater] = useState("");

  const refresh = useCallback(async () => {
    try {
      const list = await api.listServers();
      setServers(list);
      setSelected((cur) => (cur && list.some((s) => s.id === cur) ? cur : list[0]?.id ?? null));
    } catch (e) {
      setToast(errText(e));
    }
  }, []);

  const updateOne = useCallback((s: ServerInfo) => {
    setServers((list) => (list.some((x) => x.id === s.id) ? list.map((x) => (x.id === s.id ? s : x)) : [...list, s]));
  }, []);

  const refreshOne = useCallback(
    async (id: string) => {
      try {
        updateOne(await api.getServer(id));
      } catch {
        refresh();
      }
    },
    [refresh, updateOne],
  );

  // Initial load and subscription to backend events.
  useEffect(() => {
    refresh();
    api.getSettings().then(applySettings);
    const bump = () => {
      if (tickTimer.current === null) {
        tickTimer.current = window.setTimeout(() => {
          tickTimer.current = null;
          setLogTick((t) => t + 1);
        }, 80);
      }
    };
    const unsubs = [
      listen<LogEvent>("server-log", (e) => {
        const arr = (logs.current[e.payload.id] ??= []);
        arr.push(e.payload.line);
        lastLogAt.current[e.payload.id] = Date.now();
        if (arr.length > 5000) arr.splice(0, arr.length - 5000);
        bump();
      }),
      listen<StatusEvent>("server-status", (e) => {
        const p = e.payload;
        setServers((list) =>
          list.map((s) => (s.id === p.id ? { ...s, status: p.status, players: p.players, problem: p.problem, hint: p.hint } : s)),
        );
        if (p.status === "running") refreshOne(p.id); // refresh address/port
        if (p.status === "stopped" && ((p.exitCode && p.exitCode !== 0) || p.problem)) {
          setToast(p.hint ?? t("toast.serverFailed"));
        }
      }),
      listen<InstallEvent>("install-progress", (e) => {
        const p = e.payload;
        setProgress((m) => ({ ...m, [p.id]: p.message }));
        if (p.done) {
          refreshOne(p.id);
          if (p.error) setToast(t("toast.installFailed"));
        }
      }),
      listen("confirm-exit", () => setDialog("exit")),
    ];
    return () => {
      unsubs.forEach((u) => u.then((f) => f()));
    };
  }, [refresh, refreshOne]);

  // Load the log of the selected server (it may predate the window).
  useEffect(() => {
    if (!selected) return;
    api.getLog(selected).then((lines) => {
      logs.current[selected] = lines;
      setLogTick((t) => t + 1);
    });
  }, [selected]);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 6000);
    return () => clearTimeout(t);
  }, [toast]);

  // Look for a newer release shortly after start, then twice a day while the app stays open.
  const checkUpdates = settings?.checkUpdates ?? false;
  useEffect(() => {
    if (!checkUpdates) {
      setUpdate(null);
      return;
    }
    const run = () =>
      api
        .checkUpdate()
        .then((u) => u && setUpdate(u))
        .catch(() => {});
    const first = setTimeout(run, 5000);
    const every = setInterval(run, 12 * 60 * 60 * 1000);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, [checkUpdates]);

  function applySettings(s: SettingsView) {
    setLanguage(s.language);
    setSettings(s);
  }

  const server = servers.find((s) => s.id === selected) ?? null;

  const start = async (s: ServerInfo) => {
    try {
      await api.startServer(s.id);
      if (settings?.openConsoleOnStart ?? true) setConsoleSignal((n) => n + 1);
    } catch (e) {
      const msg = errText(e);
      const busy = msg.match(/PORT_BUSY:(\d+):(\d+):(.*)/s);
      if (msg.includes("EULA_REQUIRED")) setDialog("eula");
      else if (busy) {
        setPortBusy({ port: Number(busy[1]), suggest: Number(busy[2]), owner: busy[3].trim() });
        setDialog("port");
      } else setToast(msg);
    }
  };

  const created = (s: ServerInfo) => {
    setDialog(null);
    updateOne(s);
    setSelected(s.id);
  };

  // Wait for the settings: they decide the language.
  if (!settings) return null;

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <img className="pixel" src={logo} width={28} height={28} alt="" />
          <span className="brand-name">
            Beacon<span className="brand-sub">ServerLauncher</span>
          </span>
          <AppVersion />
        </div>
        <div className="topbar-actions">
          <button className="primary" onClick={() => setDialog("create")}>
            {t("app.newServer")}
          </button>
          <button onClick={() => setDialog("import")}>{t("app.fromPrism")}</button>
          <button onClick={() => setDialog("serverImport")}>{t("app.readyServer")}</button>
          <button className="icon-btn" title={t("settings.title")} onClick={() => setDialog("settings")}>
            ⚙
          </button>
        </div>
      </header>

      {update && update.version !== updateLater && (
        <div className="update-bar" role="status">
          <div className="update-bar-text">
            <b>{t("update.title", { version: update.version })}</b>
            <span className="muted small">{t("update.text", { current: update.current })}</span>
          </div>
          <button className="primary" onClick={() => api.openUrl(update.url).catch((e) => setToast(errText(e)))}>
            {t("update.download")}
          </button>
          <button onClick={() => setUpdateLater(update.version)}>{t("update.later")}</button>
        </div>
      )}

      <div className="main">
        <aside className="sidebar">
          {servers.length === 0 && (
            <div className="empty-side muted">
              {t("app.noServers")}
              <br />
              {t("app.noServersHint")}
            </div>
          )}
          {servers.map((s) => (
            <button
              key={s.id}
              className={`server-card ${s.id === selected ? "active" : ""}`}
              onClick={() => setSelected(s.id)}
            >
              <ServerIcon server={s} size={40} />
              <div className="server-card-text">
                <div className="server-card-name">{s.name}</div>
                <div className="muted small">{describe(s)}</div>
              </div>
              <span
                className={`dot ${s.installing ? "installing" : s.status}`}
                title={s.installing ? t("status.installing") : t(`status.${s.status}`)}
              />
            </button>
          ))}
        </aside>

        <section className="content">
          {server ? (
            <ServerView
              key={server.id}
              server={server}
              log={logs.current[server.id] ?? []}
              progress={progress[server.id]}
              lastLogAt={lastLogAt.current[server.id]}
              consoleSignal={consoleSignal}
              onStart={() => start(server)}
              onChanged={(s) => (s ? updateOne(s) : refreshOne(server.id))}
              onDelete={() => setDialog("delete")}
            />
          ) : (
            <div className="welcome">
              <img className="pixel" src={logo} width={96} height={96} alt="" />
              <h1>{t("app.welcomeTitle")}</h1>
              <p className="muted">{t("app.welcomeText")}</p>
              <div className="row center">
                <button className="primary big" onClick={() => setDialog("create")}>
                  {t("app.newServer")}
                </button>
                <button className="big" onClick={() => setDialog("import")}>
                  {t("app.fromPrism")}
                </button>
                <button className="big" onClick={() => setDialog("serverImport")}>
                  {t("app.readyServer")}
                </button>
              </div>
            </div>
          )}
        </section>
      </div>

      {toast && (
        <div className="toast" onClick={() => setToast("")}>
          {toast}
        </div>
      )}

      {dialog === "create" && (
        <CreateDialog onClose={() => setDialog(null)} onCreated={created} />
      )}
      {dialog === "import" && (
        <ImportDialog
          onClose={() => setDialog(null)}
          onImported={created}
          onOpenSettings={() => setDialog("settings")}
        />
      )}
      {dialog === "serverImport" && (
        <ServerImportDialog onClose={() => setDialog(null)} onImported={created} />
      )}
      {dialog === "settings" && (
        <SettingsDialog
          onClose={() => setDialog(null)}
          onSaved={(s) => {
            applySettings(s);
            refresh();
          }}
        />
      )}
      {dialog === "port" && server && portBusy && (
        <Modal
          title={t("port.title")}
          onClose={() => setDialog(null)}
          footer={
            <>
              <button onClick={() => setDialog(null)}>{t("common.cancel")}</button>
              {portBusy.suggest > 0 && (
                <button
                  className="primary"
                  onClick={async () => {
                    setDialog(null);
                    try {
                      await api.setProperties(server.id, [["server-port", String(portBusy.suggest)]]);
                    } catch (e) {
                      setToast(errText(e));
                      return;
                    }
                    refreshOne(server.id);
                    start(server);
                  }}
                >
                  {t("port.startOn", { port: portBusy.suggest })}
                </button>
              )}
            </>
          }
        >
          <p>
            {portBusy.owner
              ? tx("port.busyByServer", { name: server.name, port: <b>{portBusy.port}</b>, owner: <b>{portBusy.owner}</b> })
              : tx("port.busyByOther", { name: server.name, port: <b>{portBusy.port}</b> })}
          </p>
          <p>
            {portBusy.owner ? t("port.stopOther") : t("port.closeOther")}
            {portBusy.suggest > 0 && (
              <>
                {" "}
                {tx("port.orSwitch", { port: <b>{portBusy.suggest}</b>, suffix: <b>:{portBusy.suggest}</b> })}
              </>
            )}
          </p>
        </Modal>
      )}

      {dialog === "eula" && server && (
        <Modal
          title={t("eula.title")}
          onClose={() => setDialog(null)}
          footer={
            <>
              <button onClick={() => setDialog(null)}>{t("common.cancel")}</button>
              <button
                className="primary"
                onClick={async () => {
                  setDialog(null);
                  await api.acceptEula(server.id);
                  refreshOne(server.id);
                  start(server);
                }}
              >
                {t("eula.accept")}
              </button>
            </>
          }
        >
          <p>
            {t("eula.text")} <b>{t("eula.askAdult")}</b>
          </p>
          <p>
            <button className="link" onClick={() => api.openUrl("https://aka.ms/MinecraftEULA")}>
              {t("eula.open")}
            </button>
          </p>
        </Modal>
      )}
      {dialog === "delete" && server && (
        <Modal
          title={t("delete.title")}
          onClose={() => setDialog(null)}
          footer={
            <>
              <button onClick={() => setDialog(null)}>{t("common.cancel")}</button>
              <button
                className="danger"
                onClick={async () => {
                  setDialog(null);
                  try {
                    await api.deleteServer(server.id);
                    delete logs.current[server.id];
                    refresh();
                  } catch (e) {
                    setToast(errText(e));
                  }
                }}
              >
                {t("common.delete")}
              </button>
            </>
          }
        >
          {server.location ? (
            <p>{tx("delete.inPlace", { name: server.name, folder: <b>{server.location}</b> })}</p>
          ) : (
            <p>{t("delete.toTrash", { name: server.name })}</p>
          )}
        </Modal>
      )}
      {dialog === "exit" && (
        <Modal
          title={t("exit.title")}
          onClose={() => !exiting && setDialog(null)}
          footer={
            <>
              <button disabled={exiting} onClick={() => setDialog(null)}>
                {t("exit.stay")}
              </button>
              <button
                className="primary"
                disabled={exiting}
                onClick={() => {
                  setExiting(true);
                  api.stopAllAndExit();
                }}
              >
                {exiting ? t("exit.saving") : t("exit.stopAndExit")}
              </button>
            </>
          }
        >
          <p>{t("exit.text")}</p>
        </Modal>
      )}
    </div>
  );
}

/** Launcher version (from tauri.conf.json), shown next to the title. */
function AppVersion() {
  const [version, setVersion] = useState("");
  useEffect(() => {
    getVersion().then(setVersion).catch(() => {});
  }, []);
  return version ? <span className="brand-version">v{version}</span> : null;
}
