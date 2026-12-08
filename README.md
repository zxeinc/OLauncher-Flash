# Okruga Launcher

Лёгкий лаунчер сервера «Округа» для Minecraft Java Edition. Переписан с нуля
на Rust: один exe, без Qt и WebView2, быстрый старт.

## Что уже работает

- главный экран с управляемой сборкой, аккаунтом и кнопкой «Играть»;
- `okruga.json`: ревизия, версия Minecraft, загрузчик, точные версии модов;
- установка Minecraft, библиотек, нативов, ассетов и логов;
- автоматическая установка Java (рантайм Mojang), если её нет;
- Fabric/Quilt, моды Modrinth с проверкой SHA-512;
- офлайн-профили, вход Microsoft и Ely.by по device code;
- обновление сборки без удаления личных модов;
- прямое подключение к серверу, читаемые логи, настройки памяти и папки игры.

Проверено: ванильный Minecraft 26.3 и Fabric 0.20.1 + Fabric API запускаются.

## Сборка и запуск

```powershell
cargo test -p okruga-core
cargo run -p okruga-ui -- -d .dev
```

Диагностика без UI:

```powershell
cargo run -p okruga-cli -- --dir .dev doctor
cargo run -p okruga-cli -- --dir .dev --pack ..\OLauncher\pack\okruga.json install
cargo run -p okruga-cli -- --dir .dev launch --name Steve
```

Release:

```powershell
cargo build --release -p okruga-ui
# target\release\okruga.exe
```

## Горячие клавиши

`F1` — играть, `F2` — профили, `F3` — логи, `F4` — настройки, `F5` —
запустить игру, `F6` — аккаунты. Для автотестов: `--tab <home|profiles|logs|
settings>`, `--play`, `--accounts`, `-d <папка>`.

## Документация

- [Архитектура и решения](docs/ARCHITECTURE.md)
- [Текущий статус и журнал](docs/STATUS.md)

## Структура

```
crates/core   okruga-core — вся логика без UI
crates/cli    okruga-cli  — headless-установка и диагностика
crates/ui     okruga      — eframe-интерфейс
```

Лицензия: GPL-3.0-only.
