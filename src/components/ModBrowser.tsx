// Finding and installing mods from Modrinth and CurseForge, like Prism's mod downloader.
// Only versions for the server's Minecraft version and loader are offered;
// required libraries are installed along with the mod.
import { useEffect, useRef, useState } from "react";
import { api, describe, errText, InstallResult, ModHit, ModSource, modKey, ServerInfo, SettingsView } from "../api";
import { language, t } from "../i18n";
import { BlockIcon } from "./BlockIcon";
import { Modal, Spinner } from "./ui";

const SOURCES: { id: ModSource; title: string }[] = [
  { id: "modrinth", title: "Modrinth" },
  { id: "curseforge", title: "CurseForge" },
];

const CF_CONSOLE = "https://console.curseforge.com/";

function formatCount(n: number) {
  try {
    return new Intl.NumberFormat(language(), { notation: "compact", maximumFractionDigits: 1 }).format(n);
  } catch {
    return String(n);
  }
}

export function ModBrowser(props: { server: ServerInfo; onClose: (changed: boolean) => void }) {
  const s = props.server;
  const [source, setSource] = useState<ModSource>("modrinth");
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<ModHit[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [installed, setInstalled] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState<Record<string, boolean>>({});
  const [results, setResults] = useState<Record<string, InstallResult | string>>({});
  const [settings, setSettings] = useState<SettingsView | null>(null);
  const [keyInput, setKeyInput] = useState("");
  const changed = useRef(false);
  const request = useRef(0);

  useEffect(() => {
    api.modInstalled(s.id).then((keys) => setInstalled(new Set(keys))).catch(() => {});
    api.getSettings().then(setSettings).catch(() => {});
  }, [s.id]);

  const needKey = source === "curseforge" && settings !== null && !settings.curseforgeApiKey;

  const load = async (offset: number) => {
    const my = ++request.current;
    setLoading(true);
    setError("");
    try {
      const page = await api.modSearch(s.id, source, query, offset);
      if (my !== request.current) return;
      setHits((prev) => (offset === 0 ? page.hits : [...prev, ...page.hits]));
      setTotal(page.total);
    } catch (e) {
      if (my !== request.current) return;
      setError(errText(e));
      if (offset === 0) setHits([]);
    } finally {
      if (my === request.current) setLoading(false);
    }
  };

  // Search as you type, after a short pause.
  useEffect(() => {
    if (settings === null || needKey) {
      setHits([]);
      return;
    }
    const timer = setTimeout(() => load(0), query ? 400 : 0);
    return () => clearTimeout(timer);
  }, [source, query, settings, needKey]);

  const install = async (hit: ModHit) => {
    setBusy((b) => ({ ...b, [hit.id]: true }));
    try {
      const r = await api.modInstall(s.id, source, hit.id);
      setResults((x) => ({ ...x, [hit.id]: r }));
      setInstalled((prev) => new Set([...prev, ...r.keys]));
      if (r.installed.length > 0) changed.current = true;
    } catch (e) {
      setResults((x) => ({ ...x, [hit.id]: errText(e) }));
    } finally {
      setBusy((b) => ({ ...b, [hit.id]: false }));
    }
  };

  const saveKey = async () => {
    if (!settings || !keyInput.trim()) return;
    try {
      const saved = await api.saveSettings({ ...settings, curseforgeApiKey: keyInput.trim() });
      setSettings(saved);
      setKeyInput("");
    } catch (e) {
      setError(errText(e));
    }
  };

  const close = () => props.onClose(changed.current);

  return (
    <Modal title={t("modsrc.title", { server: s.name })} onClose={close} wide>
      <div className="modsrc-head">
        <div className="segmented">
          {SOURCES.map((x) => (
            <button key={x.id} className={source === x.id ? "active" : ""} onClick={() => setSource(x.id)}>
              {x.title}
            </button>
          ))}
        </div>
        <input
          autoFocus
          placeholder={t("modsrc.searchPlaceholder")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          disabled={needKey}
        />
      </div>
      <div className="muted small modsrc-hint">
        {describe(s)} · {source === "modrinth" ? t("modsrc.modrinthHint") : t("modsrc.curseforgeHint")}
      </div>

      {needKey ? (
        <div className="modsrc-key">
          <b>{t("modsrc.cfKeyTitle")}</b>
          <p className="muted">{t("modsrc.cfKeyText")}</p>
          <div className="row">
            <input
              type="password"
              placeholder={t("modsrc.cfKeyPlaceholder")}
              value={keyInput}
              onChange={(e) => setKeyInput(e.target.value)}
            />
            <button className="primary" onClick={saveKey} disabled={!keyInput.trim()}>
              {t("common.save")}
            </button>
            <button onClick={() => api.openUrl(CF_CONSOLE)}>{t("modsrc.cfKeyGet")}</button>
          </div>
        </div>
      ) : (
        <div className="modsrc-list">
          {hits.map((h) => (
            <ModRow
              key={h.id}
              hit={h}
              installed={installed.has(modKey(source, h.id))}
              busy={!!busy[h.id]}
              result={results[h.id]}
              onInstall={() => install(h)}
            />
          ))}
          {loading && (
            <div className="analyzing">
              <Spinner />
            </div>
          )}
          {!loading && !error && hits.length === 0 && <div className="muted">{t("modsrc.nothing")}</div>}
          {!loading && hits.length > 0 && hits.length < total && (
            <button className="modsrc-more" onClick={() => load(hits.length)}>
              {t("modsrc.more")}
            </button>
          )}
        </div>
      )}
      {error && <div className="error">{error}</div>}
    </Modal>
  );
}

function ModRow(props: {
  hit: ModHit;
  installed: boolean;
  busy: boolean;
  result?: InstallResult | string;
  onInstall: () => void;
}) {
  const h = props.hit;
  const r = props.result;
  const page = h.pageUrl;
  return (
    <div className="modsrc-row">
      {h.iconUrl ? (
        <img src={h.iconUrl} width={48} height={48} className="modsrc-icon" alt="" draggable={false} loading="lazy" />
      ) : (
        <BlockIcon name="chest" size={48} />
      )}
      <div className="modsrc-info">
        <div>
          {page ? (
            <button className="link modsrc-title" title={t("modsrc.openPage")} onClick={() => api.openUrl(page)}>
              {h.title}
            </button>
          ) : (
            <span className="modsrc-title">{h.title}</span>
          )}{" "}
          <span className="muted small">
            {h.author && t("modsrc.by", { author: h.author })} · {t("modsrc.downloads", { n: formatCount(h.downloads) })}
          </span>
        </div>
        <div className="muted small modsrc-desc">{h.description}</div>
        {typeof r === "string" && <div className="error inline small">{r}</div>}
        {r && typeof r !== "string" && <InstallReport result={r} />}
      </div>
      <div className="modsrc-action">
        {props.busy ? (
          <Spinner />
        ) : props.installed ? (
          <span className="ok small">{t("modsrc.installed")}</span>
        ) : (
          <button className="primary" onClick={props.onInstall}>
            {t("modsrc.install")}
          </button>
        )}
      </div>
    </div>
  );
}

function InstallReport({ result: r }: { result: InstallResult }) {
  const deps = r.installed.filter((m) => m.dependency).map((m) => m.title);
  return (
    <div className="small">
      {r.installed.length === 0 && r.failed.length === 0 && <div className="muted">{t("modsrc.alreadyInstalled")}</div>}
      {deps.length > 0 && <div className="ok">{t("modsrc.withDeps", { list: deps.join(", ") })}</div>}
      {r.failed.map((f) => (
        <div key={f.title} className="warn">
          {t("modsrc.failedDep", { name: f.title, error: f.error })}{" "}
          {f.pageUrl && (
            <button className="link" onClick={() => api.openUrl(f.pageUrl!)}>
              {t("modsrc.openPage")}
            </button>
          )}
        </div>
      ))}
    </div>
  );
}
