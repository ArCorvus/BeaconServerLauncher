// Launcher settings: language, behaviour, folders, Prism, discovered Java runtimes.
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errText, JavaRuntime, SettingsView } from "../api";
import { DEFAULT_LANGUAGE, LANGUAGES, t } from "../i18n";
import { Field, Modal, Spinner, Toggle } from "./ui";

const javaSource = (s: string) => (s === "launcher" ? t("settings.javaDownloaded") : s === "prism" ? "Prism" : s === "java_home" ? "JAVA_HOME" : s);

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
        language: s.language || null,
        openConsoleOnStart: s.openConsoleOnStart,
        checkUpdates: s.checkUpdates,
        curseforgeApiKey: s.curseforgeApiKey?.trim() || null,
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
      title={t("settings.title")}
      onClose={props.onClose}
      wide
      footer={
        <>
          <button onClick={props.onClose}>{t("common.close")}</button>
          <button className="primary" onClick={save} disabled={!s}>
            {t("common.save")}
          </button>
        </>
      }
    >
      {!s ? (
        <Spinner />
      ) : (
        <>
          <Field label={t("settings.language")}>
            <select value={s.language || DEFAULT_LANGUAGE} onChange={(e) => setS({ ...s, language: e.target.value })}>
              {LANGUAGES.map((l) => (
                <option key={l.code} value={l.code}>
                  {l.name}
                </option>
              ))}
            </select>
          </Field>
          <Field
            label={t("settings.mode")}
            hint={s.portableDir ? t("settings.portable", { path: s.portableDir }) : undefined}
          >
            <div className="toggles">
              <Toggle
                checked={s.openConsoleOnStart}
                onChange={(v) => setS({ ...s, openConsoleOnStart: v })}
                label={t("settings.openConsole")}
              />
              <Toggle
                checked={s.checkUpdates}
                onChange={(v) => setS({ ...s, checkUpdates: v })}
                label={t("settings.checkUpdates")}
              />
            </div>
          </Field>
          <Field
            label={t("settings.serversDir")}
            hint={t("settings.serversDirHint", { path: s.effectiveServersDir })}
          >
            <div className="row">
              <input
                value={s.serversDir ?? ""}
                placeholder={s.effectiveServersDir}
                onChange={(e) => setS({ ...s, serversDir: e.target.value })}
              />
              <button onClick={() => browse("serversDir")}>{t("common.browse")}</button>
            </div>
          </Field>
          <Field
            label="Prism Launcher"
            hint={
              s.prismFound
                ? t("settings.prismFound", {
                    path: s.prismFound,
                    how: s.prismDetectedBy === "manual" ? t("settings.prismManual") : t("settings.prismAuto"),
                  })
                : t("settings.prismNotFound")
            }
          >
            <div className="row">
              <input
                value={s.prismPath ?? ""}
                placeholder={t("settings.autoDetect")}
                onChange={(e) => setS({ ...s, prismPath: e.target.value })}
              />
              <button onClick={() => browse("prismPath")}>{t("common.browse")}</button>
            </div>
          </Field>
          <Field label={t("settings.cfKey")} hint={t("settings.cfKeyHint")}>
            <div className="row">
              <input
                type="password"
                value={s.curseforgeApiKey ?? ""}
                placeholder={t("modsrc.cfKeyPlaceholder")}
                onChange={(e) => setS({ ...s, curseforgeApiKey: e.target.value })}
              />
              <button onClick={() => api.openUrl("https://console.curseforge.com/")}>{t("modsrc.cfKeyGet")}</button>
            </div>
          </Field>
          <Field label={t("settings.javas")} hint={t("settings.javasHint")}>
            {!javas ? (
              <Spinner />
            ) : javas.length === 0 ? (
              <div className="muted">{t("settings.noJava")}</div>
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
                      <td className="muted">{javaSource(j.source)}</td>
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
