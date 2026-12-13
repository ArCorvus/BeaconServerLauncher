// Selected server page: launch, settings, console, mods.
import { ask, open } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, describe, errText, JavaRuntime, ModEntry, ServerInfo } from "../api";
import { t, tx, LOG_TAGS } from "../i18n";
import { ServerIcon } from "./BlockIcon";
import { IconPicker } from "./IconPicker";
import { Field, MemorySlider, Spinner, Toggle } from "./ui";
import { WorldPicker } from "./WorldPicker";

type Tab = "main" | "console" | "mods" | "advanced";


export function ServerView(props: {
  server: ServerInfo;
  advanced: boolean;
  log: string[];
  progress?: string;
  lastLogAt?: number;
  /** Changes when the server was just started and its console should be shown. */
  consoleSignal?: number;
  onStart: () => void;
  onChanged: (s?: ServerInfo) => void;
  onDelete: () => void;
}) {
  const s = props.server;
  const [tab, setTab] = useState<Tab>("main");
  const busy = s.status === "starting" || s.status === "stopping";
  const live = s.status !== "stopped";

  useEffect(() => {
    if (!props.advanced && tab === "advanced") setTab("main");
  }, [props.advanced, tab]);
  useEffect(() => {
    if (s.loader === "vanilla" && tab === "mods") setTab("main");
  }, [s.loader, tab]);
  const firstSignal = useRef(props.consoleSignal);
  useEffect(() => {
    if (props.consoleSignal !== firstSignal.current) setTab("console");
  }, [props.consoleSignal]);

  return (
    <div className="server-view">
      <div className="server-head">
        <ServerIcon server={s} size={64} />
        <div className="server-title">
          <h1>{s.name}</h1>
          <div className="muted">{describe(s)}</div>
        </div>
        <div className="server-actions">
          {s.installing ? (
            <div className="installing">
              <Spinner /> {props.progress || t("server.installing")}
            </div>
          ) : !s.installed ? (
            <button className="big" onClick={() => api.reinstallServer(s.id).then(() => props.onChanged())}>
              {t("server.retryInstall")}
            </button>
          ) : live ? (
            <div className="row">
              {s.status === "stopping" && <ForceStopButton server={s} />}
              <button className="big stop" disabled={s.status === "stopping"} onClick={() => api.stopServer(s.id)}>
                {s.status === "stopping" ? <Spinner /> : "■"} {t("server.stop")}
              </button>
            </div>
          ) : (
            <button className="big play" onClick={props.onStart}>
              {t("server.play")}
            </button>
          )}
        </div>
      </div>

      {s.installError && !s.installing && (
        <div className="error">
          <b>{t("server.installFailed")}</b> {s.installError}
        </div>
      )}

      <StartProblem server={s} lastLogAt={props.lastLogAt} />

      <StatusBar server={s} />

      <div className="tabs">
        <button className={tab === "main" ? "active" : ""} onClick={() => setTab("main")}>
          {t("tab.main")}
        </button>
        <button className={tab === "console" ? "active" : ""} onClick={() => setTab("console")}>
          {t("tab.console")}
        </button>
        {s.loader !== "vanilla" && (
          <button className={tab === "mods" ? "active" : ""} onClick={() => setTab("mods")}>
            {t("tab.mods")}
          </button>
        )}
        {props.advanced && (
          <button className={tab === "advanced" ? "active" : ""} onClick={() => setTab("advanced")}>
            {t("tab.advanced")}
          </button>
        )}
        <div className="tabs-spacer" />
        <button className="ghost" onClick={() => api.openServerFolder(s.id)}>
          {t("server.openFolder")}
        </button>
      </div>

      <div className="tab-body">
        {tab === "main" && <MainTab server={s} onChanged={props.onChanged} />}
        {tab === "console" && <ConsoleTab server={s} log={props.log} busy={busy} />}
        {tab === "mods" && <ModsTab server={s} />}
        {tab === "advanced" && <AdvancedTab server={s} onChanged={props.onChanged} onDelete={props.onDelete} />}
      </div>
    </div>
  );
}

// ---------------- startup failure ----------------

/** Seconds of log silence during startup after which the server is considered hung. */
const SILENCE_SECONDS = 120;

