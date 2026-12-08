# Okruga Launcher — архитектура

Документ фиксирует решения, устройство и правила разработки. При сбросе
контекста читать вместе с [STATUS.md](STATUS.md): там текущая веха, чеклист и
журнал работ.

## 1. Цель

Переписать лаунчер сервера «Округа» с нуля как один лёгкий исполняемый файл:
быстрый старт, мало памяти, короткие циклы сборки, при этом весь функционал
текущего форка OLauncher (Prism/PineconeMC):

- управляемая сборка сервера по манифесту `okruga.json`;
- установка Minecraft, загрузчиков, модов Modrinth;
- автоматическая установка Java;
- вход Microsoft, Ely.by и офлайн;
- личные профили, настройки, логи, перенос папки игры;
- запуск игры напрямую на сервер «Округи».

## 2. Стек и почему так

| Решение | Обоснование |
|---|---|
| **Rust + egui/eframe** | Один exe без рантайма и WebView2, старт ~0,1 с, память ~100–150 МБ, холодная сборка минуты, инкрементальная — секунды. UI — панели, карточки, прогресс; immediate mode подходит. |
| **Отдельное ядро без UI** | `okruga-core` не знает про egui. Логику можно тестировать, запускать из CLI и позже перенести на другой UI (Slint/Tauri) без переписывания. |
| **tokio + reqwest (rustls)** | Параллельные загрузки, таймауты, ретраи; rustls не тянет OpenSSL. |
| **serde/serde_json** | Метаданные Mojang, манифест, настройки, аккаунты. |
| **zip** | Распаковка нативных библиотек. |
| **CLI-крейт** | Headless-проверка установки/запуска, диагностика, будущий CI. |

Зафиксированный бюджет: release-exe ≤ 15 МБ, старт ≤ 300 мс, простой ≤ 150 МБ
RAM, инкрементальная сборка ≤ 10 с, чистая ≤ 8 мин на 4 ядрах.

Лицензия: GPL-3.0-only (проект производный от GPL-кода Prism/PineconeMC).

## 3. Структура репозитория

```
OLauncherFlash/
  Cargo.toml                 workspace
  docs/ARCHITECTURE.md       этот файл
  docs/STATUS.md             живой журнал и чеклист
  crates/core/               okruga-core — вся логика
    src/
      lib.rs                 Launcher: сборка зависимостей
      paths.rs               каталоги и портативный режим
      settings.rs            settings.json
      hashes.rs              SHA-1/256/512, maven-пути, имена
      http.rs                HTTP-клиент, загрузки, прогресс
      progress.rs            потокобезопасный прогресс
      manifest.rs            okruga.json + валидация
      meta/
        mod.rs               сервис метаданных и кэш версий
        model.rs             модели version JSON Mojang
        rules.rs             правила os/features
      assets.rs              asset index + objects
      libraries.rs           библиотеки, нативы, classpath
      java.rs                поиск и установка Java
      launch.rs              аргументы и запуск процесса
      auth/
        mod.rs               Account, AccountStore
        microsoft.rs         device code + Xbox + Minecraft
        ely.rs               device code Ely.by + профиль
      modrinth.rs            API Modrinth
      instance.rs            instance.json, список профилей
      loader/
        mod.rs               выбор загрузчика
        fabric.rs            Fabric/Quilt profile JSON
        forge.rs             Forge/NeoForge (позже)
      pipeline.rs            установка сборки и запуск
  crates/cli/                okruga-cli
  crates/ui/                 okruga (eframe)
```

Правило зависимостей: `ui → core`, `cli → core`; ядро не зависит от UI-крейтов.
В ядре нет `unwrap()` на внешних данных, ошибки — `anyhow` с понятным текстом.

## 4. Раскладка данных

Корень (по умолчанию `%APPDATA%\OkrugaLauncher`, либо папка exe при
`portable.txt`, либо `-d <dir>`):

```
settings.json
accounts.json
logs/
meta/
  version_manifest_v2.json
  versions/<id>.json          кэш version JSON (ваниль и профили загрузчиков)
  cache/                      служебные ответы (java all.json и т.п.)
game/                         настройка game_dir может перенести
  libraries/
  assets/
    indexes/<assets>.json
    objects/<xx>/<hash>
  versions/<mc>/<mc>.jar      клиент
  java/<component>/           авто-установленный рантайм Mojang
  instances/
    okruga/                   управляемая сборка
      instance.json
      mods/
      mods/.okruga-state.json принадлежность модов сборке
      logs/
      natives/<version>/
      saves/ options.txt ...
    <personal>/               личные профили
```

Инстанс — это игровая папка. Управляемый slug — `okruga`.

## 5. Потоки

### Установка / «Играть»

1. Загрузить `okruga.json` (URL из настроек, env `OKRUGA_PACK_URL` или
   локальный файл рядом с exe/в корне/в game).
2. Разрешить версию: `piston-meta` → version JSON; при загрузчике — profile
   JSON Fabric/Quilt и слияние с ванилью.
3. Гарантировать Java нужной мажорной версии: найти локальную, иначе скачать
   рантайм Mojang (`all.json` → manifest → файлы).
4. Скачать клиент, библиотеки (с учётом rules), natives, asset index и objects,
   log4j-конфиг. Существующие файлы пропускаются по размеру; скачанные —
   проверяются по хэшу.
