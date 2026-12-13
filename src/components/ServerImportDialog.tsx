// Adding an existing server from a folder or a zip archive (e.g. a CurseForge server pack).
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, describe, errText, Loader, LOADER_TITLE, McVersion, ServerAnalysis, ServerInfo } from "../api";
import { Field, MemorySlider, Modal, Spinner, Toggle } from "./ui";

const LOADERS: Loader[] = ["vanilla", "fabric", "forge", "neoforge", "quilt"];

export function ServerImportDialog(props: {
  advanced: boolean;
  onClose: () => void;
  onImported: (s: ServerInfo) => void;
}) {
  const [path, setPath] = useState("");
  const [analysis, setAnalysis] = useState<ServerAnalysis | null>(null);
  const [analyzing, setAnalyzing] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  // Editable values (prefilled from the analysis).
  const [name, setName] = useState("");
  const [mc, setMc] = useState("");
  const [loader, setLoader] = useState<Loader>("vanilla");
  const [loaderVersion, setLoaderVersion] = useState("");
  const [memory, setMemory] = useState(4096);
  const [inPlace, setInPlace] = useState(false);
  const [useJvmArgs, setUseJvmArgs] = useState(false);
  const [editVersions, setEditVersions] = useState(false);
  const [versions, setVersions] = useState<McVersion[]>([]);

  const analyze = async (p: string) => {
    if (!p.trim()) return;
    setPath(p);
    setAnalysis(null);
    setError("");
    setAnalyzing(true);
    try {
      const a = await api.serverAnalyze(p);
      setAnalysis(a);
      setName(a.name);
      setMc(a.mcVersion ?? "");
      setLoader(a.loader ?? "vanilla");
      setLoaderVersion(a.loaderVersion ?? "");
      setMemory(a.suggestedMemory);
      setInPlace(false);
      setUseJvmArgs(false);
      setEditVersions(!a.mcVersion);
    } catch (e) {
      setError(errText(e));
    } finally {
      setAnalyzing(false);
    }
  };

  useEffect(() => {
    if (editVersions && versions.length === 0) {
      api.mcVersions(true).then(setVersions).catch(() => {});
    }
  }, [editVersions]);

  const pickFolder = async () => {
    const dir = await open({ directory: true });
    if (typeof dir === "string") analyze(dir);
  };
  const pickZip = async () => {
    const file = await open({ filters: [{ name: "Архив сервера", extensions: ["zip"] }] });
    if (typeof file === "string") analyze(file);
  };

  const doImport = async () => {
    if (!analysis) return;
    setBusy(true);
    setError("");
    try {
      const s = await api.serverImport({
        source: analysis.source,
        name,
        mcVersion: mc,
        loader,
        loaderVersion: loader === "vanilla" ? null : loaderVersion || null,
        memoryMb: memory,
        jvmArgs: useJvmArgs ? analysis.packJvmArgs ?? null : null,
        inPlace: analysis.kind === "dir" && inPlace,
      });
      props.onImported(s);
    } catch (e) {
      setError(errText(e));
      setBusy(false);
    }
  };

  const canImport = !!analysis && !!mc.trim() && !!name.trim() && !busy;

  return (
    <Modal
      title="Готовый сервер из папки или архива"
      onClose={props.onClose}
      wide
      footer={
        <>
          <button onClick={props.onClose} disabled={busy}>
            Отмена
          </button>
          <button className="primary" disabled={!canImport} onClick={doImport}>
            {busy ? <Spinner /> : "Добавить сервер"}
          </button>
        </>
      }
    >
      <p className="muted">
        Выберите папку с сервером или архив .zip — например, «Server Pack», скачанный с CurseForge.
      </p>
      <div className="row">
        <button onClick={pickFolder}>📁 Папка…</button>
        <button onClick={pickZip}>📦 Архив .zip…</button>
        <input
          value={path}
          placeholder="или вставьте путь"
          onChange={(e) => setPath(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && analyze(path)}
        />
        <button onClick={() => analyze(path)} disabled={!path.trim() || analyzing}>
          Проверить
        </button>
      </div>

      {analyzing && (
        <div className="analyzing">
          <Spinner /> Смотрю, что за сервер…
        </div>
      )}

      {analysis && (
        <div style={{ marginTop: 14 }}>
          <div className="summary">
            <div>
              <b>{mc ? describe({ mcVersion: mc, loader, loaderVersion: loaderVersion || null }) : "Версия не определена"}</b>{" "}
              <button className="link" onClick={() => setEditVersions(!editVersions)}>
                {editVersions ? "скрыть" : "изменить"}
              </button>
            </div>
            <div>
              {analysis.modCount > 0 ? `Модов: ${analysis.modCount}` : "Без модов"}
              {analysis.hasWorld ? " · есть мир" : " · мир создастся при первом запуске"}
              {analysis.kind === "dir" && analysis.ready ? " · всё установлено" : " · загрузчик установится автоматически"}
            </div>
            {analysis.warnings.map((w) => (
              <div key={w} className="warn small">
                {w}
              </div>
            ))}
            {props.advanced && analysis.notes.length > 0 && (
              <div className="muted small">Найдено: {analysis.notes.join("; ")}</div>
            )}
          </div>

          {editVersions && (
            <div className="form-grid">
              <Field label="Версия Minecraft">
                <input list="mc-versions" value={mc} onChange={(e) => setMc(e.target.value)} placeholder="например, 1.20.1" />
                <datalist id="mc-versions">
                  {versions.map((v) => (
                    <option key={v.id} value={v.id} />
                  ))}
                </datalist>
              </Field>
              <Field label="Загрузчик">
                <select value={loader} onChange={(e) => setLoader(e.target.value as Loader)}>
                  {LOADERS.map((l) => (
                    <option key={l} value={l}>
                      {l === "vanilla" ? "Без модов (Vanilla)" : LOADER_TITLE[l]}
                    </option>
                  ))}
                </select>
              </Field>
              {loader !== "vanilla" && (
                <Field label={`Версия ${LOADER_TITLE[loader]}`} hint="Пусто — рекомендуемая.">
                  <input value={loaderVersion} onChange={(e) => setLoaderVersion(e.target.value)} />
                </Field>
              )}
            </div>
          )}

          <Field label="Название сервера">
            <input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>

          {analysis.kind === "dir" && (
            <Field
              label="Где хранить файлы"
              hint={
                inPlace
                  ? "Лаунчер будет запускать сервер прямо из этой папки. При удалении из лаунчера файлы останутся."
                  : "В папку лаунчера попадёт копия; исходная папка останется как есть."
              }
            >
              <div className="segmented">
                <button className={!inPlace ? "active" : ""} onClick={() => setInPlace(false)}>
                  Скопировать в лаунчер
                </button>
                <button className={inPlace ? "active" : ""} onClick={() => setInPlace(true)}>
                  Оставить на месте
                </button>
              </div>
            </Field>
          )}

          <Field
            label="Память для сервера"
            hint={analysis.packMemory ? `Сборка рекомендует ${Math.round(analysis.packMemory / 1024)} ГБ.` : undefined}
          >
            <MemorySlider value={memory} onChange={setMemory} />
          </Field>

          {props.advanced && analysis.packJvmArgs && (
            <Field label="Аргументы JVM из сборки" hint={analysis.packJvmArgs}>
              <Toggle checked={useJvmArgs} onChange={setUseJvmArgs} label="Использовать (можно поменять потом)" />
            </Field>
          )}
        </div>
      )}
      {error && <div className="error">{error}</div>}
    </Modal>
  );
}
