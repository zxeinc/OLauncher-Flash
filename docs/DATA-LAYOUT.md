# Раскладка папки игры

**Основной профиль в корне выбранной папки, остальные в
`instances/`**. Это даёт привычный вид `%APPDATA%\.minecraft` и при этом
позволяет держать несколько версий/сборок без смешивания миров и модов.

## Дерево

```
<game_dir>/
  versions/
    26.3/
      26.3.json          version JSON Mojang
      26.3.jar           клиент
    fabric-loader-0.20.1-26.3/
      fabric-loader-0.20.1-26.3.json
  libraries/
    optifine/
      OptiFine/<mc>_<edition>/OptiFine-<mc>_<edition>.jar
      launchwrapper-of/<ver>/launchwrapper-of-<ver>.jar
  assets/
    indexes/
    objects/
  mods/                  основной профиль
  saves/
  screenshots/
  resourcepacks/
  shaderpacks/
  config/                создают моды
  crash-reports/
  logs/
    latest.log
  options.txt            создаёт игра
  servers.dat            создаёт игра
  instance.json          основной профиль (kind = main)
  launcher_profiles.json создаёт Forge/NeoForge installer
  instances/
    build-my-pack/
      instance.json
      mods/
      saves/
      screenshots/
      options.txt
      logs/
    quick-26.3/
      ...
  .okruga/               служебные файлы лаунчера
    java/                если папка игры задана вручную
    installers/
      optifine/          локальные OptiFine installer jar
```

## Правила

1. `game_dir` — корень данных, а не папка одной версии.
2. У базового релиза в `versions/<id>/` лежат `<id>.json` и `<id>.jar`. Производной версии загрузчика может быть достаточно собственного JSON и JAR базовой игры.
   В `instance.json` хранятся `last_played_at` (последний успешный запуск),
   `source`/`build_identity` сборки и `mods`; у GitHub-модов в `mods`
   записывается `git_sha1`, чтобы при следующем запуске перекачать только
   изменившиеся jar.
3. Fabric/Quilt: пишем vanilla `<mc>.json` и `<loader-id>.json` с
   `inheritsFrom`.
4. `libraries/` и `assets/` общие для всех профилей.
5. Миры/моды/скриншоты/настройки — у каждого профиля свои:
   у основного в корне, у остальных в `instances/<slug>/`.
   Для Forge + OptiFine installer jar копируется в профиль как
   `mods/OptiFine-<mc>_<edition>.jar`; файл не входит в
   `.okruga-state.json`, поэтому не удаляется при обновлении списка модов.
   Совмещение OptiFine с NeoForge в лаунчере отключено.
6. Java при заданном вручную `game_dir` живёт в `<game_dir>/.okruga/java`,
   иначе — в корне лаунчера.
7. `settings.json`, `accounts.json`, `meta/` остаются в корне лаунчера: они
   нужны до чтения настроек. Это осознанное ограничение.
   `meta/cache/verified.json` — кэш проверенных библиотек/ассетов: путь,
   размер, mtime и хэш; он позволяет не пересчитывать все SHA-1 при каждом
   запуске. `meta/cache/github-*.json` — ETag-кэш ответов GitHub API
   (repo/tree/contents) для условных запросов и офлайн-fallback.
   Токены Microsoft/Ely.by при доступном Windows Credential Manager лежат
   в нём (service `OkrugaLauncher`), а не в `accounts.json`; при недоступном
   хранилище остаётся plaintext-fallback.
8. Относительные пути `game_dir` разрешаются от корня лаунчера, не от CWD.
9. Длинные пути Windows и кириллица должны работать; путь проверяется на
   запись перед сохранением.

## Что видит игрок

После установки в выбранной папке есть `versions/26.3/26.3.json` и
`26.3.jar`, `libraries`, `assets`, `mods`, `saves`, `screenshots`,
`options.txt`, `logs`. Это похоже на `.minecraft`, а не на «одинокий jar».

## Импорт существующей папки

Можно выбрать `%APPDATA%\.minecraft` или заранее скопированный
`D:\Minecraft`:

- существующие `versions/libraries/assets` переиспользуются;
- `mods/saves/screenshots/options.txt` сохраняются;
- `launcher_accounts.json`/токены не копируются;
- отсутствующие `<id>.json` дописываются при следующей установке/запуске.

## Миграция старых данных

- Старый `instances/okruga` (kind=managed) читается как legacy-профиль,
  поля `server`/`auto_connect` игнорируются; его можно удалить.
- Orphan-папки `versions/fabric-loader-*` от старых сборок автоматически не
  удаляются; их видно в диагностике.

### Незавершённая установка в 0.1.4

В новом основном или быстром профиле поле `loader.type` сохраняет выбранный загрузчик уже до скачивания. Пустое значение `loader.version` означает, что точный выпуск будет запрошен при следующей попытке. После установки в файле есть конкретный номер.

### Совместимость с 0.1.1

Быстрый выбор памяти и разрешения меняет существующие поля `memory_mb`, `game_width` и `game_height` в настройках. Перенос данных профилей не требуется.
