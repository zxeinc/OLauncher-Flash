# Okruga Launcher

Лёгкий портативный лаунчер Minecraft Java Edition на Rust + egui. Один exe,
без WebView2 и Qt, с поддержкой Fabric/Quilt/Forge/NeoForge, Modrinth и JSON-сборок.

## Что умеет

- ставит ванильный Minecraft, Fabric, Quilt, Forge и NeoForge;
- ставит OptiFine standalone из локального официального installer jar
  (`Config.class`/имя файла, patcher и launchwrapper), а также как Forge-мод
  поверх Forge (installer jar кладётся в `mods/`; NeoForge не поддерживается);
- сам находит/скачивает Java, библиотеки, нативы и ассеты;
- проверяет SHA-1/SHA-256/SHA-512 скачанных и уже лежащих файлов, повреждённые
  перекачивает; результат проверки кэшируется, чтобы не тормозить запуск;
- ищет моды на Modrinth и подтягивает обязательные зависимости;
- магазин модов: обложки, категории, сортировка, живой поиск, карточка с
  галереей, описанием и версиями; установка в один клик с общим прогрессом;
- ставит JSON-сборку по ссылке на GitHub, прямому URL, файлу или
  вставленному JSON, а также `.mrpack`; сам находит версию Minecraft, загрузчик
  и моды;
- поддерживает GitHub-репозиторий без build JSON — просто набор `.jar`-модов:
  версия Minecraft и загрузчик определяются по именам файлов, изменённые jar
  автоматически докачиваются при каждом запуске (по git SHA-1 из GitHub);
  без сети уже установленная сборка всё равно запускается; автообновление
  работает также для JSON по URL и локального файла сборки;
- хранит игру в выбранной папке как обычный `.minecraft` — `versions`,
  `libraries`, `assets`, `mods`, `saves`, `screenshots`, `options.txt`, `logs`;
- ведёт основной профиль, личные профили и быстрые версии; помнит последний
  запущенный профиль/версию и показывает его на Главной при запуске с кнопкой
  «Продолжить»;
- офлайн-аккаунты (ник + UUID), Microsoft/Ely.by через device code;
- токены Microsoft/Ely.by в Windows Credential Manager, с миграцией из
  `accounts.json` и безопасным fallback;
- читаемые логи и краш-окно с хвостом лога;
- проверка обновлений лаунчера по GitHub-релизам.

Серверной привязки, автоподключения и манифеста `okruga.json` больше нет.

## Запуск

```powershell
cargo test --workspace
cargo run -p okruga-ui -- -d .dev
```

CLI:

```powershell
cargo run -p okruga-cli -- --dir .dev doctor
cargo run -p okruga-cli -- --dir .dev install --mc 1.21.1 --loader fabric
cargo run -p okruga-cli -- --dir .dev launch --mc 1.21.1 --loader fabric --name Steve
cargo run -p okruga-cli -- --dir .dev build https://github.com/owner/repo --install
cargo run -p okruga-cli -- --dir .dev build .\build.json --install --launch
cargo run -p okruga-cli -- --dir .dev mods sodium --mc 1.21.1 --loader fabric
cargo run -p okruga-cli -- --dir .dev profile "Test" --mc 1.21.1 --loader fabric --mods sodium,iris
cargo run -p okruga-cli -- --dir .dev profile "OptiFine" --optifine .\OptiFine_1.21.1_HD_U_J1.jar
cargo run -p okruga-cli -- --dir .dev profile "ForgeOF" --loader forge --optifine .\OptiFine_1.21.1_HD_U_J1.jar
cargo run -p okruga-cli -- --dir .dev install-profile personal-optifine
cargo run -p okruga-cli -- --dir .dev update owner/repo
```

Release: `cargo build --release -p okruga-ui` → `target/release/okruga.exe`.
Портативная сборка: `powershell -File scripts/build-portable.ps1` →
`dist/OkrugaLauncher-portable.zip`. GitHub Actions собирает zip к тегам `v*`.

## Формат JSON-сборки

```json
{
  "name": "Моя сборка",
  "minecraft": "1.21.1",
  "loader": "fabric",
  "mods": [
    "sodium",
    "iris",
    { "slug": "lithium" },
    { "slug": "fabric-api", "versionId": "P7dR8mSH" }
  ]
}
```

`loader` может быть строкой (`fabric`, `quilt`, `forge`, `neoforge`) или объектом
`{"type":"fabric","version":"0.16.9"}`. Если загрузчик не указан, но моды
есть, лаунчер попробует определить его по метаданным Modrinth. Также можно
выбрать `.mrpack` (Modrinth pack). OptiFine задаётся отдельным installer
(профиль или `--optifine`), а не полем `loader` JSON-сборки.

Если в GitHub-репозитории нет JSON сборки, но лежат `.jar`-моды (например,
`https://github.com/zxeinc/okruga_mods/`), лаунчер собирает сборку из них.
Для ссылки на конкретный jar можно указать `gitSha1` (40 hex) в JSON-сборке —
тогда при изменении jar он будет перекачан.

## Горячие клавиши

`F1` Главная, `F2` Профили, `F3` Настройки, `F4` Моды, `F5` играть,
`F6` аккаунты, `F7` сборки, `Ctrl+F` — поиск в магазине модов.
`Tab`/`Shift+Tab` — фокус по кнопкам, чипам и навигации, `Enter`/`Space` —
активация выбранного элемента.

Служебные флаги: `--tab`, `--settings-tab`, `--play`, `--accounts`,
`--new-profile`, `--mod-search <q>`, `--mod-details <slug>`, `--crash-demo`,
`-d <папка>`.

## Документация

- [Архитектура](docs/ARCHITECTURE.md)
- [Раскладка папки игры](docs/DATA-LAYOUT.md)
- [Статус](docs/STATUS.md)
- [Ревью и план](docs/REVIEW-AND-PLAN.md)
- [Правила дизайна](.opencode/skills/ui-design/SKILL.md)

Лицензия: GPL-3.0-only.
