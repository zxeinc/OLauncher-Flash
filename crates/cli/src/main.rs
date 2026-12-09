//! Headless-интерфейс: диагностика, установка и запуск без UI.

use anyhow::{bail, Context, Result};
use okruga_core::auth::Account;
use okruga_core::catalog::VersionSpec;
use okruga_core::instance::Instance;
use okruga_core::java;
use okruga_core::manifest::LoaderKind;
use okruga_core::pipeline::InstallOptions;
use okruga_core::{Launcher, Pack, Progress, ProgressSnapshot};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("ошибка: {error:#}");
        std::process::exit(1);
    }
}

#[derive(Default)]
struct Options {
    dir: Option<PathBuf>,
    url: Option<String>,
    pack: Option<PathBuf>,
    skip_assets: bool,
    name: String,
    memory: Option<u32>,
    wait: bool,
    mc: Option<String>,
    loader: Option<String>,
    mods: Option<String>,
    server: Option<String>,
    auto: bool,
}

async fn run() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let options = parse_options(&mut args)?;
    let command = args.first().map(String::as_str).unwrap_or("doctor");

    let mut launcher = Launcher::new(options.dir.clone())?;
    if let Some(url) = &options.url {
        launcher.settings.pack_url = Some(url.clone());
    }
    let pack = match &options.pack {
        Some(path) => {
            let bytes = std::fs::read(path)
                .with_context(|| format!("не удалось прочитать {}", path.display()))?;
            Some(Pack::parse(&bytes)?)
        }
        None => None,
    };

    match command {
        "doctor" => doctor(&launcher, pack.as_ref()).await,
        "pack" => show_pack(&launcher, pack.as_ref()).await,
        "resolve" => resolve(&launcher, args.get(1).map(String::as_str), pack.as_ref()).await,
        "java" => show_java(&launcher, pack.as_ref()).await,
        "install" => install(&launcher, pack.as_ref(), &options)
            .await
            .map(|_| ()),
        "launch" => launch(&launcher, pack.as_ref(), &options).await,
        "mods" => search_mods(&launcher, args.get(1).map(String::as_str), &options).await,
        "profile" => create_profile(&launcher, args.get(1).map(String::as_str), &options).await,
        "play-profile" => play_profile(&launcher, args.get(1).map(String::as_str), &options).await,
        "update" => check_update(&launcher, args.get(1).map(String::as_str)).await,
        other => bail!(
            "неизвестная команда {other}; доступны: doctor, pack, resolve, java, install, launch"
        ),
    }
}

fn parse_options(args: &mut Vec<String>) -> Result<Options> {
    let mut options = Options {
        name: "Игрок".to_string(),
        ..Default::default()
    };
    let mut rest = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let argument = args[index].clone();
        match argument.as_str() {
            "--dir" => {
                options.dir = Some(take_value(args, &mut index, "--dir")?.into());
            }
            "--url" => options.url = Some(take_value(args, &mut index, "--url")?),
            "--pack" => options.pack = Some(take_value(args, &mut index, "--pack")?.into()),
            "--skip-assets" => options.skip_assets = true,
            "--name" => options.name = take_value(args, &mut index, "--name")?,
            "--memory" => {
                options.memory = Some(take_value(args, &mut index, "--memory")?.parse()?);
            }
            "--wait" => options.wait = true,
            "--mc" => options.mc = Some(take_value(args, &mut index, "--mc")?),
            "--loader" => options.loader = Some(take_value(args, &mut index, "--loader")?),
            "--mods" => options.mods = Some(take_value(args, &mut index, "--mods")?),
            "--server" => options.server = Some(take_value(args, &mut index, "--server")?),
            "--auto" => options.auto = true,
            other if other.starts_with("--") => bail!("неизвестный параметр {other}"),
            _ => rest.push(argument),
        }
        index += 1;
    }
    *args = rest;
    Ok(options)
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .with_context(|| format!("после {flag} нужно значение"))
}

async fn doctor(launcher: &Launcher, pack: Option<&Pack>) -> Result<()> {
    println!("Корень:       {}", launcher.paths.root.display());
    println!("Игровые данные: {}", launcher.game_dir().display());
    println!("Java в лаунчере: {}", launcher.paths.java_dir().display());
    println!();
    match load_pack(launcher, pack).await {
        Ok(pack) => {
            println!(
                "Сборка: ревизия {}, Minecraft {}, загрузчик {}, модов {}",
                pack.revision,
                pack.minecraft,
                pack.loader
                    .as_ref()
                    .map(|loader| format!("{} {}", loader.kind.as_str(), loader.version))
                    .unwrap_or_else(|| "нет".to_string()),
                pack.mods.len()
            );
            println!("Сервер: {}", pack.server_address("bobik.sos-al.net"));
            println!("Статус: {:?}", launcher.pack_status(&pack));
        }
        Err(error) => println!("Сборка: {error:#}"),
    }
    println!();
    let installs = java::discover(
        launcher.settings.java_path.as_deref(),
        &launcher.paths.java_dir(),
    );
    if installs.is_empty() {
        println!("Java: не найдена (лаунчер скачает рантайм Mojang)");
    } else {
        println!("Java:");
        for install in installs {
            println!("  - {}", install.description());
        }
    }
    Ok(())
}

