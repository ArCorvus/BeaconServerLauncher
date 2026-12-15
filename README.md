# BeaconServerLauncher

A local Minecraft server launcher in the spirit of Prism Launcher: a list of servers, mods and settings,
the same way to start any version and mod loader, and servers created from Prism instances.

Stack: [Tauri 2](https://tauri.app). The logic is in Rust (`src-tauri/`), the interface in React + TypeScript (`src/`).

## Running for development

You need Rust (rustup), Node.js and, on Windows, Visual Studio with the "Desktop development with C++" workload.

```
npm install
npm run tauri dev
```

Or just run `dev.cmd` (double-click it or start it from a terminal). It adds Rust and Node to PATH,
runs `npm install` on the first start and starts the app from source. The first start compiles Rust
for a few minutes, later starts take seconds. Interface changes are picked up at once, Rust changes
restart the app automatically. The data (settings, servers) is the same as for the installed version.

Building the installer: `npm run tauri build` (the result is in `src-tauri/target/release/bundle/`).

Portable version: put `src-tauri/target/release/BeaconServerLauncher.exe` (after `npm run tauri build`) into its own folder and create an empty `portable.txt` file next to it.
Then the settings, downloaded Java and WebView data are kept in `data\` next to the app, servers go to `servers\` by default,
and paths inside this folder (and neighbouring folders, such as a portable Prism next to it) are stored as relative,
so the folder can be moved to another computer or a USB drive. WebView2 is required (Windows 11 has it, Windows 10 usually too).

On macOS the portable version is a folder with `BeaconServerLauncher.app` and `portable.txt` next to it,
on Linux a folder with the `.AppImage` and `portable.txt` next to it.

Development on Linux also needs system libraries
(Ubuntu/Debian: `sudo apt install libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf`),
on macOS the Xcode Command Line Tools (`xcode-select --install`).

Backend tests: `cd src-tauri && cargo test`.
Checking the mod analysis against a real Prism (read only):
`MCSRV_PRISM=<Prism folder> cargo test real_prism -- --ignored --nocapture`.

## Releases for Windows, macOS and Linux (GitHub Actions)

[.github/workflows/release.yml](.github/workflows/release.yml) builds everything on GitHub's machines,
one per system:

| System | Installer | Portable version |
|---|---|---|
| Windows x64 | `_x64-setup.exe` | `_windows_x64_portable.zip` |
| macOS (Apple silicon and Intel) | `_universal.dmg` | `_macos_universal_portable.zip` |
| Linux x64 | `.deb`, `.rpm`, `.AppImage` | `_linux_x64_portable.tar.gz` |

How to release a version:

1. **Actions** tab → **Release** → **Run workflow**, and choose how to raise the version:
   - `patch`: 0.1.1 → 0.1.2 (the default, for ordinary updates);
   - `minor`: 0.1.1 → 0.2.0;
   - `major`: 0.1.1 → 1.0.0.

   The workflow raises the version in all files, commits it as "Version X.Y.Z" with the tag
   vX.Y.Z and builds everything for the three systems.
2. In 15–25 minutes a draft with all files appears on the **Releases** page.
   Check it and press **Publish release**.
3. Get the version commit locally: `git pull`.

A test build without a new version or a release: **Run workflow** with `none`.
The files are at the bottom of the run page, under **Artifacts**.

Raising the version locally, without GitHub: `npm run bump` (or `npm run bump -- minor`).
Pushing a tag by hand (`git push origin v0.1.2`) builds a release of the version
already written in the files.

The builds are not signed. Windows may show "Windows protected your PC": press
"More info" → "Run anyway". On macOS, the first time: right-click the app → "Open",
or run `xattr -dr com.apple.quarantine <app folder>` in Terminal.

## How it works

| File | What it does |
|---|---|
| `src-tauri/src/servers.rs` | Servers on disk: `<folder>/<id>/mcsrv.json` + `<id>/server/`, `server.properties`, mods, EULA |
| `src-tauri/src/loaders.rs` | Versions and installation of Vanilla / Fabric / Forge / NeoForge / Quilt; `detect_launch` is the single way to start a server (reads Forge's `run.bat`/`run.sh`, otherwise `-jar`) |
| `src-tauri/src/launch.rs` | The launch command line (memory, PermGen, JVM and server arguments, wrapper), environment variables, custom "before start" / "after stop" commands with `$INST_*` variables as in Prism |
| `src-tauri/src/modsource.rs` | Mods from Modrinth and CurseForge: search where every mod is checked for files matching the server's Minecraft version and loader, version choice, a check of the loader version the file itself requires (fabric.mod.json / mods.toml, parsed in `modmeta.rs`), installation with required dependencies, `mods-index.json` recording what was installed from where. CurseForge needs a personal API key (console.curseforge.com) |
| `src-tauri/src/java.rs` | Finding Java (Prism, own folder, JAVA_HOME), choosing it by the version from Mojang's manifest, downloading Temurin |
| `src-tauri/src/prism.rs` | Finding Prism (set by hand / portable / standard places), instances, mod analysis (Prism metadata → Modrinth by sha1 → `fabric.mod.json`/`mods.toml` → list of known mods), copying |
| `src-tauri/src/server_import.rs` | Importing a ready server from a folder or a .zip (CurseForge server pack): detecting the version and loader from scripts, libraries, jar files and the log (nothing is run), then copying / unpacking / using the folder in place |
| `src-tauri/src/runner.rs` | The server process: console, "ready" status, players, stopping with the `stop` command |
| `src-tauri/src/update.rs` | Checking for a newer published release on GitHub (the repository is set in `REPO`); the interface shows a note with a download link, it can be turned off in the settings |
| `src-tauri/src/install.rs` | Background installation with progress events |
| `src-tauri/src/commands.rs` | Commands for the interface |
| `src/locales/*.json` | Translations of the interface and backend messages (en, cs, de, es, fr, it, pl, ru, sk, uk, zh). A new language is a new `<code>.json` file with the same keys as `en.json`; both the interface and `build.rs` pick it up. The `locales_complete` test checks that keys and placeholders match |
| `src/components/*` | Screens: the list, the server page (Main / Console / Mods / Advanced), dialogs |

Launcher settings: `settings.json` in the app's config folder (Windows: `%APPDATA%\dev.beacon.launcher`; moved from the old `dev.mcsrv.launcher` on the first start), in portable mode in `data\` next to the app.
Servers and mods are deleted to the recycle bin.
