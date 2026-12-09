# Okruga Launcher

Лёгкий лаунчер сервера «Округа» для Minecraft Java Edition. Rust + egui, один
портативный exe, без Qt и WebView2.

## Что работает

- главная: релизы Minecraft, поиск, Vanilla/Fabric/Quilt, «Скачать»/«Играть»;
- профили: серверный «Округа», личные с загрузчиком, модами и автоподключением;
- поиск модов Modrinth и автоустановка обязательных зависимостей;
- офлайн-аккаунты (вход Microsoft/Ely.by временно убран);
- автоустановка Java, библиотек, нативов, ассетов;
- обновление сборки без удаления личных модов;
- читаемые логи, краш-окно с логом, проверка обновлений GitHub;
- настройки памяти, окна, папки и Java.

## Запуск

```powershell
cargo test -p okruga-core
cargo run -p okruga-ui -- -d .dev
```

CLI:

```powershell
cargo run -p okruga-cli -- --dir .dev doctor
cargo run -p okruga-cli -- --dir .dev --pack ..\OLauncher\pack\okruga.json install
cargo run -p okruga-cli -- --dir .dev launch --name Steve
cargo run -p okruga-cli -- --dir .dev mods sodium --mc 26.3 --loader fabric
cargo run -p okruga-cli -- --dir .dev profile "Test" --mc 26.3 --loader fabric --mods sodium,iris
cargo run -p okruga-cli -- --dir .dev update PrismLauncher/PrismLauncher
```

Release: `cargo build --release -p okruga-ui` → `target/release/okruga.exe`.
Портативная сборка: `powershell -File scripts/build-portable.ps1` → `dist/OkrugaLauncher-portable.zip`.
GitHub Actions собирает и прикладывает zip к тегам `v*`.

## Горячие клавиши

`F1` Главная, `F2` Профили, `F3` Настройки, `F5` играть, `F6` аккаунты.

Служебные флаги для проверки: `--tab`, `--settings-tab`, `--play`,
`--accounts`, `--new-profile`, `--mod-search <q>`, `--crash-demo`, `-d <папка>`.

## Скриншоты

```powershell
powershell -File tools/capture.ps1 -Output shot.png
powershell -File tools/capture.ps1 -Output button.png -Crop "600,360,420,80"
```

Скрипт учитывает масштаб Windows (125–200%) и не обрезает окно.

## Документация

- [Архитектура](docs/ARCHITECTURE.md)
- [Статус и журнал](docs/STATUS.md)
- [Правила дизайна](.opencode/skills/ui-design/SKILL.md)

Лицензия: GPL-3.0-only.
