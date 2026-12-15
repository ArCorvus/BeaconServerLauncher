// Backend types and calls (Rust, src-tauri/src/commands.rs).
import { invoke } from "@tauri-apps/api/core";

export type Loader = "vanilla" | "fabric" | "forge" | "neoforge" | "quilt";
export type Status = "stopped" | "starting" | "running" | "stopping";

export interface ServerInfo {
  id: string;
  path: string;
  name: string;
  mcVersion: string;
  loader: Loader;
  loaderVersion?: string | null;
  memoryMb: number;
  javaPath?: string | null;
  javaMajor?: number | null;
  jvmArgs: string;
  /** -Xms in MB; empty means automatic. */
  minMemoryMb?: number | null;
  /** -XX:PermSize in MB (Java 7 and older only). */
  permGenMb?: number | null;
  serverArgs?: string;
  /** NAME=value per line. */
  envVars?: string;
  preLaunch?: string;
  wrapper?: string;
  postExit?: string;
  autoRestart?: boolean;
  installed: boolean;
  installError?: string | null;
  source?: string | null;
  /** External folder used in place (server files are not inside the launcher folder). */
  location?: string | null;
  icon: string;
  created: number;
  status: Status;
  players: string[];
  /** Log line with the error that apparently broke the startup. */
  problem?: string | null;
  /** Plain-language explanation of the problem, when the cause is known. */
  hint?: string | null;
  installing: boolean;
  eula: boolean;
  port: number;
  address?: string | null;
  /** Custom icon picture (data: URL) when icon is "custom". */
  iconData?: string | null;
}

export interface WorldInfo {
  name: string;
  current: boolean;
  exists: boolean;
  lastPlayed?: number | null;
}

export interface ModEntry {
  file: string;
  name: string;
  version?: string | null;
  enabled: boolean;
  size: number;
}

export type ModSource = "modrinth" | "curseforge";

/** A file of a mod that fits the server's Minecraft version and loader. */
export interface ModVersion {
  id: string;
  name: string;
  kind: "release" | "beta" | "alpha";
  /** ISO 8601 */
  date: string;
}

/** A mod found on Modrinth or CurseForge. */
export interface ModHit {
  id: string;
  title: string;
  description: string;
  author: string;
  downloads: number;
  iconUrl?: string | null;
  pageUrl?: string | null;
  /** Files that fit the server, newest first; never empty. */
  versions: ModVersion[];
}

export interface SearchPage {
  hits: ModHit[];
  total: number;
  /** Offset of the next page (mods without a suitable file are skipped). */
  nextOffset: number;
}

export interface InstallResult {
  installed: { title: string; file: string; version: string; dependency: boolean }[];
  failed: { title: string; error: string; pageUrl?: string | null }[];
  /** Keys ("modrinth:<id>") of all projects the server now has. */
  keys: string[];
}

/** Key of a project as used in InstallResult.keys and modInstalled(). */
export const modKey = (source: ModSource, id: string) => `${source}:${id}`;

export interface McVersion {
  id: string;
  kind: string;
}

export interface LoaderVersions {
  versions: string[];
  recommended?: string | null;
}

export interface Settings {
  serversDir?: string | null;
  prismPath?: string | null;
  /** UI language code; empty means English. */
  language?: string | null;
  /** Switch to the console tab when a server starts. */
  openConsoleOnStart: boolean;
  /** Personal CurseForge API key for mod search there. */
  curseforgeApiKey?: string | null;
  /** Look for a newer launcher release on GitHub. */
  checkUpdates: boolean;
}

/** A newer published launcher release. */
export interface UpdateInfo {
  version: string;
  current: string;
  /** The release page with the downloads. */
  url: string;
}

export interface SettingsView extends Settings {
  effectiveServersDir: string;
  prismFound?: string | null;
  prismDetectedBy?: string | null;
  /** Set in portable mode: the folder that holds settings, Java and servers. */
  portableDir?: string | null;
}

export interface JavaRuntime {
  path: string;
  major: number;
  version: string;
  source: string;
  vm: "hotspot" | "openj9" | string;
}

export interface InstanceInfo {
  id: string;
  name: string;
  mcVersion?: string | null;
  loader?: Loader | null;
  loaderVersion?: string | null;
  modCount: number;
  packType?: string | null;
  maxMem?: number | null;
  /** The instance picture (data: URL), if it has one. */
  iconData?: string | null;
  /** Our block icon closest to a Prism built-in icon. */
  blockIcon?: string | null;
}

export interface ImportMod {
  file: string;
  name: string;
  side: "client" | "server" | "both" | "maybe_client" | "unknown";
  certain: boolean;
  reason: string;
  include: boolean;
}

export interface Analysis {
  instance: InstanceInfo;
  mods: ImportMod[];
  folders: { name: string; include: boolean }[];
  worlds: string[];
  modrinthOk: boolean;
  suggestedMemory: number;
}

export interface ImportRequest {
  instance: string;
  name: string;
  includeMods: string[];
  folders: string[];
  world?: string | null;
  memoryMb: number;
}

export interface ServerAnalysis {
  source: string;
  kind: "dir" | "zip";
  name: string;
  mcVersion?: string | null;
  loader?: Loader | null;
  loaderVersion?: string | null;
  notes: string[];
  warnings: string[];
  modCount: number;
  hasWorld: boolean;
  ready: boolean;
  packMemory?: number | null;
  packJvmArgs?: string | null;
  suggestedMemory: number;
}

