// Creating a server from a Prism Launcher instance.
import { useEffect, useMemo, useState } from "react";
import { Analysis, api, describe, errText, ImportMod, InstanceInfo, ServerInfo } from "../api";
import { Field, MemorySlider, Modal, Spinner } from "./ui";

const SIDE_LABEL: Record<ImportMod["side"], string> = {
  client: "только клиент",
  maybe_client: "проверьте",
  server: "сервер",
  both: "клиент и сервер",
  unknown: "нет данных",
};

export function ImportDialog(props: {
  advanced: boolean;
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
      <Modal title="Сервер из Prism Launcher" onClose={props.onClose} wide>
        {error ? (
          <div className="error">
            {error}
            <div style={{ marginTop: 10 }}>
              <button onClick={props.onOpenSettings}>Открыть настройки</button>
            </div>
          </div>
        ) : !instances ? (
          <Spinner />
        ) : instances.length === 0 ? (
          <div className="muted">В Prism нет инстансов.</div>
        ) : (
          <>
            <p className="muted">Выберите игру из Prism — сделаем из неё сервер с теми же модами.</p>
            <div className="instance-grid">
              {instances.map((i) => (
                <button key={i.id} className="instance-card" onClick={() => pick(i)}>
                  <div className="instance-name">{i.name}</div>
                  <div className="muted small">{describe(i)}</div>
                  <div className="muted small">{i.modCount > 0 ? `Модов: ${i.modCount}` : "Без модов"}</div>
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
      title={`Сервер из «${selected.name}»`}
      onClose={props.onClose}
      wide
      footer={
        <>
          <button onClick={() => setSelected(null)} disabled={busy}>
            ← Назад
          </button>
          <button className="primary" disabled={!analysis || busy || !name.trim()} onClick={doImport}>
            {busy ? <Spinner /> : "Создать сервер"}
          </button>
        </>
      }
    >
      {!analysis && !error && (
        <div className="analyzing">
          <Spinner /> Проверяю моды: какие нужны серверу, а какие только для клиента…
        </div>
      )}
      {analysis && (
        <>
          <div className="summary">
            <div>{describe(analysis.instance)}</div>
            {analysis.mods.length > 0 && (
              <div>
                Модов на сервер: <b>{counts.inc}</b>, не нужны серверу: <b>{counts.exc}</b>{" "}
                <button className="link" onClick={() => setShowMods(!showMods)}>
                  {showMods ? "скрыть список" : "показать список"}
                </button>
              </div>
            )}
            {!analysis.modrinthOk && (
              <div className="warn small">Modrinth недоступен — часть модов проверена только по файлам.</div>
            )}
          </div>

          {showMods && (
            <div className="mod-review">
              <input placeholder="Поиск мода…" value={filter} onChange={(e) => setFilter(e.target.value)} />
              <div className="mod-review-list">
                {visibleMods.map((m) => (
                  <label key={m.file} className={`mod-review-item side-${m.side}`} title={`${m.file}\n${m.reason}`}>
                    <input
                      type="checkbox"
                      checked={!!include[m.file]}
                      onChange={(e) => setInclude({ ...include, [m.file]: e.target.checked })}
                    />
                    <span className="mod-review-name">{m.name}</span>
                    <span className={`badge side-${m.side}`}>{SIDE_LABEL[m.side]}</span>
                  </label>
                ))}
              </div>
            </div>
          )}

          <Field label="Название сервера">
            <input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="Мир" hint="Можно взять мир из одиночной игры и играть в нём с друзьями.">
            <select value={world} onChange={(e) => setWorld(e.target.value)}>
              <option value="">Новый мир</option>
              {analysis.worlds.map((w) => (
                <option key={w} value={w}>
                  Перенести «{w}»
                </option>
              ))}
            </select>
          </Field>
          <Field label="Память для сервера">
            <MemorySlider value={memory} onChange={setMemory} />
          </Field>
          {props.advanced && analysis.folders.length > 0 && (
            <Field label="Папки для копирования" hint="Настройки модов, скрипты, датапаки.">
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
