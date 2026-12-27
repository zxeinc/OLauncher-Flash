//! Headless-интерфейс: диагностика, установка, JSON-сборки и запуск без UI.

use anyhow::{bail, Context, Result};
use okruga_core::build::BuildSource;
use okruga_core::catalog::VersionSpec;
use okruga_core::instance::Instance;
use okruga_core::java;
use okruga_core::manifest::LoaderKind;
use okruga_core::{Launcher, Progress, ProgressSnapshot};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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
    name: String,
    memory: Option<u32>,
    wait: bool,
    mc: Option<String>,
    loader: Option<LoaderKind>,
    optifine: Option<PathBuf>,
    mods: Option<String>,
    install: bool,
    launch: bool,
}

async fn run() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(
        args.first().map(String::as_str),
        Some("help" | "--help" | "-h")
    ) {
        println!(
            "OLauncher Flash {} — CLI
okruga-cli [--dir ПАПКА] КОМАНДА [ПАРАМЕТРЫ]
doctor | java | resolve ВЕРСИЯ | update [ВЛАДЕЛЕЦ/РЕПОЗИТОРИЙ]
install | launch | mods ЗАПРОС | profile ИМЯ [--mods МОД1,МОД2] [--optifine JAR]
build ФАЙЛ_ИЛИ_URL_ИЛИ_ДЕФИС [--install] [--launch]
install-profile ID | play-profile ID
Выбор игры: --mc ВЕРСИЯ [--loader vanilla|fabric|quilt|forge|neoforge]
Запуск: --name НИК --memory МБ --wait",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let options = parse_options(&mut args)?;
    let command = args.first().map(String::as_str).unwrap_or("doctor");
    let launcher = Launcher::new(options.dir.clone())?;

    match command {
        "doctor" => doctor(&launcher).await,
        "resolve" => resolve(&launcher, args.get(1).map(String::as_str)).await,
        "java" => show_java(&launcher).await,
        "install" => install(&launcher, &options).await.map(|_| ()),
        "launch" => launch(&launcher, &options).await,
        "mods" => search_mods(&launcher, args.get(1).map(String::as_str), &options).await,
        "profile" => create_profile(&launcher, args.get(1).map(String::as_str), &options).await,
        "build" => build(&launcher, args.get(1).map(String::as_str), &options).await,
        "play-profile" => play_profile(&launcher, args.get(1).map(String::as_str), &options).await,
        "install-profile" => install_profile(&launcher, args.get(1).map(String::as_str)).await,
        "update" => check_update(&launcher, args.get(1).map(String::as_str)).await,
        other => bail!(
            "неизвестная команда {other}; доступны: doctor, resolve, java, install, launch, \
             mods, profile, build, install-profile, play-profile, update"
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
            "--dir" => options.dir = Some(take_value(args, &mut index, "--dir")?.into()),
            "--name" => options.name = take_value(args, &mut index, "--name")?,
            "--memory" => {
                options.memory = Some(take_value(args, &mut index, "--memory")?.parse()?);
            }
            "--wait" => options.wait = true,
            "--mc" => options.mc = Some(take_value(args, &mut index, "--mc")?),
            "--loader" => {
                options.loader = parse_loader(&take_value(args, &mut index, "--loader")?)?
            }
            "--optifine" => {
                options.optifine = Some(take_value(args, &mut index, "--optifine")?.into())
            }
            "--mods" => options.mods = Some(take_value(args, &mut index, "--mods")?),
            "--install" => options.install = true,
            "--launch" => options.launch = true,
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

async fn doctor(launcher: &Launcher) -> Result<()> {
    println!("Корень:       {}", launcher.paths.root.display());
    println!("Игровые данные: {}", launcher.game_dir().display());
    println!("Java:         {}", launcher.java_dir().display());
    println!();
    let profiles = launcher.profiles();
    if profiles.is_empty() {
        println!("Профили: нет");
    } else {
        println!("Профили:");
        for instance in profiles {
            println!(
                "  - {} [{}] Minecraft {} · {} · модов {} · {}",
                instance.config.name,
                instance.config.slug,
                instance.config.minecraft,
                instance
                    .config
                    .loader
                    .as_ref()
                    .map(|loader| format!("{} {}", loader.kind.label(), loader.version))
                    .unwrap_or_else(|| "Vanilla".to_string()),
                instance.config.mods.len(),
                if instance.config.ready {
                    "готова"
                } else {
                    "не установлена"
                }
            );
        }
    }
    println!();
    let installs = java::discover(launcher.settings.java_path.as_deref(), &launcher.java_dir());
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

async fn resolve(launcher: &Launcher, id: Option<&str>) -> Result<()> {
    let id = id.context("укажите версию Minecraft")?;
    let version = launcher.meta.resolve(id).await?;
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

async fn show_java(launcher: &Launcher) -> Result<()> {
    for install in java::discover(launcher.settings.java_path.as_deref(), &launcher.java_dir()) {
        println!("  {} {}", install.major, install.exe.display());
    }
    Ok(())
}

fn spec_from_options(options: &Options) -> VersionSpec {
    VersionSpec::new(
        options.mc.clone().unwrap_or_else(|| "26.4".to_string()),
        options.loader,
    )
}

async fn install(
    launcher: &Launcher,
    options: &Options,
) -> Result<okruga_core::pipeline::Installed> {
    let spec = spec_from_options(options);
    let instance = launcher.instance_for_spec(&spec)?;
    let progress = console_progress();
    let installed = launcher.install_spec(&spec, instance, &progress).await?;
    print_installed(&installed);
    Ok(installed)
}

async fn launch(launcher: &Launcher, options: &Options) -> Result<()> {
    let installed = install(launcher, options).await?;
    let account = okruga_core::auth::Account::offline(&options.name);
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
    if options.wait {
        let status = process.child.wait().await?;
        println!("Minecraft завершился: {status}");
    }
    Ok(())
}

fn print_installed(installed: &okruga_core::pipeline::Installed) {
    println!();
    println!("Готово:");
    println!("  Java:      {}", installed.java.description());
    println!("  клиент:    {}", installed.client_jar.display());
    println!("  библиотек: {}", installed.libraries.len());
    println!("  инстанс:   {}", installed.instance.dir.display());
    println!("  версия:    {}", installed.version.id);
}

async fn search_mods(launcher: &Launcher, query: Option<&str>, options: &Options) -> Result<()> {
    let query = query.unwrap_or("sodium");
    let mc = options.mc.clone().unwrap_or_else(|| "26.4".to_string());
    let loader = options.loader;
    let hits = okruga_core::modrinth::search(&launcher.http, query, &mc, loader, 10).await?;
    println!(
        "{mc} · {} · найдено {}",
        options.loader.map_or("vanilla", LoaderKind::as_str),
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
    let mut spec = spec_from_options(options);
    let mut loader_version = None;
    let mut optifine = None;
    if let Some(path) = &options.optifine {
        let info = okruga_core::loader::optifine::inspect(path)?;
        if let Some(mc) = &options.mc {
            if mc != &info.minecraft {
                bail!(
                    "Установщик OptiFine для Minecraft {}, выбран {mc}",
                    info.minecraft
                );
            }
        }
        if !matches!(
            spec.loader,
            None | Some(LoaderKind::Forge | LoaderKind::OptiFine)
        ) {
            bail!("Для OptiFine нужен отдельный профиль или совместимый Forge");
        }
        let installer = okruga_core::loader::optifine::cache(&launcher.game_dir(), path)?;
        spec.minecraft = installer.minecraft.clone();
        if matches!(
            spec.loader,
            Some(LoaderKind::Forge) | Some(LoaderKind::NeoForge)
        ) {
            optifine = Some(installer.edition_release.clone());
        } else {
            spec.loader = Some(LoaderKind::OptiFine);
            loader_version = Some(installer.edition_release.clone());
        }
    }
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
            loader_version.as_deref(),
            optifine.as_deref(),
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
            .map(|loader| (loader.kind, &loader.version))
    );
    println!("  модов: {}", instance.config.mods.len());
    for profile_mod in &instance.config.mods {
        println!("    - {} ({})", profile_mod.name, profile_mod.version_id);
    }
    Ok(())
}

async fn build(launcher: &Launcher, input: Option<&str>, options: &Options) -> Result<()> {
    let input = input.context("укажите ссылку GitHub/URL, путь к JSON или - для stdin")?;
    let progress = console_progress();

    let (source, fetched) = if input == "-" {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
        let fetched = Launcher::parse_build_text(&text)?;
        (BuildSource::Pasted, fetched)
    } else if std::path::Path::new(input).is_file() {
        let source = BuildSource::local(input);
        let fetched = launcher.fetch_build(&source).await?;
        (source, fetched)
    } else {
        let source = BuildSource::from_input(input)?;
        let fetched = launcher.fetch_build(&source).await?;
        (source, fetched)
    };

    println!("Сборка: {}", fetched.spec.name);
    println!("Minecraft: {}", fetched.spec.minecraft);
    if let Some(path) = &fetched.path {
        println!("Файл: {path}");
    }
    if !fetched.alternatives.is_empty() {
        println!(
            "Другие JSON в репозитории: {}",
            fetched.alternatives.join(", ")
        );
    }
    let resolved = launcher.resolve_build(&fetched.spec).await?;
    for warning in &resolved.warnings {
        println!("предупреждение: {warning}");
    }
    println!(
        "Загрузчик: {}",
        resolved
            .loader
            .as_ref()
            .map(|loader| format!("{} {}", loader.kind.label(), loader.version))
            .unwrap_or_else(|| "Vanilla".to_string())
    );
    println!("Модов: {}", resolved.mods.len());
    for entry in &resolved.mods {
        if !entry.version_id.is_empty() {
            println!("  - {} ({})", entry.name, entry.version_id);
        } else if let Some(sha) = &entry.git_sha1 {
            println!("  - {} (git {})", entry.name, &sha[..sha.len().min(8)]);
        } else {
            println!("  - {}", entry.name);
        }
    }

    if options.install || options.launch {
        let (installed, _) = launcher
            .install_build(&source, &fetched.spec, &progress)
            .await?;
        print_installed(&installed);
        if options.launch {
            let account = okruga_core::auth::Account::offline(&options.name);
            let memory = options.memory.unwrap_or(launcher.settings.memory_mb());
            let mut process = launcher.launch(&installed, &account, memory).await?;
            println!("Minecraft запущен (PID {:?})", process.child.id());
            if options.wait {
                let status = process.child.wait().await?;
                println!("Minecraft завершился: {status}");
            }
        }
    }
    Ok(())
}

async fn install_profile(launcher: &Launcher, slug: Option<&str>) -> Result<()> {
    let slug = slug.unwrap_or("default");
    let instance = if slug == "default" || slug == "main" {
        Instance::main(&launcher.game_dir())?
    } else {
        Instance::open(Instance::path(&launcher.game_dir(), slug))?
    };
    let spec = VersionSpec::new(
        instance.config.minecraft.clone(),
        instance.config.loader.as_ref().map(|loader| loader.kind),
    );
    let progress = console_progress();
    let installed = launcher.install_spec(&spec, instance, &progress).await?;
    println!();
    print_installed(&installed);
    Ok(())
}

async fn play_profile(launcher: &Launcher, slug: Option<&str>, options: &Options) -> Result<()> {
    let slug = slug.unwrap_or("default");
    let instance = if slug == "default" || slug == "main" {
        Instance::main(&launcher.game_dir())?
    } else {
        Instance::open(Instance::path(&launcher.game_dir(), slug))?
    };
    let account = okruga_core::auth::Account::offline(&options.name);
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

fn parse_loader(value: &str) -> Result<Option<LoaderKind>> {
    if value.trim().eq_ignore_ascii_case("vanilla") {
        return Ok(None);
    }
    LoaderKind::parse(value)
        .map(Some)
        .with_context(|| format!("Неизвестный загрузчик: {value}"))
}

#[test]
fn reject_loader_typo_before_install() {
    assert!(parse_loader("fabirc").is_err());
    assert_eq!(parse_loader("Vanilla").unwrap(), None);
    assert_eq!(parse_loader("Fabric").unwrap(), Some(LoaderKind::Fabric));
}

fn truncate(value: &str, limit: usize) -> String {
    let mut chars: String = value.chars().take(limit).collect();
    if value.chars().count() > limit {
        chars.push('…');
    }
    chars
}

async fn check_update(launcher: &Launcher, repo: Option<&str>) -> Result<()> {
    let repo = repo
        .map(str::to_string)
        .or_else(|| launcher.settings.update_repo.clone())
        .context("укажите владелец/репозиторий")?;
    match okruga_core::update::check_github(&launcher.http, &repo, env!("CARGO_PKG_VERSION"))
        .await?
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
    let finished = Arc::new(Mutex::new(false));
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
                if let Ok(mut finished) = finished.lock() {
                    *finished = false;
                }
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
            let complete = update.total == 0 || update.done >= update.total;
            if complete {
                if let Ok(mut finished) = finished.lock() {
                    if !*finished {
                        println!();
                        *finished = true;
                    }
                }
            }
        }),
    )
}
