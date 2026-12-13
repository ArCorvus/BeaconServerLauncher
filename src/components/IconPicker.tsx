// Choosing a server icon: one of the block icons or a picture file.
import { open } from "@tauri-apps/plugin-dialog";
import { t } from "../i18n";
import { BlockIcon, ICON_KEYS } from "./BlockIcon";

export const PICTURE_EXTENSIONS = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];

export function IconPicker(props: {
  value: string;
  /** Picture of the current custom icon (data: URL), if any. */
  customData?: string | null;
  /** File name of a picture chosen but not applied yet. */
  pendingFile?: string | null;
  size?: number;
  onPick: (key: string) => void;
  onFile: (path: string) => void;
}) {
  const size = props.size ?? 28;
  const browse = async () => {
    const file = await open({ filters: [{ name: t("icon.pictures"), extensions: PICTURE_EXTENSIONS }] });
    if (typeof file === "string") props.onFile(file);
  };
  const custom = props.value === "custom";
  return (
    <div className="icon-picker">
      {ICON_KEYS.map((k) => (
        <button key={k} className={`icon-choice ${props.value === k ? "active" : ""}`} onClick={() => props.onPick(k)}>
          <BlockIcon name={k} size={size} />
        </button>
      ))}
      {props.customData && (
        <button className={`icon-choice ${custom ? "active" : ""}`} onClick={() => props.onPick("custom")} title={t("icon.yourPicture")}>
          <img src={props.customData} width={size} height={size} className="block-icon" alt="" draggable={false} />
        </button>
      )}
      <button className={`icon-file ${custom && !props.customData ? "active" : ""}`} onClick={browse} title={props.pendingFile ?? undefined}>
        🖼 {props.pendingFile ? props.pendingFile.split(/[\\/]/).pop() : t("icon.fromFile")}
      </button>
    </div>
  );
}
