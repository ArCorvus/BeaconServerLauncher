import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, describe, errText, ServerInfo, SettingsView, Status } from "./api";
import { BlockIcon } from "./components/BlockIcon";
import { CreateDialog } from "./components/CreateDialog";
import { ImportDialog } from "./components/ImportDialog";
import { ServerImportDialog } from "./components/ServerImportDialog";
import { ServerView } from "./components/ServerView";
import { SettingsDialog } from "./components/SettingsDialog";
import { Modal } from "./components/ui";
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
  const tickTimer = useRef<number | null>(null);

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
    api.getSettings().then(setSettings);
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
          setToast(p.hint ?? "Сервер завершился с ошибкой. Посмотрите вкладку «Консоль».");
        }
      }),
      listen<InstallEvent>("install-progress", (e) => {
        const p = e.payload;
        setProgress((m) => ({ ...m, [p.id]: p.message }));
        if (p.done) {
          refreshOne(p.id);
          if (p.error) setToast("Установка не удалась — подробности на странице сервера.");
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

  const server = servers.find((s) => s.id === selected) ?? null;
  const advanced = settings?.advancedMode ?? false;

  const start = async (s: ServerInfo) => {
    try {
      await api.startServer(s.id);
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

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <BlockIcon name="grass" size={26} />
          <span>MC Server Launcher</span>
        </div>
        <div className="topbar-actions">
          <button className="primary" onClick={() => setDialog("create")}>
            + Новый сервер
          </button>
          <button onClick={() => setDialog("import")}>⇣ Из Prism</button>
          <button onClick={() => setDialog("serverImport")}>📦 Готовый сервер</button>
          <button className="icon-btn" title="Настройки" onClick={() => setDialog("settings")}>
            ⚙
          </button>
        </div>
      </header>

      <div className="main">
        <aside className="sidebar">
          {servers.length === 0 && (
            <div className="empty-side muted">
              Серверов пока нет.
              <br />
              Создайте новый или возьмите игру из Prism.
            </div>
          )}
          {servers.map((s) => (
            <button
              key={s.id}
              className={`server-card ${s.id === selected ? "active" : ""}`}
              onClick={() => setSelected(s.id)}
            >
              <BlockIcon name={s.icon} size={40} />
              <div className="server-card-text">
                <div className="server-card-name">{s.name}</div>
                <div className="muted small">{describe(s)}</div>
              </div>
              <span
                className={`dot ${s.installing ? "installing" : s.status}`}
                title={s.installing ? "Устанавливается" : s.status}
              />
            </button>
          ))}
        </aside>

        <section className="content">
          {server ? (
            <ServerView
              key={server.id}
              server={server}
              advanced={advanced}
              log={logs.current[server.id] ?? []}
              progress={progress[server.id]}
              lastLogAt={lastLogAt.current[server.id]}
              onStart={() => start(server)}
              onChanged={(s) => (s ? updateOne(s) : refreshOne(server.id))}
              onDelete={() => setDialog("delete")}
            />
          ) : (
            <div className="welcome">
              <BlockIcon name="grass" size={96} />
              <h1>Свой сервер Minecraft</h1>
              <p className="muted">Создайте сервер с нуля, превратите в сервер игру из Prism Launcher или добавьте готовый сервер из папки или архива.</p>
              <div className="row center">
                <button className="primary big" onClick={() => setDialog("create")}>
                  + Новый сервер
                </button>
                <button className="big" onClick={() => setDialog("import")}>
                  ⇣ Из Prism
                </button>
                <button className="big" onClick={() => setDialog("serverImport")}>
                  📦 Готовый сервер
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
        <CreateDialog advanced={advanced} onClose={() => setDialog(null)} onCreated={created} />
      )}
      {dialog === "import" && (
        <ImportDialog
          advanced={advanced}
          onClose={() => setDialog(null)}
          onImported={created}
          onOpenSettings={() => setDialog("settings")}
        />
      )}
      {dialog === "serverImport" && (
        <ServerImportDialog advanced={advanced} onClose={() => setDialog(null)} onImported={created} />
      )}
      {dialog === "settings" && (
        <SettingsDialog
          onClose={() => setDialog(null)}
          onSaved={(s) => {
            setSettings(s);
            refresh();
          }}
        />
      )}
      {dialog === "port" && server && portBusy && (
        <Modal
          title="Порт занят"
          onClose={() => setDialog(null)}
          footer={
            <>
              <button onClick={() => setDialog(null)}>Отмена</button>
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
                  Запустить на порту {portBusy.suggest}
                </button>
              )}
            </>
          }
        >
          <p>
            Сервер «{server.name}» не может запуститься: порт <b>{portBusy.port}</b> уже занят{" "}
            {portBusy.owner ? (
              <>
                сервером <b>«{portBusy.owner}»</b>.
              </>
            ) : (
              <>другой программой — например, другим сервером Minecraft или игрой, открытой для сети.</>
            )}
          </p>
          <p>
            {portBusy.owner ? "Остановите тот сервер и запустите этот снова" : "Закройте ту программу и запустите сервер снова"}
            {portBusy.suggest > 0 && (
              <>
                {" "}
                — или запустите этот сервер на порту <b>{portBusy.suggest}</b>. Тогда при подключении к нему к адресу
                нужно дописать <b>:{portBusy.suggest}</b>.
              </>
            )}
          </p>
        </Modal>
      )}

      {dialog === "eula" && server && (
        <Modal
          title="Лицензия Minecraft"
          onClose={() => setDialog(null)}
          footer={
            <>
              <button onClick={() => setDialog(null)}>Отмена</button>
              <button
                className="primary"
                onClick={async () => {
                  setDialog(null);
                  await api.acceptEula(server.id);
                  refreshOne(server.id);
                  start(server);
                }}
              >
                Принимаю и запускаю
              </button>
            </>
          }
        >
          <p>
            Чтобы запустить сервер, нужно согласиться с лицензионным соглашением Minecraft (EULA).
            <b> Попросите взрослого прочитать его.</b>
          </p>
          <p>
            <button className="link" onClick={() => api.openUrl("https://aka.ms/MinecraftEULA")}>
              Открыть текст соглашения
            </button>
          </p>
        </Modal>
      )}
      {dialog === "delete" && server && (
        <Modal
          title="Удалить сервер?"
          onClose={() => setDialog(null)}
          footer={
            <>
              <button onClick={() => setDialog(null)}>Отмена</button>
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
                Удалить
              </button>
            </>
          }
        >
          {server.location ? (
            <p>
              Сервер «{server.name}» будет убран из списка. Его файлы и мир останутся на месте, в папке{" "}
              <b>{server.location}</b>.
            </p>
          ) : (
            <p>
              Сервер «{server.name}» вместе с миром будет перемещён в корзину. Если передумаете — его можно
              восстановить из корзины.
            </p>
          )}
        </Modal>
      )}
      {dialog === "exit" && (
        <Modal
          title="Серверы ещё работают"
          onClose={() => !exiting && setDialog(null)}
          footer={
            <>
              <button disabled={exiting} onClick={() => setDialog(null)}>
                Не выходить
              </button>
              <button
                className="primary"
                disabled={exiting}
                onClick={() => {
                  setExiting(true);
                  api.stopAllAndExit();
                }}
              >
                {exiting ? "Сохраняю миры…" : "Остановить серверы и выйти"}
              </button>
            </>
          }
        >
          <p>Перед выходом серверы нужно остановить, чтобы миры сохранились.</p>
        </Modal>
      )}
    </div>
  );
}
