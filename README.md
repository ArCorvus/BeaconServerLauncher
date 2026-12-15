# BeaconServerLauncher

Локальный лаунчер серверов Minecraft в духе Prism Launcher: список серверов, моды и настройки,
одинаковый запуск для любой версии и загрузчика, создание сервера из инстанса Prism.

Стек: [Tauri 2](https://tauri.app) — логика на Rust (`src-tauri/`), интерфейс на React + TypeScript (`src/`).

## Запуск для разработки

Нужны Rust (rustup), Node.js и на Windows — Visual Studio с компонентом «Разработка классических приложений на C++».

```
npm install
npm run tauri dev
```

Или просто запустите `dev.cmd` (двойным щелчком или из терминала): он сам добавит Rust и Node в PATH,
при первом запуске выполнит `npm install` и запустит программу из исходников. Первый запуск компилирует Rust
несколько минут, потом — секунды. Изменения интерфейса подхватываются сразу, изменения Rust — с автоматическим
перезапуском. Данные (настройки, серверы) те же, что у установленной версии.

Сборка установщика: `npm run tauri build` (результат в `src-tauri/target/release/bundle/`).

Портативная версия: положите `src-tauri/target/release/BeaconServerLauncher.exe` (после `npm run tauri build`) в отдельную папку и создайте рядом пустой файл `portable.txt`.
Тогда настройки, скачанная Java и данные WebView хранятся в `data\` рядом с программой, серверы по умолчанию — в `servers\`,
а пути внутри этой папки (и соседние папки, например портативный Prism рядом) сохраняются относительными —
папку можно переносить на другой компьютер или флешку. Нужен WebView2 (в Windows 11 есть, в Windows 10 обычно тоже).

На macOS портативный вариант — папка с `BeaconServerLauncher.app` и `portable.txt` рядом,
на Linux — папка с `.AppImage` и `portable.txt` рядом.

Для разработки на Linux дополнительно нужны системные библиотеки
(Ubuntu/Debian: `sudo apt install libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf`),
на macOS — Xcode Command Line Tools (`xcode-select --install`).

Тесты бэкенда: `cd src-tauri && cargo test`.
Проверка анализа модов на настоящем Prism (только чтение):
`MCSRV_PRISM=<папка Prism> cargo test real_prism -- --ignored --nocapture`.

## Релизы для Windows, macOS и Linux (GitHub Actions)

Сборку делает [.github/workflows/release.yml](.github/workflows/release.yml) на серверах GitHub,
по одному на каждую систему:

| Система | Установщик | Портативная версия |
|---|---|---|
| Windows x64 | `_x64-setup.exe` | `_windows_x64_portable.zip` |
| macOS (Apple silicon и Intel) | `_universal.dmg` | `_macos_universal_portable.zip` |
| Linux x64 | `.deb`, `.rpm`, `.AppImage` | `_linux_x64_portable.tar.gz` |

Как выпустить версию:

1. Поднимите версию в `package.json`, `src-tauri/Cargo.toml` и `src-tauri/tauri.conf.json`
   (и `npm install`, чтобы обновился `package-lock.json`), закоммитьте.
2. Поставьте тег с этой версией и отправьте его:
   ```
   git tag v0.1.2
   git push origin v0.1.2
   ```
3. Через 15–25 минут на странице **Releases** появится черновик со всеми файлами.
   Проверьте его и нажмите **Publish release**.

Пробная сборка без релиза: вкладка **Actions** → **Release** → **Run workflow**.
Готовые файлы будут внизу страницы запуска, в разделе **Artifacts**.

Сборки не подписаны. Windows может показать «Система Windows защитила ваш компьютер»: нажмите
«Подробнее» → «Выполнить в любом случае». macOS при первом запуске: правый щелчок по программе → «Открыть»
или `xattr -dr com.apple.quarantine <папка с программой>` в Терминале.

## Как устроено

| Файл | Что делает |
|---|---|
| `src-tauri/src/servers.rs` | Серверы на диске: `<папка>/<id>/mcsrv.json` + `<id>/server/`, `server.properties`, моды, EULA |
| `src-tauri/src/loaders.rs` | Версии и установка Vanilla / Fabric / Forge / NeoForge / Quilt; `detect_launch` — единый запуск (разбирает `run.bat`/`run.sh` Forge, иначе `-jar`) |
| `src-tauri/src/launch.rs` | Командная строка запуска (память, PermGen, аргументы JVM и сервера, обёртка), переменные окружения, свои команды «перед запуском» / «после остановки» с переменными `$INST_*` как в Prism |
| `src-tauri/src/modsource.rs` | Моды с Modrinth и CurseForge: поиск, где каждый мод проверяется по файлам под версию Minecraft и загрузчик сервера, выбор версии, проверка требуемой версии загрузчика по самому файлу (fabric.mod.json / mods.toml, разбор в `modmeta.rs`), установка с обязательными зависимостями, `mods-index.json` — что откуда установлено. Для CurseForge нужен личный ключ API (console.curseforge.com) |
| `src-tauri/src/java.rs` | Поиск Java (Prism, своя папка, JAVA_HOME), выбор по версии из манифеста Mojang, скачивание Temurin |
| `src-tauri/src/prism.rs` | Поиск Prism (вручную / портативный / стандартные места), инстансы, анализ модов (метаданные Prism → Modrinth по sha1 → `fabric.mod.json`/`mods.toml` → список известных), копирование |
| `src-tauri/src/server_import.rs` | Импорт готового сервера из папки или .zip (CurseForge server pack): распознавание версии и загрузчика по скриптам, libraries, jar-файлам и логу (ничего не запускается), копирование / распаковка / использование папки на месте |
| `src-tauri/src/runner.rs` | Процесс сервера: консоль, статус «готов», игроки, остановка командой `stop` |
| `src-tauri/src/install.rs` | Фоновая установка с событиями прогресса |
| `src-tauri/src/commands.rs` | Команды для интерфейса |
| `src/locales/*.json` | Переводы интерфейса и сообщений бэкенда (en, cs, de, es, fr, it, pl, ru, sk, uk, zh). Новый язык — новый файл `<код>.json` с теми же ключами, что в `en.json`; его подхватывают и интерфейс, и `build.rs`. Тест `locales_complete` проверяет, что ключи и подстановки совпадают |
| `src/components/*` | Экраны: список, страница сервера (Главное / Консоль / Моды / Расширенные), диалоги |

Настройки лаунчера: `settings.json` в папке конфигурации приложения (Windows: `%APPDATA%\dev.beacon.launcher`; при первом запуске переносится из старой `dev.mcsrv.launcher`), в портативном режиме — в `data\` рядом с программой.
Удаление сервера и модов — в корзину.
