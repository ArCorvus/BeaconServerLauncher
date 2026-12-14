// Creating a server from a Prism Launcher instance.
import { useEffect, useMemo, useState } from "react";
import { Analysis, api, describe, errText, ImportMod, InstanceInfo, ServerInfo } from "../api";
import { t } from "../i18n";
import { BlockIcon } from "./BlockIcon";
import { Field, MemorySlider, Modal, MoreToggle, Spinner } from "./ui";

const sideLabel = (side: ImportMod["side"]) => t(`side.${side}`);

/** The instance icon as Prism shows it: its picture, or the closest block icon. */
function InstanceIcon({ inst, size = 40 }: { inst: InstanceInfo; size?: number }) {
  if (inst.iconData) {
    return <img src={inst.iconData} width={size} height={size} className="block-icon" alt="" draggable={false} />;
  }
  return <BlockIcon name={inst.blockIcon ?? "chest"} size={size} />;
}

export function ImportDialog(props: {
  onClose: () => void;
  onImported: (s: ServerInfo) => void;
  onOpenSettings: () => void;
}) {
  const [instances, setInstances] = useState<InstanceInfo[] | null>(null);
  const [error, setError] = useState("");
  const [selected, setSelected] = useState<InstanceInfo | null>(null);
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  const [include, setInclude] = useState<Record<string, boolean>>({});
  const [folders, setFolders] = useState<Record<string, boolean>>({});
  const [world, setWorld] = useState("");
  const [name, setName] = useState("");
  const [memory, setMemory] = useState(4096);
  const [showMods, setShowMods] = useState(false);
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState(false);
  const [more, setMore] = useState(false);

  useEffect(() => {
    api
      .prismInstances()
      .then(setInstances)
      .catch((e) => setError(errText(e)));
  }, []);

  const pick = async (inst: InstanceInfo) => {
    setSelected(inst);
    setAnalysis(null);
    setError("");
    setName(inst.name);
    try {
      const a = await api.prismAnalyze(inst.id);
      setAnalysis(a);
      setInclude(Object.fromEntries(a.mods.map((m) => [m.file, m.include])));
      setFolders(Object.fromEntries(a.folders.map((f) => [f.name, f.include])));
      setMemory(a.suggestedMemory);
      setWorld("");
    } catch (e) {
      setError(errText(e));
    }
  };

  const counts = useMemo(() => {
    if (!analysis) return { inc: 0, exc: 0 };
    const inc = analysis.mods.filter((m) => include[m.file]).length;
    return { inc, exc: analysis.mods.length - inc };
  }, [analysis, include]);

  const doImport = async () => {
    if (!analysis || !selected) return;
    setBusy(true);
    setError("");
    try {
      const s = await api.prismImport({
        instance: selected.id,
        name,
        includeMods: analysis.mods.filter((m) => include[m.file]).map((m) => m.file),
        folders: Object.entries(folders)
          .filter(([, v]) => v)
          .map(([k]) => k),
        world: world || null,
        memoryMb: memory,
      });
      props.onImported(s);
    } catch (e) {
      setError(errText(e));
      setBusy(false);
    }
  };

  // Step 1: pick an instance
  if (!selected) {
    return (
      <Modal title={t("prism.title")} onClose={props.onClose} wide>
        {error ? (
          <div className="error">
            {error}
            <div style={{ marginTop: 10 }}>
              <button onClick={props.onOpenSettings}>{t("prism.openSettings")}</button>
            </div>
          </div>
        ) : !instances ? (
          <Spinner />
        ) : instances.length === 0 ? (
          <div className="muted">{t("prism.noInstances")}</div>
        ) : (
          <>
            <p className="muted">{t("prism.pick")}</p>
            <div className="instance-grid">
              {instances.map((i) => (
                <button key={i.id} className="instance-card" onClick={() => pick(i)}>
                  <InstanceIcon inst={i} />
                  <div className="instance-text">
                    <div className="instance-name">{i.name}</div>
                    <div className="muted small">{describe(i)}</div>
                    <div className="muted small">{i.modCount > 0 ? t("common.modCount", { n: i.modCount }) : t("common.noMods")}</div>
                  </div>
                </button>
              ))}
            </div>
          </>
        )}
      </Modal>
    );
  }

  // Step 2: what to carry over
  const visibleMods =
    analysis?.mods.filter((m) => !filter || m.name.toLowerCase().includes(filter.toLowerCase())) ?? [];
  return (
    <Modal
      title={t("prism.titleFrom", { name: selected.name })}
      onClose={props.onClose}
      wide
      footer={
        <>
          <button onClick={() => setSelected(null)} disabled={busy}>
            {t("common.back")}
          </button>
          <button className="primary" disabled={!analysis || busy || !name.trim()} onClick={doImport}>
            {busy ? <Spinner /> : t("prism.create")}
          </button>
        </>
      }
    >
      {!analysis && !error && (
        <div className="analyzing">
          <Spinner /> {t("prism.analyzing")}
        </div>
      )}
      {analysis && (
        <>
          <div className="summary">
            <div>{describe(analysis.instance)}</div>
            {analysis.mods.length > 0 && (
              <div>
                {t("prism.modsToServer")} <b>{counts.inc}</b>, {t("prism.modsNotNeeded")} <b>{counts.exc}</b>{" "}
                <button className="link" onClick={() => setShowMods(!showMods)}>
                  {showMods ? t("prism.hideList") : t("prism.showList")}
                </button>
              </div>
            )}
            {!analysis.modrinthOk && (
              <div className="warn small">{t("prism.modrinthDown")}</div>
            )}
          </div>

          {showMods && (
            <div className="mod-review">
              <input placeholder={t("prism.searchMod")} value={filter} onChange={(e) => setFilter(e.target.value)} />
              <div className="mod-review-list">
                {visibleMods.map((m) => (
                  <label key={m.file} className={`mod-review-item side-${m.side}`} title={`${m.file}\n${m.reason}`}>
                    <input
                      type="checkbox"
                      checked={!!include[m.file]}
                      onChange={(e) => setInclude({ ...include, [m.file]: e.target.checked })}
                    />
                    <span className="mod-review-name">{m.name}</span>
                    <span className={`badge side-${m.side}`}>{sideLabel(m.side)}</span>
                  </label>
                ))}
              </div>
            </div>
          )}

          <Field label={t("common.serverName")}>
            <input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label={t("world.label")} hint={t("prism.worldHint")}>
            <select value={world} onChange={(e) => setWorld(e.target.value)}>
              <option value="">{t("prism.newWorld")}</option>
              {analysis.worlds.map((w) => (
                <option key={w} value={w}>
                  {t("prism.copyWorld", { name: w })}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t("common.memory")}>
            <MemorySlider value={memory} onChange={setMemory} />
          </Field>
          {analysis.folders.length > 0 && <MoreToggle open={more} onToggle={() => setMore(!more)} />}
          {more && analysis.folders.length > 0 && (
            <Field label={t("prism.folders")} hint={t("prism.foldersHint")}>
              <div className="folder-list">
                {analysis.folders.map((f) => (
                  <label key={f.name} className="check">
                    <input
                      type="checkbox"
                      checked={!!folders[f.name]}
                      onChange={(e) => setFolders({ ...folders, [f.name]: e.target.checked })}
                    />
                    {f.name}
                  </label>
                ))}
              </div>
            </Field>
          )}
        </>
      )}
      {error && <div className="error">{error}</div>}
    </Modal>
  );
}