function ForceStopButton({ server: s, big }: { server: ServerInfo; big?: boolean }) {
  const kill = async () => {
    const ok = await ask(
      t("kill.confirm"),
      { title: t("kill.title"), kind: "warning" },
    );
    if (ok) await api.killServer(s.id);
  };
  return (
    <button className={big ? "danger" : "danger small"} onClick={kill}>
      {t("kill.button")}
    </button>
  );
}

function StartProblem({ server: s, lastLogAt }: { server: ServerInfo; lastLogAt?: number }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (s.status !== "starting") return;
    const t = setInterval(() => setNow(Date.now()), 5000);
    return () => clearInterval(t);
  }, [s.status]);
  if (s.status !== "starting") return null;
  const silent = lastLogAt ? Math.floor((now - lastLogAt) / 1000) : 0;
  if (!s.problem && silent < SILENCE_SECONDS) return null;
  return (
    <div className="problem">
      <div>
        <b>{s.problem ? t("problem.error") : t("problem.silent", { minutes: Math.floor(silent / 60) })}</b>
      </div>
      {s.problem && <div className="problem-line">{s.problem}</div>}
      {s.hint ? (
        <div>{s.hint}</div>
      ) : (
        <div className="muted small">
          {t("problem.modsHint")}
        </div>
      )}
      <div className="row">
        <button onClick={() => api.stopServer(s.id)}>■ {t("server.stop")}</button>
        <ForceStopButton server={s} big />
      </div>
    </div>
  );
}

// ---------------- status ----------------

function StatusBar({ server: s }: { server: ServerInfo }) {
  const [copied, setCopied] = useState(false);
  const addr = s.address;
  return (
    <div className="status-bar">
      <span className={`status-pill ${s.status}`}>
        <span className="dot" /> {s.installing ? t("status.installing") : t(`status.${s.status}`)}
      </span>
      {s.status === "running" && addr && (
        <span className="address">
          {tx("status.address", { address: <b>{addr}</b> })}
          <button
            className="ghost small"
            onClick={() => {
              navigator.clipboard.writeText(addr);
              setCopied(true);
              setTimeout(() => setCopied(false), 1500);
            }}
          >
            {copied ? t("status.copied") : t("status.copy")}
          </button>
          <span className="muted small">{t("status.thisComputer", { address: `localhost${s.port !== 25565 ? `:${s.port}` : ""}` })}</span>
        </span>
      )}
      {s.status === "running" && (
        <span className="players">
          👥 {s.players.length === 0 ? t("status.nobody") : s.players.join(", ")}
        </span>
      )}
    </div>
  );
}

// ---------------- main: basic settings ----------------

const DEFAULTS: Record<string, string> = {
  motd: "A Minecraft Server",
  gamemode: "survival",
  difficulty: "easy",
  pvp: "true",
  "max-players": "20",
  "white-list": "false",
  "online-mode": "true",
  "allow-flight": "false",
};

