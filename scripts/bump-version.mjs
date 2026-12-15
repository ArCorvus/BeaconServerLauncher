// Raises the app version in every file that holds it and prints the new version.
//
//   node scripts/bump-version.mjs patch   0.1.1 -> 0.1.2 (default)
//   node scripts/bump-version.mjs minor   0.1.1 -> 0.2.0
//   node scripts/bump-version.mjs major   0.1.1 -> 1.0.0
//   node scripts/bump-version.mjs 0.3.0   sets the version as given
//
// Only the version lines are replaced, so formatting and line endings stay as they are.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const conf = join(root, "src-tauri", "tauri.conf.json");

const current = JSON.parse(readFileSync(conf, "utf8")).version;
const step = process.argv[2] ?? "patch";
const next = nextVersion(current, step);

// [file, pattern of the version line]
const places = [
  ["package.json", /^([ \t]*"version":\s*")[^"]+(")/m],
  // The top-level version and the root package entry ("packages" -> "").
  ["package-lock.json", /^( {2}"version":\s*")[^"]+(")/m],
  ["package-lock.json", /^( {6}"version":\s*")[^"]+(")/m],
  ["src-tauri/tauri.conf.json", /^([ \t]*"version":\s*")[^"]+(")/m],
  ["src-tauri/Cargo.toml", /^(version\s*=\s*")[^"]+(")/m],
  ["src-tauri/Cargo.lock", /^(name = "mcsrv"\r?\nversion = ")[^"]+(")/m],
];

for (const [file, pattern] of places) {
  const path = join(root, file);
  const text = readFileSync(path, "utf8");
  if (!pattern.test(text)) fail(`no version line found in ${file}`);
  writeFileSync(path, text.replace(pattern, `$1${next}$2`));
}

console.log(next);

function nextVersion(version, step) {
  if (/^\d+\.\d+\.\d+$/.test(step)) return step;
  const m = /^(\d+)\.(\d+)\.(\d+)/.exec(version);
  if (!m) fail(`unexpected version ${version}`);
  const [major, minor, patch] = m.slice(1).map(Number);
  switch (step) {
    case "major": return `${major + 1}.0.0`;
    case "minor": return `${major}.${minor + 1}.0`;
    case "patch": return `${major}.${minor}.${patch + 1}`;
    default: fail(`unknown step "${step}": use patch, minor, major or a version like 1.2.3`);
  }
}

function fail(message) {
  console.error(`bump-version: ${message}`);
  process.exit(1);
}
