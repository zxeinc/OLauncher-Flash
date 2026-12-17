# OLauncher Flash — инструкции для агента

## Репозиторий и релизы

- GitHub-репозиторий лаунчера: **`zxeinc/OLauncher-Flash`** (`origin`, ветка `main`).
- Автопроверка обновлений по умолчанию смотрит релизы этого репозитория
  (`Settings::default().update_repo = Some("zxeinc/OLauncher-Flash")`).
- Портативный архив для релиза: `dist/OLauncher-Flash-portable.zip`
  (собирается `powershell -File scripts\build-portable.ps1`), рядом можно
  прикладывать `okruga.exe`.

## Обязательно поддерживать README после каждого обновления

**После любого изменения функционала и перед каждым релизом обновляй
`README.md` — это публичное описание продукта, оно не должно отставать от кода.**

Чек-лист перед релизом:

1. **`README.md`**: проверить и обновить раздел «Возможности», «Быстрый старт»,
   «Скачать», примеры JSON-сборок, команды CLI и горячие клавиши, если они
   изменились; при заметных изменениях интерфейса обновить скриншоты в `docs/`.
   Не оставлять в описании нереализованные или удалённые возможности.
2. **`CHANGELOG.md`**: добавить запись о версии/дате и изменениях понятным
   пользователю языком.
3. **Версия**: поднять версию в `Cargo.toml` (`[workspace.package] version`),
   чтобы она совпадала с тегом релиза `vX.Y.Z` и проверкой обновлений.
4. **Проверки**: `cargo fmt --all --check`,
   `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace` (и при необходимости ignored-тесты).
5. **Сборка**: `cargo build --release -p okruga-ui -p okruga-cli` и
   `scripts\build-portable.ps1`, проверить запуск release-версии.
6. **Релиз**: коммит, пуш в `zxeinc/OLauncher-Flash`, тег `vX.Y.Z`, GitHub
   Release с заголовком `OLauncher Flash X.Y.Z`, понятными заметками об
   изменениях и приложенными `OLauncher-Flash-portable.zip` и `okruga.exe`;
   при необходимости указать SHA-256 архива.
7. **Документация**: при изменении архитектуры/поведения обновить
   `docs/ARCHITECTURE.md`, `docs/STATUS.md` и `docs/DATA-LAYOUT.md`.

## Правила работы

- Работать в `D:\serv\OLauncherFlash`; полные реализации без заглушек.
- Интерфейс и документация — на русском языке.
- Значки интерфейса — монохромные из Pixelarticons (MIT), окрашиваются цветом
  темы; лицензии хранятся в `crates/ui/assets/licenses/`.
- Не развивать онлайн-авторизации кроме офлайна, Microsoft/Ely.by, а также
  Forge-подобные загрузчики сверх уже поддерживаемых (Vanilla, Fabric, Quilt,
  Forge, NeoForge, OptiFine).
