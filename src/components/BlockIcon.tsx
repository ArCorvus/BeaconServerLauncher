// Pixel server icons (8×8), hand-drawn.

const PALETTE: Record<string, string> = {
  G: "#62b23d", g: "#4a8f2b", D: "#8b5a2b", d: "#6b4421",
  S: "#8a8a8a", s: "#6e6e6e", C: "#4fe3e0", c: "#2bb6b3",
  W: "#a8742f", w: "#7c531f", Y: "#e8c23a", K: "#2a1a0c",
  R: "#d23a2a", r: "#a02418", L: "#f0f0f0", k: "#1d1d1d",
  O: "#e8892a", o: "#b8621a", V: "#3f7a26", P: "#7a3fd1", p: "#4b2391",
};

const ICONS: Record<string, string[]> = {
  grass: ["GGGGGGGG", "GgGGgGGg", "gDgGDgDg", "DDDDDDDD", "DdDDDdDD", "DDdDDDDd", "DDDDdDDD", "dDDDDDdD"],
  chest: ["wwwwwwww", "wWWWWWWw", "wWWWWWWw", "kkkYYkkk", "wWWYYWWw", "wWWWWWWw", "wWWWWWWw", "wwwwwwww"],
  diamond: ["SSsSSSsS", "SCcSSsSS", "SSCSSSCs", "sSSSsSCS", "SSsSSSSS", "SCSSCcSs", "SSCSSCSS", "sSSsSSSS"],
  tnt: ["RRrRRrRR", "RrRRrRRr", "LLLLLLLL", "LkLkkLkL", "LkLkLkkL", "LLLLLLLL", "RRrRRrRR", "RrRRrRRr"],
  creeper: ["GGgGGgGG", "GkkGGkkG", "GkkGGkkG", "gGGkkGGg", "GGkkkkGG", "GGkkkkGg", "GgkGGkGG", "GGGgGGgG"],
  pumpkin: ["oOOVVOOo", "OOOOOOOO", "OkkOOkkO", "OkkOOkkO", "OOOOOOOO", "OkOkkOkO", "OOkkkkOO", "oOOOOOOo"],
  portal: ["kkkkkkkk", "kPPpPPPk", "kPpPPpPk", "kPPPpPPk", "kpPPPPpk", "kPPpPPPk", "kPpPPpPk", "kkkkkkkk"],
};

export const ICON_KEYS = Object.keys(ICONS);

export function BlockIcon({ name, size = 40 }: { name: string; size?: number }) {
  const rows = ICONS[name] ?? ICONS.grass;
  return (
    <svg width={size} height={size} viewBox="0 0 8 8" shapeRendering="crispEdges" className="block-icon">
      {rows.flatMap((row, y) =>
        [...row].map((ch, x) => <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} fill={PALETTE[ch] ?? "#000"} />),
      )}
    </svg>
  );
}

/** Server icon: a custom picture if the server has one, otherwise a block icon. */
export function ServerIcon({ server, size = 40 }: { server: { icon: string; iconData?: string | null }; size?: number }) {
  if (server.icon === "custom" && server.iconData) {
    return <img src={server.iconData} width={size} height={size} className="block-icon" alt="" draggable={false} />;
  }
  return <BlockIcon name={server.icon} size={size} />;
}
