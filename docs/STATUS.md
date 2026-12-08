# STATUS — живой журнал

Обновлять после каждой значимой порции работы. При сбросе контекста: прочитать
[ARCHITECTURE.md](ARCHITECTURE.md), затем этот файл, затем `cargo test`.

## Текущая веха

**M2 завершена и проверена end-to-end.** Ядро и UI собираются, ванильный
Minecraft 26.3 и Fabric-сборка с модом запускаются, UI показывает прогресс и
статус. Идёт release-сборка и замеры.

## Чеклист

### M0 — каркас
- [x] Стек: Rust + egui (eframe 0.31) + отдельное ядро
- [x] Workspace, документация
- [x] Сборка core/cli/ui без ошибок, clippy без предупреждений

### M1 — ядро
- [x] paths/settings/files (BOM)/hashes/http/progress
- [x] manifest + 8 тестов
- [x] meta: version JSON, rules, кэш, слияние inheritsFrom
- [x] libraries: rules, нативы, classpath, распаковка
- [x] assets: index + objects
- [x] java: поиск, probe, авто-установка Mojang runtime
- [x] launch: аргументы, подстановки, процесс, лог
- [x] auth: offline UUID, AccountStore, Microsoft/Ely device code
- [x] CLI: doctor/pack/resolve/java/install/launch
- [x] 18 unit-тестов

### M2 — сборка и UI
- [x] Modrinth: version → файл → SHA-512
- [x] Fabric/Quilt profile; Forge/NeoForge — понятная ошибка
- [x] pipeline: managed-инстанс, state модов, сохранение личных модов
- [x] UI: главный экран, аккаунт, прогресс, моды, сервер, настройки,
      профили, логи, диалоги, окно обновления
- [x] Зимняя палитра, снег, иконка окна, тёмная тема
- [x] Проверено: ваниль 26.3 запускается; Fabric 0.20.1 + Fabric API
      запускается (Minecraft* 26.3)
- [x] Логи игры — читаемый текст (`logs/latest.log`), stdout Java отдельно
- [x] UI-скриншоты всех вкладок и диалогов

### M3 — аккаунты
- [x] Офлайн-профили, выбор, удаление
- [ ] Живая проверка Microsoft (нужен client id)
- [ ] Живая проверка Ely.by (нужен client id; для скинов на сервере —
      authlib-injector)

### M4 — паритет и упаковка
- [ ] Личные профили с другими версиями Minecraft
- [ ] Forge/NeoForge (installer jar)
- [ ] Перенос папки игры, импорт старых инстансов
- [ ] Обновление лаунчера, установщик
- [ ] Замеры release-размера/старта/памяти, CI

## Журнал

### 2026-12-09
- Изучен OLauncher: форк Prism/PineconeMC, Qt 6 + vcpkg. Сознательно выкинуты:
  CatPack, все modplatforms кроме Modrinth, темы/скины Prism, импорт старых
  инстансов, встроенный апдейтер (пока).
- Ядро: манифест и валидация, кэш метаданных, библиотеки/нативы, ассеты,
  Java-рантайм, аргументы и запуск, device-code авторизация, Modrinth,
  инстансы, pipeline, CLI.
- 18 тестов, clippy чистый, `cargo fmt`.
- Проверено CLI: 26.3 (Java 25, 74 библиотеки, клиент 40 МБ, ассеты 465 МБ,
  запуск), Fabric 0.20.1 + Fabric API (мод скачан по SHA-512, игра запущена).
- Исправления по ходу:
  - BOM в JSON, сохранённом Блокнотом (`files.rs`);
  - фон рисуется внутри панелей (Area перекрывала панели);
  - стиль применяется и к тёмной, и к светлой теме (окна/кнопки не белые);
  - нативы 26.3 распаковываются в `<natives>/java` (иначе LWJGL не находит
    `lwjgl.dll`);
  - клиентский jar переиспользуется по версии Minecraft, а не по id
    Fabric-профиля;
  - log4j пишет plain-text в `logs/latest.log`; stdout Java — в
    `logs/launcher-stdout.log`.
- UI: eframe 0.31 (0.38 содержит ломающие изменения API). Экраны и диалоги
  проверены скриншотами; F1–F6 — вкладки/игра/аккаунты; `--tab`, `--play`,
  `--accounts` для автотестов.
- В работе: release-сборка, замер размера и времени старта.

## Как продолжить

1. `cargo test -p okruga-core`
2. `cargo clippy --all-targets`
3. `cargo run -p okruga-cli -- --dir .dev --pack ..\OLauncher\pack\okruga.json doctor`
4. `cargo run -p okruga-ui -- -d .dev`
5. Для проверки без UI: `... install` и `... launch --name Steve`.
6. Скриншоты: `okruga.exe -d .dev --tab settings` и т.п.

## Известные вопросы

- Нужны OAuth client id Microsoft и Ely.by.
- Forge/NeoForge — M4.
- Ely.by на онлайн-сервере, вероятно, потребует authlib-injector.
- Личные профили других версий пока не создаются.
- Импорт существующих установок Prism/OLauncher не делается: своя раскладка.
- UI-логи ограничены 3000 строк; для огромных логов нужен виртуальный список.
- Автоматическая проверка обновления лаунчера отсутствует.