function MainTab({ server: s, onChanged }: { server: ServerInfo; onChanged: (s?: ServerInfo) => void }) {
  const [props, setProps] = useState<Record<string, string> | null>(null);
  const [name, setName] = useState(s.name);
  const [icon, setIcon] = useState(s.icon);
  const [memory, setMemory] = useState(s.memoryMb);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState("");
  const live = s.status !== "stopped";

  const load = () =>
    api.getProperties(s.id).then((p) => setProps({ ...DEFAULTS, ...Object.fromEntries(p) }));
  useEffect(() => {
    setName(s.name);
    setIcon(s.icon);
    setMemory(s.memoryMb);
    load();
  }, [s.id]);

  if (!props) return <Spinner />;
  const set = (k: string, v: string) => {
    setProps({ ...props, [k]: v });
    setSaved(false);
  };
  const bool = (k: string) => props[k] === "true";

  const save = async () => {
    setError("");
    try {
      const keys = ["motd", "gamemode", "difficulty", "pvp", "max-players", "white-list", "online-mode", "allow-flight"];
      await api.setProperties(
        s.id,
        keys.map((k) => [k, props[k] ?? DEFAULTS[k]] as [string, string]),
      );
      const updated = await api.updateServer(s.id, { name, icon, memoryMb: memory });
      onChanged(updated);
      setSaved(true);
    } catch (e) {
      setError(errText(e));
    }
  };

  return (
    <div className="settings-form">
      <WorldPicker server={s} />
      <div className="form-grid">
        <Field label={t("main.name")}>
          <input value={name} onChange={(e) => { setName(e.target.value); setSaved(false); }} />
        </Field>
        <Field label={t("main.motd")}>
          <input value={props.motd} onChange={(e) => set("motd", e.target.value)} />
        </Field>
        <Field label={t("main.gamemode")}>
          <div className="segmented">
            {["survival", "creative", "adventure"].map((v) => (
              <button key={v} className={props.gamemode === v ? "active" : ""} onClick={() => set("gamemode", v)}>
                {t(`gamemode.${v}`)}
              </button>
            ))}
          </div>
        </Field>
        <Field label={t("main.difficulty")}>
          <div className="segmented">
            {["peaceful", "easy", "normal", "hard"].map((v) => (
              <button key={v} className={props.difficulty === v ? "active" : ""} onClick={() => set("difficulty", v)}>
                {t(`difficulty.${v}`)}
              </button>
            ))}
          </div>
        </Field>
        <Field label={t("main.maxPlayers")}>
          <input
            type="number"
            min={1}
            max={100}
            value={props["max-players"]}
            onChange={(e) => set("max-players", e.target.value)}
            style={{ width: 100 }}
          />
        </Field>
        <Field label={t("common.memory")}>
          <MemorySlider value={memory} onChange={(v) => { setMemory(v); setSaved(false); }} />
        </Field>
        <Field label={t("main.rules")}>
          <div className="toggles">
            <Toggle checked={bool("pvp")} onChange={(v) => set("pvp", String(v))} label={t("main.pvp")} />
            <Toggle checked={bool("allow-flight")} onChange={(v) => set("allow-flight", String(v))} label={t("main.allowFlight")} />
            <Toggle checked={bool("white-list")} onChange={(v) => set("white-list", String(v))} label={t("main.whitelist")} />
            <Toggle checked={bool("online-mode")} onChange={(v) => set("online-mode", String(v))} label={t("main.onlineMode")} />
          </div>
        </Field>
        <Field label={t("common.icon")} hint={t("icon.hint")}>
          <IconPicker
            value={icon}
            customData={s.iconData}
            onPick={(k) => { setIcon(k); setSaved(false); }}
            onFile={async (path) => {
              setError("");
              try {
                const updated = await api.setServerIcon(s.id, path);
                setIcon("custom");
                onChanged(updated);
              } catch (e) {
                setError(errText(e));
              }
            }}
          />
        </Field>
      </div>
      <div className="form-actions">
        <button className="primary" onClick={save}>
          {t("common.save")}
        </button>
        {saved && <span className="ok">{live ? t("common.savedRestart") : t("common.saved")}</span>}
        {error && <span className="error inline">{error}</span>}
      </div>
    </div>
  );
}

// ---------------- console ----------------

const QUICK: [string, string][] = [
  ["console.day", "time set day"],
  ["console.night", "time set night"],
  ["console.clearWeather", "weather clear"],
  ["console.saveWorld", "save-all"],
  ["console.who", "list"],
];

function lineClass(l: string) {
  if (l.startsWith("> ") || LOG_TAGS.some((tag) => l.startsWith(tag))) return "launcher";
  if (/ERROR|FATAL|Exception|\bat [\w.$]+\(/.test(l)) return "err";
  if (/WARN/.test(l)) return "warn";
  return "";
}

function ConsoleTab({ server: s, log, busy }: { server: ServerInfo; log: string[]; busy: boolean }) {
  const [cmd, setCmd] = useState("");
  const [history, setHistory] = useState<string[]>([]);
  const [hIdx, setHIdx] = useState(-1);
  const boxRef = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const running = s.status === "running" || busy;

  useEffect(() => {
    const el = boxRef.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [log.length, log[log.length - 1]]);

  const send = async (c: string) => {
    if (!c.trim()) return;
    try {
      await api.sendCommand(s.id, c);
    } catch {
      /* server is not running */
    }
  };

  const shown = log.length > 2000 ? log.slice(-2000) : log;
  return (
    <div className="console">
      {s.status === "running" && (
        <div className="quick">
          {QUICK.map(([key, c]) => (
            <button key={c} onClick={() => send(c)}>
              {t(key)}
            </button>
          ))}
        </div>
      )}
      <div
        className="console-log"
        ref={boxRef}
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
        }}
      >
        {shown.length === 0 && <div className="muted">{t("console.empty")}</div>}
        {shown.map((l, i) => (
          <div key={i} className={lineClass(l)}>
            {l}
          </div>
        ))}
      </div>
      <form
        className="console-input"
        onSubmit={(e) => {
          e.preventDefault();
          send(cmd);
          if (cmd.trim()) setHistory([cmd, ...history.slice(0, 50)]);
          setCmd("");
          setHIdx(-1);
        }}
      >
        <input
          value={cmd}
          disabled={!running}
          placeholder={running ? t("console.placeholder") : t("console.off")}
          onChange={(e) => setCmd(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowUp" && history.length) {
              const i = Math.min(hIdx + 1, history.length - 1);
              setHIdx(i);
              setCmd(history[i]);
              e.preventDefault();
            } else if (e.key === "ArrowDown") {
              const i = Math.max(hIdx - 1, -1);
              setHIdx(i);
              setCmd(i >= 0 ? history[i] : "");
              e.preventDefault();
            }
          }}
        />
        <button type="submit" disabled={!running}>
          {t("console.send")}
        </button>
      </form>
    </div>
  );
}