export interface ServerImportRequest {
  source: string;
  name: string;
  mcVersion: string;
  loader: Loader;
  loaderVersion?: string | null;
  memoryMb: number;
  jvmArgs?: string | null;
  inPlace: boolean;
}

export interface CreateRequest {
  name: string;
  mcVersion: string;
  loader: Loader;
  loaderVersion?: string | null;
  memoryMb?: number | null;
  icon?: string | null;
}

export interface ServerPatch {
  name?: string;
  memoryMb?: number;
  javaPath?: string;
  jvmArgs?: string;
  icon?: string;
  /** 0 means automatic. */
  minMemoryMb?: number;
  /** 0 means not set. */
  permGenMb?: number;
  serverArgs?: string;
  envVars?: string;
  preLaunch?: string;
  wrapper?: string;
  postExit?: string;
  autoRestart?: boolean;
  port?: number;
}

/** How the server will be launched with the saved settings. */
export interface LaunchPreview {
  java?: string | null;
  javaVersion?: string | null;
  javaAuto: boolean;
  javaRequired?: number | null;
  command?: string | null;
  error?: string | null;
}

export const api = {
  listServers: () => invoke<ServerInfo[]>("list_servers"),
  getServer: (id: string) => invoke<ServerInfo>("get_server", { id }),
  createServer: (req: CreateRequest) => invoke<ServerInfo>("create_server", { req }),
  reinstallServer: (id: string) => invoke<void>("reinstall_server", { id }),
  updateServer: (id: string, patch: ServerPatch) => invoke<ServerInfo>("update_server", { id, patch }),
  deleteServer: (id: string) => invoke<void>("delete_server", { id }),
  startServer: (id: string) => invoke<void>("start_server", { id }),
  stopServer: (id: string) => invoke<void>("stop_server", { id }),
  killServer: (id: string) => invoke<void>("kill_server", { id }),
  sendCommand: (id: string, command: string) => invoke<void>("send_command", { id, command }),
  getLog: (id: string) => invoke<string[]>("get_log", { id }),
  acceptEula: (id: string) => invoke<void>("accept_eula", { id }),
  stopAllAndExit: () => invoke<void>("stop_all_and_exit"),
  getProperties: (id: string) => invoke<[string, string][]>("get_properties", { id }),
  setProperties: (id: string, values: [string, string][]) => invoke<void>("set_properties", { id, values }),
  setServerIcon: (id: string, path: string) => invoke<ServerInfo>("set_server_icon", { id, path }),
  listWorlds: (id: string) => invoke<WorldInfo[]>("list_worlds", { id }),
  selectWorld: (id: string, name: string, seed?: string) =>
    invoke<string>("select_world", { id, name, seed: seed?.trim() ? seed : null }),
  listMods: (id: string) => invoke<ModEntry[]>("list_mods", { id }),
  setModEnabled: (id: string, file: string, enabled: boolean) =>
    invoke<string>("set_mod_enabled", { id, file, enabled }),
  deleteMod: (id: string, file: string) => invoke<void>("delete_mod", { id, file }),
  addMods: (id: string, files: string[]) => invoke<number>("add_mods", { id, files }),
  modSearch: (id: string, source: ModSource, query: string, offset: number) =>
    invoke<SearchPage>("mod_search", { id, source, query, offset }),
  modInstalled: (id: string) => invoke<string[]>("mod_installed", { id }),
  /** version: a ModVersion id, or null for the newest file that fits. */
  modInstall: (id: string, source: ModSource, project: string, version: string | null) =>
    invoke<InstallResult>("mod_install", { id, source, project, version }),
  mcVersions: (snapshots: boolean) => invoke<McVersion[]>("mc_versions", { snapshots }),
  loaderVersions: (loader: Loader, mc: string) => invoke<LoaderVersions>("loader_versions", { loader, mc }),
  getSettings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (settings: Settings) => invoke<SettingsView>("save_settings", { settings }),
  listJava: () => invoke<JavaRuntime[]>("list_java"),
  checkJava: (path: string) => invoke<JavaRuntime>("check_java", { path }),
  launchPreview: (id: string) => invoke<LaunchPreview>("launch_preview", { id }),
  prismInstances: () => invoke<InstanceInfo[]>("prism_instances"),
  prismAnalyze: (instance: string) => invoke<Analysis>("prism_analyze", { instance }),
  prismImport: (req: ImportRequest) => invoke<ServerInfo>("prism_import", { req }),
  serverAnalyze: (path: string) => invoke<ServerAnalysis>("server_analyze", { path }),
  serverImport: (req: ServerImportRequest) => invoke<ServerInfo>("server_import", { req }),
  openServerFolder: (id: string) => invoke<void>("open_server_folder", { id }),
  openPath: (path: string) => invoke<void>("open_path", { path }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  checkUpdate: () => invoke<UpdateInfo | null>("check_update"),
};

export const LOADER_TITLE: Record<Loader, string> = {
  vanilla: "Vanilla",
  fabric: "Fabric",
  forge: "Forge",
  neoforge: "NeoForge",
  quilt: "Quilt",
};

export function describe(s: { mcVersion?: string | null; loader?: Loader | null; loaderVersion?: string | null }) {
  const l = s.loader && s.loader !== "vanilla" ? ` · ${LOADER_TITLE[s.loader]}${s.loaderVersion ? " " + s.loaderVersion : ""}` : "";
  return `Minecraft ${s.mcVersion ?? "?"}${l}`;
}

export function errText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
