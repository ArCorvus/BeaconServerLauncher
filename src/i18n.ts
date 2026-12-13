// UI translations. Every src/locales/<code>.json is picked up automatically (the backend
// embeds the same files), so adding a language means adding one file. "_language" holds the
// language's own name; placeholders look like {name}. Missing keys fall back to English.
import { createElement, Fragment, ReactNode } from "react";

type Dict = Record<string, string>;

const files = import.meta.glob<Dict>("./locales/*.json", { eager: true, import: "default" });

export const DEFAULT_LANGUAGE = "en";

export const LANGUAGES = Object.entries(files)
  .map(([path, dict]) => {
    const code = path.slice(path.lastIndexOf("/") + 1, -".json".length);
    return { code, name: dict._language ?? code, dict };
  })
  .sort((a, b) => a.name.localeCompare(b.name));

const byCode: Record<string, Dict> = Object.fromEntries(LANGUAGES.map((l) => [l.code, l.dict]));

let current = DEFAULT_LANGUAGE;

export function setLanguage(code?: string | null) {
  current = code && byCode[code] ? code : DEFAULT_LANGUAGE;
  document.documentElement.lang = current;
}

export function language() {
  return current;
}

function raw(key: string): string {
  return byCode[current]?.[key] ?? byCode[DEFAULT_LANGUAGE]?.[key] ?? key;
}

/** Translated text with {placeholders} filled in. */
export function t(key: string, params?: Record<string, string | number>): string {
  return raw(key).replace(/\{(\w+)\}/g, (m, name) => (params && name in params ? String(params[name]) : m));
}

/** Like t(), but placeholders may be React elements (bold names, links). */
export function tx(key: string, params: Record<string, ReactNode>): ReactNode {
  const parts = raw(key).split(/\{(\w+)\}/);
  return createElement(Fragment, null, ...parts.map((p, i) => (i % 2 ? (params[p] ?? `{${p}}`) : p)));
}

/** Prefix of launcher lines in the console, in every language (old lines may be in another one). */
export const LOG_TAGS = LANGUAGES.map((l) => l.dict["log.tag"]).filter(Boolean);