// ---------------- mods ----------------

function ModsTab({ server: s }: { server: ServerInfo }) {
  const [mods, setMods] = useState<ModEntry[] | null>(null);
  const [filter, setFilter] = useState("");
  const [error, setError] = useState("");
  const [changed, setChanged] = useState(false);

  const load = () =>
    api
      .listMods(s.id)
      .then(setMods)
      .catch((e) => setError(errText(e)));
  useEffect(() => {
    setMods(null);
    load();
  }, [s.id]);

  const visible = useMemo(
    () =>
      (mods ?? []).filter(
        (m) => !filter || m.name.toLowerCase().includes(filter.toLowerCase()) || m.file.toLowerCase().includes(filter.toLowerCase()),
      ),
    [mods, filter],
  );

  const toggle = async (m: ModEntry, enabled: boolean) => {
    try {
      const file = await api.setModEnabled(s.id, m.file, enabled);
      setMods((list) => list?.map((x) => (x.file === m.file ? { ...x, file, enabled } : x)) ?? null);
      setChanged(true);
    } catch (e) {
      setError(errText(e));
    }
  };

  const remove = async (m: ModEntry) => {
    if (!(await ask(t("mods.deleteConfirm", { name: m.name }), { title: t("common.confirm"), kind: "warning" }))) return;
    try {
      await api.deleteMod(s.id, m.file);
      setMods((list) => list?.filter((x) => x.file !== m.file) ?? null);
      setChanged(true);
    } catch (e) {
      setError(errText(e));
    }
  };

  const add = async () => {
    const files = await open({ multiple: true, filters: [{ name: t("tab.mods"), extensions: ["jar"] }] });
    if (!files) return;
    const list = Array.isArray(files) ? files : [files];
    try {
      await api.addMods(s.id, list);
      setChanged(true);
      load();
    } catch (e) {
      setError(errText(e));
    }
  };

  const enabledCount = mods?.filter((m) => m.enabled).length ?? 0;
  return (
    <div className="mods">
      <div className="mods-toolbar">
        <input placeholder={t("common.search")} value={filter} onChange={(e) => setFilter(e.target.value)} />
        <span className="muted">
          {mods ? t("mods.enabledCount", { n: enabledCount, total: mods.length }) : ""}
        </span>
        <div className="tabs-spacer" />
        <button onClick={add}>{t("mods.add")}</button>
      </div>
      {changed && s.status !== "stopped" && <div className="warn small">{t("mods.restartNeeded")}</div>}
      {error && <div className="error">{error}</div>}
      {!mods ? (
        <Spinner />
      ) : mods.length === 0 ? (
        <div className="muted">{t("mods.none")}</div>
      ) : (
        <div className="mod-list">
          {visible.map((m) => (
            <div key={m.file} className={`mod-row ${m.enabled ? "" : "disabled"}`}>
              <Toggle checked={m.enabled} onChange={(v) => toggle(m, v)} />
              <div className="mod-info">
                <div className="mod-name">{m.name}</div>
                <div className="muted small">
                  {m.version ? `${m.version} · ` : ""}
                  {m.file}
                </div>
              </div>
              <button className="icon-btn" title={t("common.delete")} onClick={() => remove(m)}>
                🗑
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ---------------- advanced ----------------

function AdvancedTab({
  server: s,
  onChanged,
  onDelete,
}: {
  server: ServerInfo;
  onChanged: (s?: ServerInfo) => void;
  onDelete: () => void;
}) {
  const [javas, setJavas] = useState<JavaRuntime[]>([]);
  const [javaPath, setJavaPath] = useState(s.javaPath ?? "");
  const [jvmArgs, setJvmArgs] = useState(s.jvmArgs);
  const [memory, setMemory] = useState(s.memoryMb);
  const [rows, setRows] = useState<[string, string][] | null>(null);
  const [msg, setMsg] = useState("");
  const [error, setError] = useState("");

  useEffect(() => {
    api.listJava().then(setJavas).catch(() => {});
    api.getProperties(s.id).then(setRows);
    setJavaPath(s.javaPath ?? "");
    setJvmArgs(s.jvmArgs);
    setMemory(s.memoryMb);
  }, [s.id]);

  const save = async () => {
    setError("");
    try {
      if (rows) await api.setProperties(s.id, rows.filter(([k]) => k.trim()));
      const updated = await api.updateServer(s.id, { javaPath, jvmArgs, memoryMb: memory });
      onChanged(updated);
      setMsg(t("common.saved"));
    } catch (e) {
      setError(errText(e));
    }
  };

  const reinstall = async () => {
    if (!(await ask(t("advanced.reinstallConfirm"), { title: t("common.confirm"), kind: "warning" }))) return;
    try {
      await api.reinstallServer(s.id);
      onChanged();
    } catch (e) {
      setError(errText(e));
    }
  };

  const suitable = javas.filter((j) => !s.javaMajor || j.major === s.javaMajor);
  return (
    <div className="settings-form">
      <div className="form-grid">
        <Field label={t("advanced.memory")}>
          <MemorySlider value={memory} onChange={setMemory} />
        </Field>
        <Field
          label="Java"
          hint={s.javaMajor ? t("advanced.javaNeeded", { major: s.javaMajor }) : undefined}
        >
          <select value={javaPath} onChange={(e) => setJavaPath(e.target.value)}>
            <option value="">{t("advanced.javaAuto")}</option>
            {javas.map((j) => (
              <option key={j.path} value={j.path}>
                Java {j.version}
                {j.vm === "openj9" ? " (OpenJ9)" : ""} — {j.path}
                {suitable.includes(j) ? "" : ` (${t("advanced.wrongVersion")})`}
              </option>
            ))}
            {javaPath && !javas.some((j) => j.path === javaPath) && <option value={javaPath}>{javaPath}</option>}
          </select>
        </Field>
        <Field label={t("advanced.jvmArgs")} hint={t("advanced.jvmArgsHint")}>
          <input value={jvmArgs} onChange={(e) => setJvmArgs(e.target.value)} />
        </Field>
      </div>

      <h3>server.properties</h3>
      {!rows ? (
        <Spinner />
      ) : (
        <div className="props-table">
          {rows.length === 0 && <div className="muted">{t("advanced.noProperties")}</div>}
          {rows.map(([k, v], i) => (
            <div className="props-row" key={i}>
              <input
                value={k}
                onChange={(e) => setRows(rows.map((r, j) => (j === i ? [e.target.value, r[1]] : r)))}
              />
              <input
                value={v}
                onChange={(e) => setRows(rows.map((r, j) => (j === i ? [r[0], e.target.value] : r)))}
              />
            </div>
          ))}
          <button className="ghost small" onClick={() => setRows([...rows, ["", ""]])}>
            {t("advanced.addProperty")}
          </button>
        </div>
      )}

      <div className="form-actions">
        <button className="primary" onClick={save}>
          {t("common.save")}
        </button>
        {msg && <span className="ok">{msg}</span>}
        {error && <span className="error inline">{error}</span>}
      </div>

      <h3>{t("advanced.maintenance")}</h3>
      <div className="row">
        <button onClick={reinstall} disabled={s.status !== "stopped" || s.installing}>
          {t("advanced.reinstall")}
        </button>
        {s.status !== "stopped" && (
          <button className="danger" onClick={() => api.killServer(s.id)}>
            {t("advanced.kill")}
          </button>
        )}
        <div className="tabs-spacer" />
        <button className="danger" onClick={onDelete} disabled={s.status !== "stopped" || s.installing}>
          {t("advanced.delete")}
        </button>
      </div>
      <div className="muted small">{t("advanced.folder", { path: s.path })}</div>
    </div>
  );
}
