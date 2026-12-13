// Создание нового сервера.
import { useEffect, useState } from "react";
import { api, errText, Loader, LOADER_TITLE, LoaderVersions, McVersion, ServerInfo } from "../api";
import { BlockIcon, ICON_KEYS } from "./BlockIcon";
import { Field, MemorySlider, Modal, Spinner } from "./ui";

export function CreateDialog(props: { advanced: boolean; onClose: () => void; onCreated: (s: ServerInfo) => void }) {
  const [name, setName] = useState("Мой сервер");
  const [icon, setIcon] = useState("grass");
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

  const loaders: Loader[] = props.advanced
    ? ["vanilla", "fabric", "forge", "neoforge", "quilt"]
    : ["vanilla", "fabric", "forge", "neoforge"];
  const unsupported = loader !== "vanilla" && !lvLoading && lv !== null && lv.versions.length === 0;
  const canCreate = !!name.trim() && !!mc && !busy && !unsupported && !lvLoading;

  const create = async () => {
    setBusy(true);
    setError("");
    try {
      const s = await api.createServer({
        name,
        mcVersion: mc,
        loader,
        loaderVersion: loaderVersion || null,
        memoryMb: memory,
        icon,
      });
      props.onCreated(s);
    } catch (e) {
      setError(errText(e));
      setBusy(false);
    }
  };

  return (
    <Modal
      title="Новый сервер"
      onClose={props.onClose}
      footer={
        <>
          <button onClick={props.onClose}>Отмена</button>
          <button className="primary" disabled={!canCreate} onClick={create}>
            {busy ? <Spinner /> : "Создать"}
          </button>
        </>
      }
    >
      <Field label="Название">
        <input value={name} onChange={(e) => setName(e.target.value)} autoFocus />
      </Field>
      <Field label="Значок">
        <div className="icon-picker">
          {ICON_KEYS.map((k) => (
            <button key={k} className={`icon-choice ${icon === k ? "active" : ""}`} onClick={() => setIcon(k)}>
              <BlockIcon name={k} size={32} />
            </button>
          ))}
        </div>
      </Field>
      <Field label="Версия Minecraft">
        <div className="row">
          {versions ? (
            <select value={mc} onChange={(e) => setMc(e.target.value)}>
              {versions.map((v) => (
                <option key={v.id} value={v.id}>
                  {v.id}
                  {v.kind === "snapshot" ? " (снапшот)" : ""}
                </option>
              ))}
            </select>
          ) : (
            <Spinner />
          )}
          {props.advanced && (
            <label className="check">
              <input type="checkbox" checked={snapshots} onChange={(e) => setSnapshots(e.target.checked)} />
              снапшоты
            </label>
          )}
        </div>
      </Field>
      <Field
        label="Моды"
        hint={
          loader === "vanilla"
            ? "Обычный Minecraft без модов."
            : loader === "fabric"
              ? "Fabric — лёгкий загрузчик, много модов на Modrinth."
              : loader === "forge"
                ? "Forge — классический загрузчик, большинство больших модпаков."
                : loader === "neoforge"
                  ? "NeoForge — современная версия Forge (для новых версий Minecraft)."
                  : "Quilt — совместим с большинством модов Fabric."
        }
      >
        <div className="segmented">
          {loaders.map((l) => (
            <button key={l} className={loader === l ? "active" : ""} onClick={() => setLoader(l)}>
              {l === "vanilla" ? "Без модов" : LOADER_TITLE[l]}
            </button>
          ))}
        </div>
      </Field>
      {loader !== "vanilla" && (
        <Field label={`Версия ${LOADER_TITLE[loader]}`}>
          {lvLoading ? (
            <Spinner />
          ) : unsupported ? (
            <div className="warn">
              {LOADER_TITLE[loader]} нет для Minecraft {mc}. Выберите другую версию.
            </div>
          ) : props.advanced && lv ? (
            <select value={loaderVersion} onChange={(e) => setLoaderVersion(e.target.value)}>
              <option value="">Рекомендуемая ({lv.recommended})</option>
              {lv.versions.map((v) => (
                <option key={v} value={v}>
                  {v}
                </option>
              ))}
            </select>
          ) : (
            <div className="muted">Рекомендуемая: {lv?.recommended ?? "—"}</div>
          )}
        </Field>
      )}
      <Field label="Память для сервера" hint="Для модпаков обычно нужно 4–8 ГБ.">
        <MemorySlider value={memory} onChange={setMemory} />
      </Field>
      {error && <div className="error">{error}</div>}
    </Modal>
  );
}