5. Моды: `api.modrinth.com/v2/version/<versionId>` → основной файл → SHA-512.
   Файлы, которыми владеет сборка, перечислены в `.okruga-state.json`; при
   обновлении удаляются только они, личные моды остаются.
6. Записать `instance.json` (ревизия, identity, версия, загрузчик, сервер).
7. Собрать аргументы, распаковать нативы, запустить Java с логом в
   `instances/<slug>/logs/latest.log` и прямым подключением к серверу.

### Авторизация

- **Microsoft**: device code (`login.microsoftonline.com/consumers/oauth2/v2.0`),
  затем Xbox Live → XSTS → `login_with_xbox` → профиль Minecraft. Без
  локального HTTP-сервера и без секрета клиента.
- **Ely.by**: device code на `account.ely.by/api/oauth2/v1`, профиль через
  `account.ely.by/api/mojang/services/minecraft/profile`; OAuth-токен
  используется как Yggdrasil-токен.
- **Офлайн**: UUID v3 от `OfflinePlayer:<ник>`.
- Токены и выбранный аккаунт — в `accounts.json` (атомарная запись).

Client id задаются в настройках. Без них соответствующий вход отключён с
понятным сообщением — id регистрирует владелец проекта.

## 6. Формат `okruga.json`

Совместим с текущим лаунчером:

```json
{
  "revision": 3,
  "minecraft": "26.3",
  "server": "bobik.sos-al.net",
  "loader": { "type": "fabric", "version": "0.20.1" },
  "mods": [{ "name": "Fabric API", "versionId": "abc123", "release": "0.100.0" }]
}
```

Правила: `revision ≥ 1`; версии — `[A-Za-z0-9][A-Za-z0-9._+-]{0,79}`; моды —
до 100, уникальные имена и `versionId`; `loader ∈ {fabric, quilt, forge,
neoforge}`; сервер — host/ipv6 + порт 1–65535; моды без загрузчика запрещены.
`identity` — SHA-256 JSON без поля `server`; смена адреса сервера не требует
новой ревизии.

## 7. Прогресс и фоновые задачи

`Progress` — атомарные счётчики + callback, throttle 100 мс. UI подписывается
колбэком, который отправляет событие в канал и вызывает `request_repaint`.
Задачи установки/запуска идут в tokio; UI никогда не блокируется.

## 8. Соглашения кода

- Идентификаторы и API — по-английски, doc-комментарии и тексты для игрока —
  по-русски.
- Ошибки: `anyhow::Context` с действием («не удалось скачать …»).
- Никакой логики в UI, кроме состояния и отрисовки.
- Новые внешние данные сначала валидируются, потом используются.
- Каждый модуль с нетривиальной логикой имеет unit-тесты; сетевые тесты не
  обязательны.

## 9. Команды

```powershell
cargo test -p okruga-core          # unit-тесты
cargo run -p okruga-cli -- doctor  # диагностика
cargo run -p okruga-cli -- resolve 26.3
cargo run -p okruga-ui             # лаунчер
cargo build --release              # exe в target/release
```

## 10. Осознанные упрощения

- Пока только Windows x64 (пути, создание процесса); архитектура готова к
  другим ОС.
- Forge/NeoForge — отдельный этап (installer jar), интерфейс загрузчика уже
  выделен.
- Импорт старых инстансов Prism не делаем: своя раскладка, перенос данных —
  отдельная задача.
- Автообновление лаунчера — после паритета по функциям.


## 11. Ревизия UI и профилей (декабрь 2026)

- Каркас: постоянный левый сайдбар (Главная / Профили / Настройки), аккаунт и
  статус сборки внизу. Контент — рабочая область с заголовком страницы.
- Главная: список релизов Mojang (без снапшотов), поиск, метки установленных
  загрузчиков (V/F/Q), панель выбранной версии с Vanilla/Fabric/Quilt,
  одной кнопкой «Скачать»/«Играть» и прогрессом.
- Быстрые версии: отдельные инстансы `quick-<mc>-<loader>` (kind=Quick),
  не показываются в профилях; готовность — флаг `ready`.
- Профили: managed «Округа» + personal. Поля `auto_connect`, `server`,
  `mods`, `ready`. Создание: версия, загрузчик, автоподключение, поиск
  Modrinth; обязательные зависимости раскрываются автоматически.
- Аккаунты: пока только офлайн. Код device code Microsoft/Ely сохранён в
  `okruga-core`, но из UI убран до появления client id.
- Настройки: подразделы Общие / Папка и Java / Аккаунты / Логи. Путь игры —
  общий для versions/libraries/assets; профили хранят миры и моды отдельно.
- Дизайн: Golos Text (текст), Russo One (заголовки), JetBrains Mono (версии);
  тёмная зимняя палитра, один латунный акцент, тонкие границы, без
  glassmorphism и фиолетовых градиентов.
- Проверка UI: `tools/capture.ps1` с DPI-awareness, автоматическим сдвигом
  окна внутрь экрана и `-Crop` для элементов.
- Forge/NeoForge и OptiFine исключены из объёма. Перенос старых данных не
  делается. Поставка — портативный exe; автообновление с GitHub-релизов —
  после создания репозитория.