async fn show_pack(launcher: &Launcher, pack: Option<&Pack>) -> Result<()> {
    let pack = load_pack(launcher, pack).await?;
    println!("ревизия:   {}", pack.revision);
    println!("minecraft: {}", pack.minecraft);
    println!("сервер:    {}", pack.server_address("bobik.sos-al.net"));
    println!("identity:  {}", pack.identity);
    println!("status:    {:?}", launcher.pack_status(&pack));
    if let Some(loader) = &pack.loader {
        println!("загрузчик: {} {}", loader.kind.as_str(), loader.version);
    }
    for (index, entry) in pack.mods.iter().enumerate() {
        println!(
            "  {}. {} — {} ({})",
            index + 1,
            entry.name,
            entry.release(),
            entry.version_id
        );
    }
    Ok(())
}

async fn resolve(launcher: &Launcher, id: Option<&str>, pack: Option<&Pack>) -> Result<()> {
    let version = match id {
        Some(id) => launcher.meta.resolve(id).await?,
        None => {
            let pack = load_pack(launcher, pack).await?;
            launcher.resolve_version(&pack).await?
        }
    };
    println!("id:          {}", version.id);
    println!("тип:         {}", version.kind);
    println!("mainClass:   {}", version.main_class);
    println!(
        "java:        {}",
        version
            .java
            .as_ref()
            .map(|java| format!(
                "{} ({})",
                java.major_version,
                java.component.clone().unwrap_or_default()
            ))
            .unwrap_or_else(|| "не указана".to_string())
    );
    println!("assets:      {}", version.asset_name());
    println!("libraries:   {}", version.libraries.len());
    println!("jvm args:    {}", version.arguments.jvm.len());
    println!("game args:   {}", version.arguments.game.len());
    Ok(())
}

async fn show_java(launcher: &Launcher, pack: Option<&Pack>) -> Result<()> {
    let required = match load_pack(launcher, pack).await {
        Ok(pack) => launcher
            .resolve_version(&pack)
            .await
            .ok()
            .and_then(|version| version.java_major()),
        Err(_) => None,
    };
    println!("требуется:   {:?}", required);
    for install in java::discover(
        launcher.settings.java_path.as_deref(),
        &launcher.paths.java_dir(),
    ) {
        println!("  {} {}", install.major, install.exe.display());
    }
    Ok(())
}

async fn install(
    launcher: &Launcher,
    pack: Option<&Pack>,
    options: &Options,
) -> Result<okruga_core::pipeline::Installed> {
    let pack = load_pack(launcher, pack).await?;
    let progress = console_progress();
    let installed = launcher
        .install(
            &pack,
            InstallOptions {
                skip_assets: options.skip_assets,
            },
            &progress,
        )
        .await?;
    println!();
    println!("Готово:");
    println!("  Java:      {}", installed.java.description());
    println!("  клиент:    {}", installed.client_jar.display());
    println!("  библиотек: {}", installed.libraries.len());
    println!("  инстанс:   {}", installed.instance.dir.display());
    Ok(installed)
}

async fn launch(launcher: &Launcher, pack: Option<&Pack>, options: &Options) -> Result<()> {
    let installed = match install(launcher, pack, options).await {
        Ok(installed) => installed,
        Err(error) => return Err(error).context("установка перед запуском"),
    };
    let account = Account::offline(&options.name);
    let memory = options.memory.unwrap_or(launcher.settings.memory_mb());
    let mut process = launcher.launch(&installed, &account, memory).await?;
    println!(
        "Minecraft запущен (PID {}), лог игры: {}",
        process
            .child
            .id()
            .map(|id| id.to_string())
            .unwrap_or_else(|| "?".to_string()),
        installed.instance.log_file().display()
    );
    if process.log_path.exists() {
        println!("stdout Java: {}", process.log_path.display());
    }
    if options.wait {
        let status = process.child.wait().await?;
        println!("Minecraft завершился: {status}");
    }
    Ok(())
}

async fn load_pack(launcher: &Launcher, override_pack: Option<&Pack>) -> Result<Pack> {
    match override_pack {
        Some(pack) => Ok(pack.clone()),
        None => launcher.load_pack().await,
    }
}

