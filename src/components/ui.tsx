// Small shared UI elements.
import { ReactNode, useEffect } from "react";
import { t } from "../i18n";

export function Modal(props: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  wide?: boolean;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && props.onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [props.onClose]);
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && props.onClose()}>
      <div className={`modal ${props.wide ? "wide" : ""}`}>
        <div className="modal-head">
          <h2>{props.title}</h2>
          <button className="icon-btn" onClick={props.onClose} title={t("common.close")}>
            ✕
          </button>
        </div>
        <div className="modal-body">{props.children}</div>
        {props.footer && <div className="modal-foot">{props.footer}</div>}
      </div>
    </div>
  );
}

export function Toggle(props: { checked: boolean; onChange: (v: boolean) => void; label?: ReactNode; disabled?: boolean }) {
  return (
    <label className={`toggle ${props.disabled ? "disabled" : ""}`}>
      <input
        type="checkbox"
        checked={props.checked}
        disabled={props.disabled}
        onChange={(e) => props.onChange(e.target.checked)}
      />
      <span className="track">
        <span className="thumb" />
      </span>
      {props.label && <span className="toggle-label">{props.label}</span>}
    </label>
  );
}

export function Field(props: { label: ReactNode; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="field">
      <div className="field-label">{props.label}</div>
      <div className="field-control">{props.children}</div>
      {props.hint && <div className="field-hint">{props.hint}</div>}
    </div>
  );
}

export function Spinner() {
  return <span className="spinner" />;
}

export function MemorySlider(props: { value: number; onChange: (mb: number) => void }) {
  const gb = props.value / 1024;
  return (
    <div className="memory">
      <input
        type="range"
        min={1}
        max={16}
        step={0.5}
        value={gb}
        onChange={(e) => props.onChange(Math.round(parseFloat(e.target.value) * 1024))}
      />
      <span className="memory-value">{t("common.gb", { n: gb % 1 === 0 ? gb.toFixed(0) : gb.toFixed(1) })}</span>
    </div>
  );
}

/** "More options" switch that reveals settings most people do not need. */
export function MoreToggle(props: { open: boolean; onToggle: () => void }) {
  return (
    <button className="ghost small more-toggle" onClick={props.onToggle}>
      {props.open ? `▾ ${t("common.lessOptions")}` : `▸ ${t("common.moreOptions")}`}
    </button>
  );
}
