// Launcher settings: folders, Prism, discovered Java runtimes.
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errText, JavaRuntime, SettingsView } from "../api";
import { Field, Modal, Spinner, Toggle } from "./ui";

const SOURCE: Record<string, string> = { prism: "Prism", launcher: "скачана лаунчером", java_home: "JAVA_HOME" };

export function SettingsDialog(props: { onClose: () => void; onSaved: (s: SettingsView) => void }) {
  const [s, setS] = useState<SettingsView | null>(null);
  const [javas, setJavas] = useState<JavaRuntime[] | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    api.getSettings().then(setS).catch((e) => setError(errText(e)));
    api.listJava().then(setJavas).catch(() => setJavas([]));
  }, []);

  const browse = async (key: "serversDir" | "prismPath") => {
    const dir = await open({ directory: true });
    if (typeof dir === "string" && s) setS({ ...s, [key]: dir });
  };

  const save = async () => {
    if (!s) return;
    try {
      const saved = await api.saveSettings({
        serversDir: s.serversDir || null,
        prismPath: s.prismPath || null,
        advancedMode: s.advancedMode,
      });
      props.onSaved(saved);
      api.listJava().then(setJavas);
      setS(saved);
    } catch (e) {
      setError(errText(e));
    }
  };

  return (
    <Modal
      title="Настройки"
      onClose={props.onClose}
      wide
      footer={
        <>
          <button onClick={props.onClose}>Закрыть</button>
          <button className="primary" onClick={save} disabled={!s}>
            Сохранить
          </button>
        </>
      }
    >
      {!s ? (
        <Spinner />
      ) : (
        <>
          <Field label="Режим">
            <Toggle
              checked={s.advancedMode}
              onChange={(v) => setS({ ...s, advancedMode: v })}
              label="Расширенные настройки (для взрослых)"
            />
          </Field>
          <Field
            label="Папка с серверами"
            hint={`Сейчас: ${s.effectiveServersDir}. Уже созданные серверы при смене папки не переносятся.`}
          >
            <div className="row">
              <input
                value={s.serversDir ?? ""}
                placeholder={s.effectiveServersDir}
                onChange={(e) => setS({ ...s, serversDir: e.target.value })}
              />
              <button onClick={() => browse("serversDir")}>Обзор…</button>
            </div>
          </Field>
          <Field
            label="Prism Launcher"
            hint={
              s.prismFound
                ? `Найден: ${s.prismFound} (${s.prismDetectedBy === "manual" ? "указан вручную" : "найден автоматически"})`
                : "Не найден. Укажите папку, где лежит Prism (для портативной версии — папку с prismlauncher.exe)."
            }
          >
            <div className="row">
              <input
                value={s.prismPath ?? ""}
                placeholder="Автопоиск"
                onChange={(e) => setS({ ...s, prismPath: e.target.value })}
              />
              <button onClick={() => browse("prismPath")}>Обзор…</button>
            </div>
          </Field>
          <Field label="Найденные Java" hint="Нужная версия выбирается автоматически; если её нет — скачивается.">
            {!javas ? (
              <Spinner />
            ) : javas.length === 0 ? (
              <div className="muted">Пока нет — скачается при первом запуске.</div>
            ) : (
              <table className="java-table">
                <tbody>
                  {javas.map((j) => (
                    <tr key={j.path}>
                      <td>
                        <b>Java {j.major}</b>
                      </td>
                      <td className="muted">
                        {j.version}
                        {j.vm === "openj9" ? " · OpenJ9" : ""}
                      </td>
                      <td className="muted">{SOURCE[j.source] ?? j.source}</td>
                      <td className="path">{j.path}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </Field>
        </>
      )}
      {error && <div className="error">{error}</div>}
    </Modal>
  );
}
