// Creating a new server.
import { useEffect, useState } from "react";
import { api, errText, Loader, LOADER_TITLE, LoaderVersions, McVersion, ServerInfo } from "../api";
import { t } from "../i18n";
import { IconPicker } from "./IconPicker";
import { Field, MemorySlider, Modal, MoreToggle, Spinner } from "./ui";

export function CreateDialog(props: { onClose: () => void; onCreated: (s: ServerInfo) => void }) {
  const [more, setMore] = useState(false);
  const [name, setName] = useState(() => t("create.defaultName"));
  const [icon, setIcon] = useState("grass");
  const [iconFile, setIconFile] = useState<string | null>(null);
  const [snapshots, setSnapshots] = useState(false);
  const [versions, setVersions] = useState<McVersion[] | null>(null);
  const [mc, setMc] = useState("");
  const [loader, setLoader] = useState<Loader>("vanilla");
  const [lv, setLv] = useState<LoaderVersions | null>(null);
  const [lvLoading, setLvLoading] = useState(false);
  const [loaderVersion, setLoaderVersion] = useState("");
  const [memory, setMemory] = useState(2048);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api
      .mcVersions(snapshots)
      .then((v) => {
        setVersions(v);
        setMc((cur) => (cur && v.some((x) => x.id === cur) ? cur : v[0]?.id ?? ""));
      })
      .catch((e) => setError(errText(e)));
  }, [snapshots]);

  useEffect(() => {
    setLoaderVersion("");
    if (loader === "vanilla" || !mc) {
      setLv(null);
      return;
    }
    setLvLoading(true);
    setLv(null);
    let alive = true;
    api
      .loaderVersions(loader, mc)
      .then((r) => alive && setLv(r))
      .catch((e) => alive && setError(errText(e)))
      .finally(() => alive && setLvLoading(false));
    return () => {
      alive = false;
    };
  }, [loader, mc]);

  useEffect(() => setMemory(loader === "vanilla" ? 2048 : 4096), [loader]);

  const loaders: Loader[] = ["vanilla", "fabric", "forge", "neoforge", "quilt"];
  const unsupported = loader !== "vanilla" && !lvLoading && lv !== null && lv.versions.length === 0;
  const canCreate = !!name.trim() && !!mc && !busy && !unsupported && !lvLoading;

  const create = async () => {
    setBusy(true);
    setError("");
    try {
      let s = await api.createServer({
        name,
        mcVersion: mc,
        loader,
        loaderVersion: loaderVersion || null,
        memoryMb: memory,
        icon: iconFile ? "grass" : icon,
      });
      if (iconFile) {
        try {
          s = await api.setServerIcon(s.id, iconFile);
        } catch {
          /* the server exists; the icon can be set again on its page */
        }
      }
      props.onCreated(s);
    } catch (e) {
      setError(errText(e));
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t("create.title")}
      onClose={props.onClose}
      footer={
        <>
          <button onClick={props.onClose}>{t("common.cancel")}</button>
          <button className="primary" disabled={!canCreate} onClick={create}>
            {busy ? <Spinner /> : t("common.create")}
          </button>
        </>
      }
    >
      <Field label={t("main.name")}>
        <input value={name} onChange={(e) => setName(e.target.value)} autoFocus />
      </Field>
      <Field label={t("common.icon")}>
        <IconPicker
          value={iconFile ? "custom" : icon}
          pendingFile={iconFile}
          size={32}
          onPick={(k) => {
            setIcon(k);
            setIconFile(null);
          }}
          onFile={setIconFile}
        />
      </Field>
      <Field label={t("common.mcVersion")}>
        <div className="row">
          {versions ? (
            <select value={mc} onChange={(e) => setMc(e.target.value)}>
              {versions.map((v) => (
                <option key={v.id} value={v.id}>
                  {v.id}
                  {v.kind === "snapshot" ? ` (${t("create.snapshot")})` : ""}
                </option>
              ))}
            </select>
          ) : (
            <Spinner />
          )}
          {more && (
            <label className="check">
              <input type="checkbox" checked={snapshots} onChange={(e) => setSnapshots(e.target.checked)} />
              {t("create.snapshots")}
            </label>
          )}
        </div>
      </Field>
      <Field
        label={t("tab.mods")}
        hint={t(`loaderHint.${loader}`)}
      >
        <div className="segmented">
          {loaders.map((l) => (
            <button key={l} className={loader === l ? "active" : ""} onClick={() => setLoader(l)}>
              {l === "vanilla" ? t("create.noMods") : LOADER_TITLE[l]}
            </button>
          ))}
        </div>
      </Field>
      {loader !== "vanilla" && (
        <Field label={t("common.loaderVersion", { loader: LOADER_TITLE[loader] })}>
          {lvLoading ? (
            <Spinner />
          ) : unsupported ? (
            <div className="warn">
              {t("create.unsupported", { loader: LOADER_TITLE[loader], mc })}
            </div>
          ) : more && lv ? (
            <select value={loaderVersion} onChange={(e) => setLoaderVersion(e.target.value)}>
              <option value="">{t("create.recommendedOption", { version: lv.recommended ?? "—" })}</option>
              {lv.versions.map((v) => (
                <option key={v} value={v}>
                  {v}
                </option>
              ))}
            </select>
          ) : (
            <div className="muted">{t("create.recommended", { version: lv?.recommended ?? "—" })}</div>
          )}
        </Field>
      )}
      <Field label={t("common.memory")} hint={t("create.memoryHint")}>
        <MemorySlider value={memory} onChange={setMemory} />
      </Field>
      <MoreToggle open={more} onToggle={() => setMore(!more)} />
      {error && <div className="error">{error}</div>}
    </Modal>
  );
}