async fn search_mods(launcher: &Launcher, query: Option<&str>, options: &Options) -> Result<()> {
    let query = query.unwrap_or("sodium");
    let mc = options.mc.clone().unwrap_or_else(|| "26.3".to_string());
    let loader = parse_loader(options.loader.as_deref());
    let hits = okruga_core::modrinth::search(&launcher.http, query, &mc, loader, 10).await?;
    println!(
        "{mc} · {} · найдено {}",
        options.loader.as_deref().unwrap_or("vanilla"),
        hits.len()
    );
    for (index, hit) in hits.iter().enumerate() {
        println!(
            "  {}. {} [{}] — {} ({} загрузок)",
            index + 1,
            hit.title,
            hit.slug,
            truncate(&hit.description, 90),
            hit.downloads
        );
    }
    Ok(())
}

async fn create_profile(launcher: &Launcher, name: Option<&str>, options: &Options) -> Result<()> {
    let name = name.unwrap_or("Тестовый профиль");
    let mc = options.mc.clone().unwrap_or_else(|| "26.3".to_string());
    let loader = parse_loader(options.loader.as_deref());
    let spec = VersionSpec::new(mc, loader);
    let slugs: Vec<String> = options
        .mods
        .as_deref()
        .map(|value| {
            value
                .split(',')
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let progress = console_progress();
    let instance = launcher
        .create_profile(
            name,
            &spec,
            options.auto,
            options.server.clone(),
            &slugs,
            &progress,
        )
        .await?;
    println!();
    println!(
        "Профиль создан: {} ({})",
        instance.config.name,
        instance.dir.display()
    );
    println!(
        "  версия: {} · {:?}",
        instance.config.minecraft,
        instance
            .config
            .loader
            .as_ref()
            .map(|l| (l.kind, &l.version))
    );
    println!("  модов: {}", instance.config.mods.len());
    for profile_mod in &instance.config.mods {
        println!("    - {} ({})", profile_mod.name, profile_mod.version_id);
    }
    println!(
        "  автоподключение: {} {:?}",
        instance.config.auto_connect, instance.config.server
    );
    Ok(())
}

async fn play_profile(launcher: &Launcher, slug: Option<&str>, options: &Options) -> Result<()> {
    let slug = slug.unwrap_or("okruga");
    let dir = Instance::path(&launcher.game_dir(), slug);
    let instance = Instance::open(dir)?;
    let account = Account::offline(&options.name);
    let progress = console_progress();
    let mut game = launcher
        .play_instance(
            &instance,
            &account,
            options.memory.unwrap_or(launcher.settings.memory_mb()),
            &progress,
        )
        .await?;
    println!();
    println!("Запущено, PID {:?}", game.child.id());
    if options.wait {
        let status = game.child.wait().await?;
        println!("Minecraft завершился: {status}");
    }
    Ok(())
}

fn parse_loader(value: Option<&str>) -> Option<LoaderKind> {
    match value.unwrap_or("").to_lowercase().as_str() {
        "fabric" => Some(LoaderKind::Fabric),
        "quilt" => Some(LoaderKind::Quilt),
        _ => None,
    }
}

fn truncate(value: &str, limit: usize) -> String {
    let mut chars: String = value.chars().take(limit).collect();
    if value.chars().count() > limit {
        chars.push('…');
    }
    chars
}

async fn check_update(launcher: &Launcher, repo: Option<&str>) -> Result<()> {
    let repo = repo.unwrap_or("PrismLauncher/PrismLauncher");
    match okruga_core::update::check_github(&launcher.http, repo, env!("CARGO_PKG_VERSION")).await?
    {
        Some(update) => {
            println!("Доступно обновление {}: {}", update.version, update.url);
            println!("  {}", update.title);
        }
        None => println!(
            "Обновлений нет (текущая версия {})",
            env!("CARGO_PKG_VERSION")
        ),
    }
    Ok(())
}

fn console_progress() -> Progress {
    let last_label = Arc::new(Mutex::new(String::new()));
    Progress::new(
        0,
        Arc::new(move |update: ProgressSnapshot| {
            let percent = if update.total > 0 {
                format!(
                    "{:>5.1}%",
                    (update.done as f64 / update.total as f64 * 100.0).min(100.0)
                )
            } else {
                String::new()
            };
            let label_changed = last_label
                .lock()
                .map(|mut label| {
                    if *label != update.label {
                        *label = update.label.clone();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if label_changed {
                println!();
                print!("{} ", update.label);
            }
            let megabytes = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
            print!(
                "\r{} {percent}  {:.0}/{:.0} МБ",
                if update.label.is_empty() {
                    "Загрузка".to_string()
                } else {
                    String::new()
                },
                megabytes(update.done),
                megabytes(update.total)
            );
            use std::io::Write;
            let _ = std::io::stdout().flush();
            if update.total > 0 && update.done >= update.total {
                println!();
            }
        }),
    )
}

#[allow(dead_code)]
async fn sleep_short() {
    tokio::time::sleep(Duration::from_millis(10)).await;
}
