# OLauncher Flash — архитектура

Документ фиксирует устройство и правила разработки. Текущее состояние и
журнал — в [STATUS.md](STATUS.md), раскладка папки — в
[DATA-LAYOUT.md](DATA-LAYOUT.md).

## 1. Цель

Универсальный портативный лаунчер Minecraft Java Edition на Rust + egui.
Пользователь выбирает профиль, версию игры и загрузчик. Импортированные сборки
становятся отдельными профилями.

- установка ванильного Minecraft, Fabric, Quilt, Forge, NeoForge и OptiFine;
- автоматическая Java, библиотеки, нативы, ассеты;
- Modrinth: поиск, версии, обязательные зависимости;
- сборки из GitHub, URL, файла или вставленного JSON, импорт файлов `.mrpack`;
- основной профиль прямо в выбранной папке (как `.minecraft`);
- личные профили и быстрые версии;
- офлайн-аккаунты, Microsoft/Ely.by;
- один exe без WebView2/Qt.

## 2. Стек

| Решение | Зачем |
|---|---|
| Rust + egui/eframe | один exe, быстрый старт, мало памяти, native UI |
| tokio + reqwest (rustls) | параллельные загрузки, таймауты, без OpenSSL |
| serde/serde_json | метаданные Mojang, JSON-сборки, настройки, инстансы |
| zip | распаковка нативных библиотек |
| CLI-крейт | headless-проверка установки, сборок и запуска |

Целевые показатели проекта — EXE до 15 МБ, старт до 300 мс и до 150 МБ в простое. Это ориентиры, а не результаты замеров.

Лицензия: GPL-3.0-only.

## 3. Структура

```
OLauncherFlash/
  Cargo.toml
  docs/
    ARCHITECTURE.md
    DATA-LAYOUT.md
    STATUS.md
    REVIEW-AND-PLAN.md
  crates/core/
    src/
      build.rs            JSON-сборка: парсинг, GitHub, Modrinth
      catalog.rs          релизы Minecraft и VersionSpec
      manifest.rs         LoaderKind/PackLoader
      instance.rs         instance.json, main/build/personal/quick
      pipeline.rs         установка версии/сборки, профили, запуск
      launch.rs           аргументы Java и процесс
      assets.rs           asset index + objects
      libraries.rs        библиотеки, нативы, classpath
      java.rs             поиск и установка Java
      meta/               манифест Mojang, version JSON, inheritsFrom
      modrinth.rs         API Modrinth
      auth/               офлайн, Microsoft, Ely.by
      paths.rs            корень лаунчера
      settings.rs         settings.json
      http.rs             HTTP, ретраи, скачивание
      progress.rs         потокобезопасный прогресс
      update.rs           проверка GitHub-релизов
  crates/cli/             okruga-cli
  crates/ui/              okruga (eframe)
```

Правило зависимостей: `ui → core`, `cli → core`; ядро не знает про egui.
Ядро передаёт ошибки через `anyhow` с контекстом.

## 4. Раскладка данных

Корень лаунчера (`-d`, portable рядом с exe или `%APPDATA%\OkrugaLauncher`):

```
settings.json
accounts.json
meta/                     кэш манифеста и version JSON
java/                     Java, если папка игры не задана вручную
logs/
```

Игровая папка (`settings.game_dir`, по умолчанию `<root>/game`):

```
versions/<id>/<id>.json + <id>.jar
libraries/
assets/
mods/ saves/ screenshots/ resourcepacks/ shaderpacks/
config/ crash-reports/ logs/
options.txt servers.dat
instance.json             основной профиль (kind=main)
instances/<slug>/        личные профили, сборки, быстрые версии
  instance.json
  mods/ saves/ screenshots/ options.txt logs/
```

`versions/<id>/<id>.json` обязателен рядом с jar: иначе папка выглядит как
«просто джар» и не переносится в другой лаунчер. Для Fabric/Quilt пишется и
vanilla `<mc>.json`, и `<loader-id>.json`.

Подробнее — [DATA-LAYOUT.md](DATA-LAYOUT.md).

