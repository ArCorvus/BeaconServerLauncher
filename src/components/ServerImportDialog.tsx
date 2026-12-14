// Adding an existing server from a folder or a zip archive (e.g. a CurseForge server pack).
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, describe, errText, Loader, LOADER_TITLE, McVersion, ServerAnalysis, ServerInfo } from "../api";
import { t } from "../i18n";
import { Field, MemorySlider, Modal, MoreToggle, Spinner, Toggle } from "./ui";

const LOADERS: Loader[] = ["vanilla", "fabric", "forge", "neoforge", "quilt"];

export function ServerImportDialog(props: {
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
  const [more, setMore] = useState(false);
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
    const file = await open({ filters: [{ name: t("serverImport.archive"), extensions: ["zip"] }] });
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
      title={t("serverImport.title")}
      onClose={props.onClose}
      wide
      footer={
        <>
          <button onClick={props.onClose} disabled={busy}>
            {t("common.cancel")}
          </button>
          <button className="primary" disabled={!canImport} onClick={doImport}>
            {busy ? <Spinner /> : t("serverImport.add")}
          </button>
        </>
      }
    >
      <p className="muted">
        {t("serverImport.intro")}
      </p>
      <div className="row">
        <button onClick={pickFolder}>{t("serverImport.folder")}</button>
        <button onClick={pickZip}>{t("serverImport.zip")}</button>
        <input
          value={path}
          placeholder={t("serverImport.pastePath")}
          onChange={(e) => setPath(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && analyze(path)}
        />
        <button onClick={() => analyze(path)} disabled={!path.trim() || analyzing}>
          {t("serverImport.check")}
        </button>
      </div>

      {analyzing && (
        <div className="analyzing">
          <Spinner /> {t("serverImport.analyzing")}
        </div>
      )}

      {analysis && (
        <div style={{ marginTop: 14 }}>
          <div className="summary">
            <div>
              <b>{mc ? describe({ mcVersion: mc, loader, loaderVersion: loaderVersion || null }) : t("serverImport.unknownVersion")}</b>{" "}
              <button className="link" onClick={() => setEditVersions(!editVersions)}>
                {editVersions ? t("common.hide") : t("common.change")}
              </button>
            </div>
            <div>
              {analysis.modCount > 0 ? t("common.modCount", { n: analysis.modCount }) : t("common.noMods")}
              {" · "}{analysis.hasWorld ? t("serverImport.hasWorld") : t("serverImport.noWorld")}
              {" · "}{analysis.kind === "dir" && analysis.ready ? t("serverImport.ready") : t("serverImport.needsLoader")}
            </div>
            {analysis.warnings.map((w) => (
              <div key={w} className="warn small">
                {w}
              </div>
            ))}
            {more && analysis.notes.length > 0 && (
              <div className="muted small">{t("serverImport.found", { notes: analysis.notes.join("; ") })}</div>
            )}
          </div>

          {editVersions && (
            <div className="form-grid">
              <Field label={t("common.mcVersion")}>
                <input list="mc-versions" value={mc} onChange={(e) => setMc(e.target.value)} placeholder={t("serverImport.mcPlaceholder")} />
                <datalist id="mc-versions">
                  {versions.map((v) => (
                    <option key={v.id} value={v.id} />
                  ))}
                </datalist>
              </Field>
              <Field label={t("serverImport.loader")}>
                <select value={loader} onChange={(e) => setLoader(e.target.value as Loader)}>
                  {LOADERS.map((l) => (
                    <option key={l} value={l}>
                      {l === "vanilla" ? t("serverImport.vanilla") : LOADER_TITLE[l]}
                    </option>
                  ))}
                </select>
              </Field>
              {loader !== "vanilla" && (
                <Field label={t("common.loaderVersion", { loader: LOADER_TITLE[loader] })} hint={t("serverImport.emptyRecommended")}>
                  <input value={loaderVersion} onChange={(e) => setLoaderVersion(e.target.value)} />
                </Field>
              )}
            </div>
          )}

          <Field label={t("common.serverName")}>
            <input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>

          {analysis.kind === "dir" && (
            <Field
              label={t("serverImport.where")}
              hint={
                inPlace
                  ? t("serverImport.inPlaceHint")
                  : t("serverImport.copyHint")
              }
            >
              <div className="segmented">
                <button className={!inPlace ? "active" : ""} onClick={() => setInPlace(false)}>
                  {t("serverImport.copy")}
                </button>
                <button className={inPlace ? "active" : ""} onClick={() => setInPlace(true)}>
                  {t("serverImport.inPlace")}
                </button>
              </div>
            </Field>
          )}

          <Field
            label={t("common.memory")}
            hint={analysis.packMemory ? t("serverImport.packMemory", { gb: Math.round(analysis.packMemory / 1024) }) : undefined}
          >
            <MemorySlider value={memory} onChange={setMemory} />
          </Field>

          {(analysis.notes.length > 0 || !!analysis.packJvmArgs) && (
            <MoreToggle open={more} onToggle={() => setMore(!more)} />
          )}
          {more && analysis.packJvmArgs && (
            <Field label={t("serverImport.packJvm")} hint={analysis.packJvmArgs}>
              <Toggle checked={useJvmArgs} onChange={setUseJvmArgs} label={t("serverImport.useJvm")} />
            </Field>
          )}
        </div>
      )}
      {error && <div className="error">{error}</div>}
    </Modal>
  );
}
