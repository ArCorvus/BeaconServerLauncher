// Draws the BeaconServerLauncher logo as 32x32 pixel art: a Minecraft-like beacon
// block whose beam splits into a rainbow fan, like light through a prism.
//
// Usage: node scripts/make-logo.mjs
// Writes src/assets/logo.png (32x32, for the UI), public/logo.png (favicon) and
// scripts/logo-1024.png (source for `npx tauri icon scripts/logo-1024.png`).

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { deflateSync } from "node:zlib";

const N = 32;
const px = new Uint8Array(N * N * 4); // RGBA, transparent by default

function hex(c) {
  const v = parseInt(c.slice(1), 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
}

function set(x, y, color, alpha = 255) {
  if (x < 0 || y < 0 || x >= N || y >= N) return;
  const [r, g, b] = hex(color);
  const i = (y * N + x) * 4;
  px.set([r, g, b, alpha], i);
}

// Background tile: dark night sky with rounded (cut) corners.
const sky = ["#1f2a44", "#1c2640", "#19223a", "#161e33", "#141a2c"];
for (let y = 0; y < N; y++) {
  for (let x = 0; x < N; x++) {
    const cx = Math.min(x, N - 1 - x);
    const cy = Math.min(y, N - 1 - y);
    if (cx + cy < 2) continue; // corner
    set(x, y, sky[Math.min(sky.length - 1, Math.floor(y / 7))]);
  }
}

// A few stars.
for (const [x, y] of [[3, 4], [27, 3], [5, 13], [26, 12], [2, 22], [29, 20]]) set(x, y, "#8a97b8");

// Rainbow fan: starts narrow above the beacon and widens towards the top.
const rainbow = ["#ff4d4d", "#ff9f40", "#ffe14d", "#5fe36a", "#4db8ff", "#a77bff"];
const apex = 13; // the fan begins right above this row
const center = 16;
for (let y = 1; y < apex; y++) {
  const width = 2 + (apex - y) * 1.85;
  for (let x = 0; x < N; x++) {
    const t = (x + 0.5 - (center - width / 2)) / width;
    if (t < 0 || t >= 1) continue;
    set(x, y, rainbow[Math.floor(t * rainbow.length)]);
  }
}

// White beam from the block up to the fan.
for (let y = apex; y <= 17; y++) {
  set(15, y, "#ffffff");
  set(16, y, "#ffffff");
  if (y > apex) {
    set(14, y, "#bfeeff");
    set(17, y, "#bfeeff");
  }
}

// Beacon block: glass cube with an obsidian base and a glowing core.
const bx0 = 8, bx1 = 23, by0 = 17, by1 = 30;
for (let y = by0; y <= by1; y++) {
  for (let x = bx0; x <= bx1; x++) {
    const edge = x === bx0 || x === bx1 || y === by0 || y === by1;
    set(x, y, edge ? "#d8f6fb" : "#7fd3e0");
  }
}
// Glass highlight.
for (const [x, y] of [[9, 18], [10, 18], [11, 18], [9, 19], [9, 20]]) set(x, y, "#f0feff");
// Obsidian base.
for (let y = 26; y <= 29; y++) {
  for (let x = 10; x <= 21; x++) {
    set(x, y, y === 26 ? "#4a2d70" : (x * 7 + y * 3) % 5 === 0 ? "#1f1233" : "#2d1b47");
  }
}
// Core (nether-star-like glow).
for (let y = 18; y <= 25; y++) {
  for (let x = 11; x <= 20; x++) {
    const d = Math.abs(x + 0.5 - 16) + Math.abs(y + 0.5 - 22);
    if (d <= 1.5) set(x, y, "#ffffff");
    else if (d <= 3) set(x, y, "#c4faff");
  }
}
// The beam leaves through the top of the block.
set(15, by0, "#ffffff");
set(16, by0, "#ffffff");

// --- PNG encoding ---

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

function png(scale) {
  const size = N * scale;
  const raw = Buffer.alloc(size * (size * 4 + 1));
  for (let y = 0; y < size; y++) {
    const row = y * (size * 4 + 1);
    raw[row] = 0; // filter: none
    for (let x = 0; x < size; x++) {
      const src = (Math.floor(y / scale) * N + Math.floor(x / scale)) * 4;
      raw.set(px.subarray(src, src + 4), row + 1 + x * 4);
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr.set([8, 6, 0, 0, 0], 8); // 8-bit RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

function write(path, data) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, data);
  console.log("wrote", path);
}

write("src/assets/logo.png", png(1));
write("public/logo.png", png(1));
write("scripts/logo-1024.png", png(32));