При установке Forge и NeoForge лаунчер сверяет идентификатор профиля, запрошенный загрузчик и его версию. Для профиля с родительской версией также проверяется `inheritsFrom`. Время изменения файла не определяет выбор загрузчика.

## 5. Потоки

### Установка версии

1. `piston-meta` → version JSON; Fabric/Quilt — profile JSON, Forge/NeoForge —
   installer jar (`--installClient`) с последующим чтением version JSON.
2. Java нужного мажора: найти локальную, иначе скачать рантайм Mojang.
3. Клиент, библиотеки, нативы, asset index/objects, log4j.
4. Записать `<game>/versions/<id>/<id>.json` рядом с jar.
5. Создать/обновить инстанс, `ready=true`.

### JSON-сборка

1. Источник: GitHub (`owner/repo`, `/tree/...`), URL, файл или текст.
2. Для GitHub: default branch → tree → выбрать `build.json`/`modpack.json`/
   `okruga.json`/`pack.json`/`launcher.json`/`manifest.json` (или единственный
   JSON) → скачать raw.
3. `BuildSpec::parse`: `name`, `minecraft`, `loader`, `mods`
   (slug/versionId).
4. `resolve_build`: определить загрузчик (если не указан), подтянуть
   совместимые версии модов и обязательные зависимости, проверить
   game_versions/loaders.
5. `install_build`: установить базу, моды (SHA-512), создать инстанс
   `instances/build-<slug>`, сохранить `source` и `build_identity`.

### Запуск

`pipeline::launch` собирает аргументы, распаковывает нативы, подставляет
значения Mojang, запускает Java с логом в `instances/<slug>/logs/latest.log`.

### Аккаунты

Офлайн-профиль использует UUID v3 от `OfflinePlayer:<ник>`, `accounts.json` с атомарной
записью. Microsoft и Ely.by — device code; включаются, если в настройках
задан client id приложения.

## 6. Формат JSON-сборки

```json
{
  "name": "Моя сборка",
  "minecraft": "1.21.1",
  "loader": { "type": "fabric", "version": "0.20.1" },
  "mods": [
    "sodium",
    { "slug": "iris" },
    { "slug": "fabric-api" }
  ]
}
```

Правила:

- `minecraft` обязателен (алиас `version`);
- `loader` — строка или объект; `null`/отсутствие допустимо;
- `mods` — строки-slug и/или объекты; максимум 100;
- `versionId` — жёсткий пин Modrinth;
- прямые URL на jar поддерживаются через `"url"`/`"sha512"` в JSON и через
  `.mrpack`; OptiFine не поддерживается;
- старый формат `okruga.json` (`revision`, `server`, `loader.type`,
  `mods[].versionId`) читается для совместимости, `server` игнорируется.

## 7. Прогресс и задачи

`Progress` — атомарные счётчики + callback с throttle 100 мс. UI получает
события через канал и `request_repaint`. Установка/запуск/сборка идут в tokio,
UI не блокируется.

## 8. Соглашения

- API и идентификаторы — по-английски, тексты игроку — по-русски.
- Ошибки: `anyhow::Context` с действием.
- Новые внешние данные валидируются до использования.
- UI управляет состоянием, фоновыми задачами, проверкой доступных загрузчиков и отрисовкой.
- Модули с нетривиальной логикой имеют unit-тесты.

## 9. Осознанные упрощения

- Только Windows x64.
- Forge/NeoForge ставятся через installer jar. OptiFine требует локальный установщик.
- Ограничения текущего импорта `.mrpack` описаны в [аудите](AUDIT-2026-12-17.md).
- Импорт старых инстансов Prism не делается; перенос `.minecraft` — через
  выбор папки.

### Диалоги в 0.1.1

Общая функция `dialog_window_footer` использует `egui::Modal`. Фон и содержимое принадлежат одному слою. Закрытие по нажатию на фон обрабатывает список аккаунтов. Формы редактирования игнорируют такое нажатие.

### Отрисовка сцен в 0.1.4

В библиотеке и предпросмотре используется один программный рендерер. Таймер считает границы кадров с частотой 24 Гц. Каждый заснеженный блок имеет одну геометрию. При отрисовке боковой грани координата по высоте определяет материал. Снег не конкурирует с поверхностью блока за глубину пикселя.
