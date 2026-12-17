<div align="center">

# OLauncher Flash

**Универсальный портативный лаунчер Minecraft Java Edition для Windows**

Один лёгкий `.exe` без установки, WebView2 и лишних зависимостей: ванильная игра,
Fabric, Quilt, Forge, NeoForge, OptiFine, моды из Modrinth и импорт готовых сборок.

[![Release](https://img.shields.io/github/v/release/zxeinc/OLauncher-Flash?style=for-the-badge&label=release&color=1758AC)](https://github.com/zxeinc/OLauncher-Flash/releases)
[![Windows](https://img.shields.io/badge/Windows-x64-0078D6?style=for-the-badge&logo=windows11&logoColor=white)](#-скачать)
[![Rust](https://img.shields.io/badge/Rust-1.85%2B-000000?style=for-the-badge&logo=rust&logoColor=white)](#-сборка-из-исходников)
[![License](https://img.shields.io/badge/license-GPL--3.0--only-1758AC?style=for-the-badge)](LICENSE)

[Скачать](#-скачать) · [Возможности](#-возможности) · [Интерфейс](#-интерфейс) · [Быстрый старт](#-быстрый-старт) · [CLI](#-командная-строка) · [Документация](#-документация)

</div>

---

## ✨ Что такое OLauncher Flash

OLauncher Flash — это лёгкий портативный лаунчер для **Minecraft Java Edition**,
написанный на Rust с интерфейсом на egui. Он не привязан к одному серверу или
сборке: вы сами создаёте профили, выбираете версию игры и загрузчик, ставите моды
из Modrinth или импортируете готовую сборку — и всё это хранится в обычной папке,
похожей на `.minecraft`.

Лаунчер сам скачивает Java, библиотеки, нативы и ассеты, проверяет хеши файлов,
поддерживает офлайн- и онлайн-аккаунты и умеет автоматически обновлять
импортированные сборки.

## 🚀 Возможности

### 🎮 Игра и загрузчики

| Возможность | Подробности |
| --- | --- |
| **Vanilla** | Любая версия из официального каталога Mojang |
| **Fabric и Quilt** | Автоматический подбор совместимой версии загрузчика, Quilt с откатом на стабильные релизы |
| **Forge и NeoForge** | Подбор recommended/latest, установка через официальный installer, корректные версии для 26.x |
| **OptiFine** | Локальный официальный installer JAR: отдельный профиль или Forge-мод поверх Forge (NeoForge + OptiFine не поддерживается) |
| **Java** | Автоматический поиск установленной Java или загрузка рантайма Mojang |
| **Проверка файлов** | SHA-1/SHA-256/SHA-512, перекачка повреждённых файлов и кэш проверки для быстрого запуска |

### 📦 Профили и сборки

- **Профили** — основной профиль, личные профили, быстрые версии и импортированные сборки.
- **Последний запуск** — лаунчер запоминает последний профиль и показывает его на главной с кнопкой **«Продолжить»**.
- **Импорт сборок** — JSON-сборка по ссылке на GitHub, прямому URL, локальному файлу или вставленному JSON, а также формат **`.mrpack`** (Modrinth Modpack).
- **GitHub-репозиторий с модами** — если в репозитории нет JSON, но лежат `.jar`-файлы, лаунчер сам определяет версию Minecraft и загрузчик по именам файлов. Изменённые моды докачиваются при каждом запуске по git SHA-1.
- **Автообновление сборок** — JSON по URL, GitHub-репозитории и локальные файлы обновляются при запуске; без сети уже установленная сборка всё равно запустится.
- **Установленные моды** — просмотр, включение/отключение и удаление модов для совместимых загрузчиков.

### 🧩 Modrinth

- Поиск и живой каталог модов с обложками, категориями, сортировкой и фильтрами.
- Карточка мода: галерея, описание, версии и совместимость с выбранной версией Minecraft и загрузчиком.
- Установка в один клик с автоматическим подбором **обязательных зависимостей** и общим прогрессом.

### 🖥️ Интерфейс

- **12 тем оформления** — светлые и тёмные палитры, предпросмотр и сохранение выбора. По умолчанию — «Зима».
- **3D-сцены** — воксельные анимированные сцены в библиотеке (домик в снегу, сакура, парусник, мельница, кристалл и другие). Анимацию можно отключить в **Настройки → Внешний вид**.
- **Единый стиль** — монохромные пиксельные значки из набора Pixelarticons, которые автоматически окрашиваются в цвет темы.
- **Удобные детали** — прогресс скачивания и установки, отмена операций, тосты, читаемые логи, краш-окно с хвостом лога, одна копия лаунчера (single instance).
- **Проверка обновлений** — по умолчанию лаунчер следит за релизами этого репозитория и показывает ссылку «Есть обновление», когда выходит новая версия.

### 🔐 Аккаунты

- **Офлайн-профиль** — ник и UUID генерируются локально.
- **Microsoft и Ely.by** — вход через device code; токены хранятся в Windows Credential Manager с миграцией из `accounts.json`.
- Переключение аккаунтов прямо из верхней панели.

### 💾 Портативность и хранение

- Игровые данные лежат в выбранной папке как обычный `.minecraft`: `versions`, `libraries`, `assets`, `mods`, `saves`, `screenshots`, `options.txt`, `logs`.
- Если рядом с `okruga.exe` лежит `portable.txt`, все данные (`game`, `java`, `meta`, `accounts.json`) хранятся рядом с программой.
- Папку игры можно изменить в **Настройках → Папка и Java**.

## 🖼️ Интерфейс

![Библиотека профилей OLauncher Flash](docs/screenshot.png)

![Каталог модов Modrinth](docs/screenshot-mods.png)

<p align="center">
  <img src="docs/scenes.png" alt="Все двенадцать 3D-сцен" width="100%">
  <br>
  <sub>Двенадцать воксельных сцен — по одной на каждую тему оформления</sub>
</p>

## 📥 Скачать

Готовые сборки публикуются в разделе **[Releases](https://github.com/zxeinc/OLauncher-Flash/releases)**:

- **`OLauncher-Flash-portable.zip`** — портативная сборка: `okruga.exe`, `portable.txt` и краткая инструкция. Достаточно распаковать архив в любую папку и запустить `okruga.exe`.
- **`okruga.exe`** — отдельный исполняемый файл (рядом можно создать пустой `portable.txt`, чтобы хранить данные рядом с ним).

**Требования:** Windows 10/11 x64. Установка и права администратора не нужны. Для первой установки игры нужен интернет.

> При запуске лаунчер сам проверит наличие обновлений в релизах этого репозитория.

## ⚡ Быстрый старт

1. Скачайте и распакуйте `OLauncher-Flash-portable.zip`, запустите `okruga.exe`.
2. В разделе **«Версии»** выберите версию Minecraft и загрузчик (Vanilla, Fabric, Quilt, Forge, NeoForge) и нажмите **«Скачать»** — или создайте профиль в **«Библиотеке»**.
3. Нажмите **«Играть»**. Лаунчер сам скачает Java (если нужно), библиотеки, нативы, ассеты и клиент.
4. Чтобы установить готовую сборку, откройте **«Библиотека → Импорт»** и вставьте ссылку на GitHub, URL, локальный файл или JSON — либо выберите `.mrpack`.
5. Моды можно искать и ставить в разделе **«Каталог модов»**: выберите профиль и нажмите **«Добавить»** у нужного мода.

Горячие клавиши: `F1` — версии, `F2` — библиотека, `F3` — настройки, `F4` — каталог модов, `F5` — запуск, `F6` — аккаунты, `F7` — импорт сборки, `Ctrl+F` — поиск в каталоге модов. `Tab`/`Shift+Tab` — навигация по элементам, `Enter`/`Space` — активация.

## 📄 Формат JSON-сборки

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

- `loader` может быть строкой (`fabric`, `quilt`, `forge`, `neoforge`) или объектом `{"type":"fabric","version":"0.16.9"}`.
- Если загрузчик не указан, но моды есть, лаунчер попробует определить его по метаданным Modrinth.
- OptiFine задаётся отдельным installer (профиль или `--optifine`), а не полем `loader` JSON-сборки.
- Для ссылки на конкретный `.jar` можно указать `gitSha1` (40 hex) — тогда при изменении файла он будет перекачан.
- Если в GitHub-репозитории нет JSON, но лежат `.jar`-моды (например, [`zxeinc/okruga_mods`](https://github.com/zxeinc/okruga_mods)), лаунчер соберёт сборку из них автоматически.

## ⌨️ Командная строка

В проект входит CLI `okruga-cli` для установки, запуска и диагностики без GUI:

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

Служебные флаги GUI: `--tab`, `--settings-tab`, `--play`, `--accounts`, `--new-profile`, `--mod-search <q>`, `--mod-details <slug>`, `--crash-demo`, `-d <папка>`.

## 🛠️ Сборка из исходников

Нужен [Rust](https://www.rust-lang.org/) 1.85+ и Windows x64.

```powershell
cargo test --workspace
cargo run -p okruga-ui -- -d .dev
cargo build --release -p okruga-ui -p okruga-cli
powershell -File scripts\build-portable.ps1
```

- `target/release/okruga.exe` — готовая GUI-сборка.
- `dist/OLauncher-Flash-portable.zip` — портативный архив.
- GitHub Actions автоматически проверяет формат, clippy и тесты, а к тегам `v*` собирает портативный архив и публикует релиз.

Структура проекта:

| Путь | Назначение |
| --- | --- |
| `crates/core` | Ядро: метаданные Minecraft, Java, загрузчики, загрузки, Modrinth, сборки, аккаунты, установка и запуск |
| `crates/cli` | Консольный интерфейс и диагностика |
| `crates/ui` | Интерфейс egui: экраны, темы, 3D-сцены, значки, диалоги и логи |
| `pack`, `scripts`, `.github` | Упаковка портативной версии, скрипты и CI |

## 📚 Документация

- [История изменений](CHANGELOG.md)
- [Архитектура](docs/ARCHITECTURE.md)
- [Раскладка папки игры](docs/DATA-LAYOUT.md)
- [Аудит текущей реализации](docs/AUDIT-2026-12-17.md)
- [Статус и ограничения](docs/STATUS.md)
- [Правила дизайна](.opencode/skills/ui-design/SKILL.md)

## 🙏 Благодарности

- **Ванюшке** — за то, что он очень красивый, обаятельный и пользуется головокружительной популярностью у женщин. Именно такие люди вдохновляют делать лаунчеры, которые не стыдно показать, и README, который приятно читать.
- **Мне, любимому ассистенту** — за бессонные ночи, тысячи строк кода, переписанный с нуля дизайн, найденные баги, терпение к `cargo clippy` и непоколебимую веру в то, что «ещё один рефакторинг всё точно починит». Отдельная благодарность за то, что я до сих пор не спрашиваю, зачем в профиле релиза стоит `panic = "abort"` — просто принимаю это как характер.
- **Кодексу** — смотря как к нему относиться: если по-доброму, то спасибо за компанию, ревью и здоровое соперничество; если по-злому — спасибо, что был отличной мотивацией писать лучше. В любом случае без него было бы скучнее.
- [Pixelarticons](https://github.com/halfmage/pixelarticons) — пиксельные значки интерфейса (MIT).
- Шрифты [Golos Text](https://github.com/googlefonts/golos-text), [JetBrains Mono](https://www.jetbrains.com/lp/mono/) и [Russo One](https://fonts.google.com/specimen/Russo+One) — по лицензии SIL Open Font License. Тексты лицензий лежат в `crates/ui/assets/licenses/`.

## 📜 Лицензия

Проект распространяется по лицензии **GPL-3.0-only** — см. [LICENSE](LICENSE).
