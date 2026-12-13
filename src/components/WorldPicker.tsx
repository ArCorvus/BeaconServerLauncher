// Choosing which world the server loads: one of the existing worlds or a new one.
import { useEffect, useState } from "react";
import { api, errText, ServerInfo, WorldInfo } from "../api";
import { Field } from "./ui";

function playedText(w: WorldInfo): string {
  if (!w.exists) return "создастся при запуске";
  if (!w.lastPlayed) return "";
  const d = new Date(w.lastPlayed * 1000);
  return "играли " + d.toLocaleString("ru-RU", { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit" });
}

export function WorldPicker({ server: s }: { server: ServerInfo }) {
  const [worlds, setWorlds] = useState<WorldInfo[] | null>(null);
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState("");
  const [seed, setSeed] = useState("");
  const [error, setError] = useState("");
  const locked = s.status !== "stopped";

  const load = () => api.listWorlds(s.id).then(setWorlds).catch((e) => setError(errText(e)));
  useEffect(() => {
    setCreating(false);
    setError("");
    load();
  }, [s.id, s.status]);

  const choose = async (name: string, newSeed?: string) => {
    setError("");
    try {
      await api.selectWorld(s.id, name, newSeed);
      setCreating(false);
      setNewName("");
      setSeed("");
      await load();
    } catch (e) {
      setError(errText(e));
    }
  };

  if (!worlds) return null;
  return (
    <Field
      label="Мир"
      hint={
        locked
          ? "Чтобы сменить мир, остановите сервер."
          : "Сервер запустится с выбранным миром. Остальные миры сохраняются — к ним можно вернуться."
      }
    >
      <div className="world-list">
        {worlds.map((w) => (
          <button
            key={w.name}
            className={`world-card ${w.current ? "active" : ""}`}
            disabled={locked && !w.current}
            onClick={() => !w.current && choose(w.name)}
            title={w.current ? "Этот мир выбран" : "Играть в этом мире"}
          >
            <span className="world-name">
              {w.current ? "● " : ""}
              {w.name}
            </span>
            <span className="muted small">{playedText(w)}</span>
          </button>
        ))}
        {!creating && (
          <button className="world-card new" disabled={locked} onClick={() => setCreating(true)}>
            <span className="world-name">+ Новый мир</span>
            <span className="muted small">с чистого листа</span>
          </button>
        )}
      </div>
      {creating && (
        <div className="world-new">
          <input
            autoFocus
            value={newName}
            placeholder="Название нового мира"
            onChange={(e) => setNewName(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && newName.trim() && choose(newName, seed)}
          />
          <input
            value={seed}
            placeholder="Ключ генерации (необязательно)"
            title="Одинаковый ключ — одинаковый мир. Можно оставить пустым."
            onChange={(e) => setSeed(e.target.value)}
          />
          <button className="primary" disabled={!newName.trim()} onClick={() => choose(newName, seed)}>
            Создать
          </button>
          <button onClick={() => setCreating(false)}>Отмена</button>
        </div>
      )}
      {error && <div className="error inline">{error}</div>}
    </Field>
  );
}
