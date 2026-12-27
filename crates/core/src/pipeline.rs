//! Оркестрация: установка версий и JSON-сборок, создание профилей, запуск игры.

use crate::assets;
use crate::auth::Account;
use crate::build::{self, BuildSource, BuildSpec, ResolvedBuild};
use crate::catalog::VersionSpec;
use crate::hashes::{git_blob_sha1, hash_file, now_secs, safe_name, sha256_hex, HashKind};
use crate::http::{FileSpec, Hash};
use crate::instance::{
    AppliedOverride, Instance, InstanceConfig, InstanceKind, ModRecord, ModState, ProfileMod,
};
use crate::java::{self, JavaInstall};
use crate::launch::{self, GameProcess, LaunchRequest};
use crate::libraries::{self, LibraryFile};
use crate::manifest::LoaderKind;
use crate::meta::{Env, Version};
use crate::paths::Paths;
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::Launcher;

/// Сколько модов качать одновременно. Небольшой лимит не перегружает CDN.
const MOD_DOWNLOAD_CONCURRENCY: usize = 6;

/// Служебные файлы инстанса, которые нельзя перезаписывать из overrides.
fn is_reserved_override(relative: &Path) -> bool {
    relative == Path::new("instance.json")
        || relative == Path::new("mods/.okruga-state.json")
        || relative == Path::new(".okruga-state.json")
}

/// Имя файла мода не должно содержать каталогов и должно быть `.jar`.
fn valid_mod_filename(value: &str) -> bool {
    let path = Path::new(value);
    path.file_name().and_then(|name| name.to_str()) == Some(value)
        && value.to_ascii_lowercase().ends_with(".jar")
}

/// Совпадает ли файл с git blob SHA-1 из GitHub tree API.
fn is_git_blob(path: &Path, expected: &str) -> bool {
    git_blob_sha1(path)
        .map(|actual| actual.eq_ignore_ascii_case(expected))
        .unwrap_or(false)
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub version: Version,
    pub java: JavaInstall,
    pub instance: Instance,
    pub libraries: Vec<LibraryFile>,
    pub client_jar: PathBuf,
    pub logging_file: Option<PathBuf>,
}

struct BaseInstall {
    java: JavaInstall,
    libraries: Vec<LibraryFile>,
    client_jar: PathBuf,
    logging_file: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct ResolvedSpec {
    pub version: Version,
    pub loader: Option<crate::manifest::PackLoader>,
}

impl Launcher {
    /// Разрешает выбранную пользователем версию и загрузчик.
    pub async fn resolve_spec(
        &self,
        spec: &VersionSpec,
        preferred_loader_version: Option<&str>,
    ) -> Result<ResolvedSpec> {
        self.resolve_spec_with_progress(spec, preferred_loader_version, &Progress::silent())
            .await
    }

    pub async fn resolve_spec_with_progress(
        &self,
        spec: &VersionSpec,
        preferred_loader_version: Option<&str>,
        progress: &Progress,
    ) -> Result<ResolvedSpec> {
        match spec.loader {
            None => Ok(ResolvedSpec {
                version: self.meta.resolve(&spec.minecraft).await?,
                loader: None,
            }),
            Some(kind) => {
                let version = match preferred_loader_version.filter(|v| !v.is_empty()) {
                    Some(version) => version.to_string(),
                    None => crate::loader::latest(&self.http, kind, &spec.minecraft).await?,
                };
                let loader = crate::manifest::PackLoader { kind, version };
                let resolved = if matches!(
                    kind,
                    crate::manifest::LoaderKind::Fabric | crate::manifest::LoaderKind::Quilt
                ) {
                    crate::loader::resolve(&self.http, &self.meta, &spec.minecraft, &loader).await?
                } else {
                    let vanilla = self.meta.resolve(&spec.minecraft).await?;
                    let java = java::ensure(
                        &self.http,
                        &vanilla,
                        self.settings.java_path.as_deref(),
                        &self.java_dir(),
                        &self.paths.cache_dir(),
                        progress,
                    )
                    .await?;
                    progress.begin(0, format!("Установка {}", kind.label()));
                    if kind == crate::manifest::LoaderKind::OptiFine {
                        crate::loader::optifine::resolve(
                            &self.http,
                            &self.meta,
                            &spec.minecraft,
                            &loader.version,
                            &java.exe,
                            &self.game_dir(),
                            progress,
                        )
                        .await?
                    } else {
                        crate::loader::forge::resolve(
                            &self.http,
                            &self.meta,
                            &spec.minecraft,
                            &loader,
                            &java.exe,
                            &self.game_dir(),
                            progress,
                        )
                        .await?
                    }
                };
                Ok(ResolvedSpec {
                    version: resolved,
                    loader: Some(loader),
                })
            }
        }
    }

    /// Устанавливает конкретную версию в инстанс и записывает его метаданные.
    /// Проверяет, что на диске хватает места хотя бы на временные файлы.
    fn ensure_disk_space(&self) -> Result<()> {
        const MIN_FREE: u64 = 128 * 1024 * 1024;
        if let Some(free) = crate::files::available_space(&self.game_dir()) {
            if free < MIN_FREE {
                bail!(
                    "недостаточно свободного места: свободно {} МБ, нужно хотя бы {} МБ",
                    free / 1_048_576,
                    MIN_FREE / 1_048_576
                );
            }
        }
        Ok(())
    }

    /// Скачивает только моды профиля, без переустановки базы.
    pub async fn install_mods(&self, instance: &Instance, progress: &Progress) -> Result<()> {
        self.install_mod_list(&instance.config.mods, instance, progress)
            .await
    }

    pub async fn install_spec(
        &self,
        spec: &VersionSpec,
        mut instance: Instance,
        progress: &Progress,
    ) -> Result<Installed> {
        self.ensure_disk_space()?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        let preferred = instance
            .config
            .loader
            .as_ref()
            .filter(|loader| Some(loader.kind) == spec.loader)
            .map(|loader| loader.version.clone());
        progress.begin(0, "Метаданные Minecraft");
        let resolved = self
            .resolve_spec_with_progress(spec, preferred.as_deref(), progress)
            .await?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        let base = self
            .install_base(&resolved.version, &spec.minecraft, false, progress)
            .await?;
        self.ensure_instance_dirs(&instance)?;
        instance.config.minecraft = spec.minecraft.clone();
        instance.config.loader = resolved.loader.clone();
        // База уже есть, но моды могут быть недокачаны; final ready=true ниже.
        instance.config.ready = false;
        if instance.config.name.is_empty() {
            instance.config.name = spec.label();
        }
        // Фиксируем базовую установку до модов: если мод не скачался, версия
        // всё равно видна и «Играть» повторит установку модов.
        instance.save()?;
        self.install_mod_list(&instance.config.mods, &instance, progress)
            .await?;

        if let (Some(edition), Some(loader)) =
            (instance.config.optifine.clone(), resolved.loader.as_ref())
        {
            if loader.kind == LoaderKind::Forge {
                if progress.is_cancelled() {
                    bail!("Операция отменена");
                }
                progress.begin(0, "OptiFine для Forge");
                let game = self.game_dir();
                let target = instance.clone();
                tokio::task::spawn_blocking(move || {
                    crate::loader::optifine::install_forge_mod(&target, &game, &edition)
                })
                .await
                .context("OptiFine для Forge")??;
                if progress.is_cancelled() {
                    bail!("Операция отменена");
                }
            }
        }

        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        instance.config.loader = resolved.loader;
        instance.config.ready = true;
        instance.save()?;

        Ok(Installed {
            version: resolved.version,
            java: base.java,
            instance,
            libraries: base.libraries,
            client_jar: base.client_jar,
            logging_file: base.logging_file,
        })
    }

    /// Ставит JSON-сборку и возвращает разрешённый список модов.
    pub async fn install_build(
        &self,
        source: &BuildSource,
        spec: &BuildSpec,
        progress: &Progress,
    ) -> Result<(Installed, ResolvedBuild)> {
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        let resolved = self.resolve_build(spec).await?;
        self.ensure_disk_space()?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        progress.begin(0, "Установка сборки");
        let mut instance = Instance::ensure_build(
            &self.game_dir(),
            &spec.name,
            &source.label(),
            &spec.minecraft,
            resolved.loader.clone(),
            source.clone(),
            &spec.identity,
            resolved.mods.clone(),
        )?;
        let base = self
            .install_base(&resolved.version, &spec.minecraft, false, progress)
            .await?;
        self.ensure_instance_dirs(&instance)?;
        instance.config.minecraft = spec.minecraft.clone();
        instance.config.loader = resolved.loader.clone();
        instance.config.source = Some(source.clone());
        instance.config.build_identity = Some(spec.identity.clone());
        instance.config.mods = resolved.mods.clone();
        // Моды ещё не установлены; ready=true только после успешной установки.
        instance.config.ready = false;
        // Базовая установка видна сразу; моды можно докачать повтором.
        instance.save()?;
        self.install_mod_list(&resolved.mods, &instance, progress)
            .await?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        self.apply_overrides(&mut instance, &spec.overrides)?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        instance.config.ready = true;
        instance.save()?;
        Ok((
            Installed {
                version: resolved.version.clone(),
                java: base.java,
                instance,
                libraries: base.libraries,
                client_jar: base.client_jar,
                logging_file: base.logging_file,
            },
            resolved,
        ))
    }

    fn apply_overrides(
        &self,
        instance: &mut Instance,
        files: &[build::OverrideFile],
    ) -> Result<()> {
        let mut applied = Vec::with_capacity(files.len());
        for file in files {
            let relative = Path::new(&file.path);
            if relative.is_absolute()
                || relative.components().any(|component| {
                    matches!(
                        component,
                        std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_)
                    )
                })
                || is_reserved_override(relative)
            {
                continue;
            }
            let destination = instance.dir.join(relative);
            if let Some(parent) = destination.parent() {
                Paths::ensure(parent)?;
            }
            std::fs::write(&destination, &file.bytes)
                .with_context(|| format!("не удалось записать {}", destination.display()))?;
            applied.push(AppliedOverride {
                path: file.path.clone(),
                sha256: sha256_hex(&file.bytes),
            });
        }

        let current: HashSet<&str> = applied.iter().map(|entry| entry.path.as_str()).collect();
        for old in &instance.config.applied_overrides {
            if current.contains(old.path.as_str()) {
                continue;
            }
            let relative = Path::new(&old.path);
            if relative.is_absolute()
                || relative.components().any(|component| {
                    matches!(
                        component,
                        std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_)
                    )
                })
                || is_reserved_override(relative)
            {
                continue;
            }
            let destination = instance.dir.join(relative);
            let unchanged = std::fs::read(&destination)
                .ok()
                .map(|bytes| sha256_hex(&bytes).eq_ignore_ascii_case(&old.sha256))
                .unwrap_or(false);
            if unchanged {
                let _ = std::fs::remove_file(&destination);
            }
        }
        instance.config.applied_overrides = applied;
        Ok(())
    }

    fn ensure_instance_dirs(&self, instance: &Instance) -> Result<()> {
        for name in [
            "mods",
            "saves",
            "screenshots",
            "resourcepacks",
            "shaderpacks",
            "config",
            "crash-reports",
            "logs",
            "natives",
        ] {
            Paths::ensure(&instance.dir.join(name))?;
        }
        Ok(())
    }

    // A failed first installation must retain the requested loader.
    // Empty version means resolve it when the installation resumes.
    fn pending_loader(spec: &VersionSpec) -> Option<crate::manifest::PackLoader> {
        spec.loader.map(|kind| crate::manifest::PackLoader {
            kind,
            version: String::new(),
        })
    }

    /// Создаёт (или открывает) быстрый инстанс для версии с главной страницы.
    pub fn quick_instance(&self, spec: &VersionSpec) -> Result<Instance> {
        let path = Instance::path(&self.game_dir(), &spec.slug());
        if path.join("instance.json").is_file() {
            return Instance::open(path);
        }
        Instance::create(
            path,
            InstanceConfig {
                slug: spec.slug(),
                name: spec.label(),
                loader: Self::pending_loader(spec),
                kind: InstanceKind::Quick,
                minecraft: spec.minecraft.clone(),
                created_at: now_secs(),
                ..Default::default()
            },
        )
    }

    /// Выбирает основной профиль, если он совпадает с версией, иначе быстрый.
    pub fn instance_for_spec(&self, spec: &VersionSpec) -> Result<Instance> {
        let game = self.game_dir();
        if Instance::has_main(&game) {
            let main = Instance::main(&game)?;
            let same_loader = main
                .config
                .loader
                .as_ref()
                .map(|loader| Some(loader.kind))
                .unwrap_or(None)
                == spec.loader;
            if main.config.minecraft == spec.minecraft && same_loader {
                return Ok(main);
            }
        } else {
            let main = Instance::ensure_main(
                &game,
                &spec.minecraft,
                Self::pending_loader(spec),
                "Основной профиль",
            )?;
            return Ok(main);
        }
        self.quick_instance(spec)
    }

    pub fn quick_ready(&self, spec: &VersionSpec) -> bool {
        Instance::open(Instance::path(&self.game_dir(), &spec.slug()))
            .map(|instance| instance.config.ready)
            .unwrap_or(false)
    }

    /// Основной, личные и сборки (быстрые версии сюда не входят).
    pub fn profiles(&self) -> Vec<Instance> {
        Instance::list(&self.game_dir())
            .into_iter()
            .filter(|instance| instance.config.kind != InstanceKind::Quick)
            .collect()
    }

    pub fn quick_instances(&self) -> Vec<Instance> {
        Instance::list(&self.game_dir())
            .into_iter()
            .filter(|instance| instance.config.kind == InstanceKind::Quick)
            .collect()
    }

    /// Создаёт личный профиль. Моды задаются slug'ами Modrinth.
    /// `optifine` — edition/release для Forge-профиля (OptiFine как мод).
    pub async fn create_profile(
        &self,
        name: &str,
        spec: &VersionSpec,
        loader_version: Option<&str>,
        optifine: Option<&str>,
        mod_slugs: &[String],
        progress: &Progress,
    ) -> Result<Instance> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 32 {
            bail!("имя профиля: 1–32 символа");
        }
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        if let Some(edition) = optifine {
            if spec.loader != Some(LoaderKind::Forge) {
                bail!(
                    "OptiFine как Forge-мод поддерживается только с Forge: \
                     NeoForge ломает OptiFineTransformationService (union path)"
                );
            }
            let installer =
                crate::loader::optifine::find_cached(&self.game_dir(), &spec.minecraft, edition)?;
            crate::loader::optifine::ensure_matches(&installer, &spec.minecraft)?;
            crate::loader::optifine::validate_forge_mod(&installer)?;
        }
        progress.begin(0, "Загрузчик и моды");
        let resolved = self.resolve_spec(spec, loader_version).await?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        let mut mods = Vec::new();
        let mut seen = HashSet::new();
        let mut seen_projects = HashSet::new();
        for slug in mod_slugs {
            if progress.is_cancelled() {
                bail!("Операция отменена");
            }
            let slug = slug.trim();
            if slug.is_empty() || !seen.insert(slug.to_lowercase()) {
                continue;
            }
            let selected =
                crate::modrinth::resolve_slug(&self.http, slug, &spec.minecraft, spec.loader)
                    .await?;
            let group = crate::modrinth::resolve_with_dependencies(
                &self.http,
                &selected.version_id,
                &spec.minecraft,
                spec.loader,
            )
            .await?;
            for profile_mod in group {
                if seen_projects.insert(profile_mod.project.to_lowercase()) {
                    mods.push(profile_mod);
                }
            }
        }
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }

        let mut slug = crate::instance::personal_slug(name)?;
        let mut counter = 2;
        while Instance::path(&self.game_dir(), &slug).exists() {
            slug = format!("{}-{counter}", crate::instance::personal_slug(name)?);
            counter += 1;
        }

        Instance::create(
            Instance::path(&self.game_dir(), &slug),
            InstanceConfig {
                slug,
                name: name.to_string(),
                kind: InstanceKind::Personal,
                minecraft: spec.minecraft.clone(),
                loader: resolved.loader,
                ready: false,
                mods,
                optifine: optifine.map(str::to_string),
                created_at: now_secs(),
                ..Default::default()
            },
        )
    }

    /// Сохраняет изменения профиля.
    pub fn save_instance(&self, instance: &Instance) -> Result<()> {
        instance.save()
    }

    pub fn remove_instance(&self, instance: &Instance) -> Result<()> {
        if instance.config.kind == InstanceKind::Main {
            bail!("основную папку игры нельзя удалить из лаунчера");
        }
        std::fs::remove_dir_all(&instance.dir)
            .with_context(|| format!("не удалось удалить {}", instance.dir.display()))
    }

    /// Запускает профиль, при необходимости сначала устанавливая его.
    ///
    /// GitHub/URL/локальные сборки при каждом запуске проверяются на изменения:
    /// если репозиторий или JSON изменился, моды перекачиваются (по git SHA-1,
    /// SHA-512 или размеру). Без сети уже установленная сборка запускается.
    pub async fn play_instance(
        &self,
        instance: &Instance,
        account: &Account,
        memory_mb: u32,
        progress: &Progress,
    ) -> Result<GameProcess> {
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        let version_spec = VersionSpec::new(
            instance.config.minecraft.clone(),
            instance.config.loader.as_ref().map(|loader| loader.kind),
        );
        let tracked_build = instance.config.source.as_ref().filter(|source| {
            matches!(
                source,
                BuildSource::Github { .. } | BuildSource::Url { .. } | BuildSource::Local { .. }
            )
        });
        let installed = if let Some(source) = tracked_build {
            progress.begin(0, "Проверка обновлений сборки");
            // Готовая сборка не должна ждать недоступную сеть минутами:
            // при таймауте просто запускаем установленную версию. Отмена
            // прерывает проверку сразу, не дожидаясь таймаута.
            let fetch = async {
                if instance.config.ready {
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        self.fetch_build(source),
                    )
                    .await
                    {
                        Ok(result) => result,
                        Err(_) => Err(anyhow::anyhow!("проверка обновлений сборки превысила 10 с")),
                    }
                } else {
                    self.fetch_build(source).await
                }
            };
            let fetched = tokio::select! {
                biased;
                _ = progress.cancelled() => Err(anyhow::anyhow!("Операция отменена")),
                result = fetch => result,
            };
            if progress.is_cancelled() {
                bail!("Операция отменена");
            }
            match fetched {
                Ok(fetched) => {
                    let changed = instance.config.build_identity.as_deref()
                        != Some(fetched.spec.identity.as_str());
                    if changed || !instance.config.ready {
                        match self.install_build(source, &fetched.spec, progress).await {
                            Ok((installed, _)) => installed,
                            Err(error) if instance.config.ready => {
                                log::warn!(
                                    "не удалось обновить сборку {}: {error:#}; запускаю установленную",
                                    instance.config.name
                                );
                                self.install_spec(&version_spec, instance.clone(), progress)
                                    .await?
                            }
                            Err(error) => return Err(error),
                        }
                    } else {
                        self.install_spec(&version_spec, instance.clone(), progress)
                            .await?
                    }
                }
                Err(error) if instance.config.ready => {
                    log::warn!(
                        "не удалось проверить обновления сборки {}: {error:#}; запускаю установленную",
                        instance.config.name
                    );
                    self.install_spec(&version_spec, instance.clone(), progress)
                        .await?
                }
                Err(error) => {
                    return Err(error).context("не удалось проверить обновления сборки");
                }
            }
        } else {
            self.install_spec(&version_spec, instance.clone(), progress)
                .await?
        };
        self.launch(&installed, account, memory_mb).await
    }

    async fn install_base(
        &self,
        version: &Version,
        client_id: &str,
        skip_assets: bool,
        progress: &Progress,
    ) -> Result<BaseInstall> {
        let game_dir = self.game_dir();
        build::ensure_standard_dirs(&game_dir)?;

        progress.begin(0, "Java");
        let java_install = java::ensure(
            &self.http,
            version,
            self.settings.java_path.as_deref(),
            &self.java_dir(),
            &self.paths.cache_dir(),
            progress,
        )
        .await?;

        let client_jar = self
            .ensure_client(version, client_id, &game_dir, progress)
            .await?;
        let libraries_dir = game_dir.join("libraries");
        let libraries = libraries::resolve(version, &Env::current(), &libraries_dir);
        progress.begin(0, "Библиотеки");
        libraries::download(&self.http, &libraries, progress).await?;

        let logging_file = self.ensure_logging(version, &game_dir, progress).await?;

        if !skip_assets {
            progress.begin(0, "Ресурсы Minecraft");
            assets::ensure(&self.http, version, &game_dir.join("assets"), progress).await?;
        }

        Ok(BaseInstall {
            java: java_install,
            libraries,
            client_jar,
            logging_file,
        })
    }

    async fn ensure_client(
        &self,
        version: &Version,
        client_id: &str,
        game_dir: &Path,
        progress: &Progress,
    ) -> Result<PathBuf> {
        let client = version
            .downloads
            .client
            .as_ref()
            .context("в метаданных нет клиента Minecraft")?;
        if client.url.is_empty() {
            bail!("в метаданных пустая ссылка на клиент Minecraft");
        }
        let name = safe_name(client_id);
        let directory = game_dir.join("versions").join(&name);
        Paths::ensure(&directory)?;
        // JSON рядом с jar: без него папка выглядит как «просто джар».
        build::write_version_json(game_dir, version, &version.id)?;
        if version.id != client_id {
            if let Ok(vanilla) = self.meta.resolve(client_id).await {
                build::write_version_json(game_dir, &vanilla, client_id)?;
            }
        }
        let destination = directory.join(format!("{name}.jar"));
        progress.begin(client.size.unwrap_or(0), "Клиент Minecraft");
        let spec = FileSpec::new(client.url.clone())
            .size(client.size)
            .hash(Hash::maybe(HashKind::Sha1, client.sha1.clone()));
        self.http.download(&spec, &destination, progress).await?;
        Ok(destination)
    }

    async fn ensure_logging(
        &self,
        version: &Version,
        game_dir: &Path,
        _progress: &Progress,
    ) -> Result<Option<PathBuf>> {
        if version.logging.is_none() {
            return Ok(None);
        }
        let directory = game_dir.join("assets").join("log_configs");
        Paths::ensure(&directory)?;
        let destination = directory.join("okruga-log4j2.xml");
        let config = r#"<?xml version="1.0" encoding="UTF-8"?>
<Configuration status="WARN">
  <Appenders>
    <Console name="OkrugaConsole" target="SYSTEM_OUT">
      <PatternLayout pattern="[%d{HH:mm:ss}] [%t/%level] %msg%n"/>
    </Console>
    <File name="OkrugaFile" fileName="logs/latest.log" append="false">
      <PatternLayout pattern="[%d{HH:mm:ss}] [%t/%level] %msg%n"/>
    </File>
  </Appenders>
  <Loggers>
    <Root level="info">
      <AppenderRef ref="OkrugaConsole"/>
      <AppenderRef ref="OkrugaFile"/>
    </Root>
  </Loggers>
</Configuration>
"#;
        if std::fs::read_to_string(&destination).ok().as_deref() != Some(config) {
            std::fs::write(&destination, config)
                .with_context(|| format!("не удалось записать {}", destination.display()))?;
        }
        Ok(Some(destination))
    }

    async fn install_mod_list(
        &self,
        entries: &[ProfileMod],
        instance: &Instance,
        progress: &Progress,
    ) -> Result<()> {
        #[derive(Clone)]
        enum Source {
            Modrinth(crate::modrinth::File),
            Direct {
                url: String,
                size: u64,
                sha512: Option<String>,
                git_sha1: Option<String>,
            },
        }

        let mods_dir = instance.mods_dir();
        Paths::ensure(&mods_dir)?;
        if progress.is_cancelled() {
            bail!("Операция отменена");
        }
        let state_path = mods_dir.join(".okruga-state.json");
        let old_state = ModState::load(&state_path);

        progress.begin(0, "Проверка модов");
        let mut resolved: Vec<(ProfileMod, String, Source)> = Vec::new();
        for entry in entries {
            if progress.is_cancelled() {
                bail!("Операция отменена");
            }
            progress.set_label(format!("Мод: {}", entry.name));
            if let Some(url) = &entry.url {
                let filename = if !entry.filename.is_empty() {
                    entry.filename.clone()
                } else {
                    url.rsplit('/')
                        .next()
                        .map(|value| value.split('?').next().unwrap_or(value).to_string())
                        .filter(|value| !value.is_empty())
                        .unwrap_or_else(|| format!("{}.jar", entry.name))
                };
                if !valid_mod_filename(&filename) {
                    bail!("некорректное имя файла мода: {filename}");
                }
                resolved.push((
                    entry.clone(),
                    filename,
                    Source::Direct {
                        url: url.clone(),
                        size: entry.size.unwrap_or(0),
                        sha512: entry.sha512.clone(),
                        git_sha1: entry.git_sha1.clone(),
                    },
                ));
                continue;
            }
            let remote = crate::modrinth::fetch(&self.http, &entry.version_id)
                .await
                .with_context(|| format!("мод «{}»", entry.name))?;
            let file = remote
                .primary_file()
                .cloned()
                .with_context(|| format!("у мода «{}» нет файлов", entry.name))?;
            let filename = Path::new(&file.filename)
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .with_context(|| format!("некорректное имя файла мода «{}»", entry.name))?;
            resolved.push((entry.clone(), filename, Source::Modrinth(file)));
        }

        let total: u64 = resolved
            .iter()
            .map(|(_, _, source)| match source {
                Source::Modrinth(file) => file.size,
                Source::Direct { size, .. } => *size,
            })
            .sum();
        let mut filenames = HashSet::new();
        for (_, filename, _) in &resolved {
            if !filenames.insert(filename.to_ascii_lowercase()) {
                bail!("два мода претендуют на файл {filename}");
            }
        }
        progress.begin(total, "Моды");
        let mut new_state = ModState {
            revision: 0,
            files: HashMap::new(),
        };

        struct Pending {
            entry: ProfileMod,
            filename: String,
            destination: PathBuf,
            backup: PathBuf,
            disabled: PathBuf,
        }

        let mut pending: Vec<Pending> = Vec::new();
        let mut tasks: Vec<(FileSpec, PathBuf)> = Vec::new();
        for (entry, filename, source) in resolved {
            let destination = mods_dir.join(&filename);
            let disabled = mods_dir.join(format!("{filename}.disabled"));
            if !entry.enabled {
                let _ = std::fs::remove_file(destination.with_extension("old"));
                if destination.is_file() {
                    let _ = std::fs::remove_file(&disabled);
                    std::fs::rename(&destination, &disabled)
                        .with_context(|| format!("не удалось отключить {filename}"))?;
                }
                new_state.files.insert(
                    filename.clone(),
                    ModRecord {
                        version_id: entry.version_id.clone(),
                        name: entry.name.clone(),
                    },
                );
                continue;
            }
            let (url, size, expected, git_sha1) = match &source {
                Source::Modrinth(file) => (
                    file.url.clone(),
                    Some(file.size),
                    file.hashes.get("sha512").cloned(),
                    None,
                ),
                Source::Direct {
                    url,
                    size,
                    sha512,
                    git_sha1,
                } => (
                    url.clone(),
                    if *size > 0 { Some(*size) } else { None },
                    sha512.clone(),
                    git_sha1.clone(),
                ),
            };
            let sha_matches = expected
                .as_deref()
                .map(|expected| {
                    hash_file(&destination, HashKind::Sha512)
                        .map(|actual| actual.eq_ignore_ascii_case(expected))
                        .unwrap_or(false)
                })
                .unwrap_or(true);
            let git_matches = git_sha1
                .as_deref()
                .map(|expected| is_git_blob(&destination, expected))
                .unwrap_or(true);
            let matches = destination.is_file() && sha_matches && git_matches;
            if matches {
                progress.add(size.unwrap_or(0));
                new_state.files.insert(
                    filename.clone(),
                    ModRecord {
                        version_id: entry.version_id.clone(),
                        name: entry.name.clone(),
                    },
                );
                let _ = std::fs::remove_file(&disabled);
                let _ = std::fs::remove_file(destination.with_extension("old"));
                continue;
            }

            let backup = destination.with_extension("old");
            if destination.exists() {
                let _ = std::fs::remove_file(&backup);
                std::fs::rename(&destination, &backup)
                    .with_context(|| format!("не удалось заменить старый файл {filename}"))?;
            }
            let spec = FileSpec::new(url)
                .size(size)
                .hash(Hash::maybe(HashKind::Sha512, expected.clone()));
            pending.push(Pending {
                entry,
                filename,
                destination: destination.clone(),
                backup,
                disabled,
            });
            tasks.push((spec, destination));
        }

        if !tasks.is_empty() {
            // Моды независимы: качаем пакетно, но с разумным лимитом.
            let mut failure = self
                .http
                .download_many(tasks, MOD_DOWNLOAD_CONCURRENCY, progress)
                .await
                .err();
            if failure.is_none() {
                // GitHub-моды проверяем по git blob SHA-1: его нет в FileSpec,
                // потому что SHA-1 считается от `blob <size>\0` + содержимого.
                for item in &pending {
                    if let Some(expected) = &item.entry.git_sha1 {
                        if !is_git_blob(&item.destination, expected) {
                            let _ = std::fs::remove_file(&item.destination);
                            failure =
                                Some(anyhow::anyhow!("git SHA-1 не совпал для {}", item.filename));
                            break;
                        }
                    }
                }
            }
            if let Some(error) = failure {
                let mut failed = Vec::new();
                for item in &pending {
                    let git_ok = item
                        .entry
                        .git_sha1
                        .as_deref()
                        .map(|expected| is_git_blob(&item.destination, expected))
                        .unwrap_or(true);
                    if item.destination.is_file() && git_ok {
                        // Успел скачаться до общей ошибки/отмены.
                        let _ = std::fs::remove_file(&item.backup);
                        let _ = std::fs::remove_file(&item.disabled);
                        new_state.files.insert(
                            item.filename.clone(),
                            ModRecord {
                                version_id: item.entry.version_id.clone(),
                                name: item.entry.name.clone(),
                            },
                        );
                    } else {
                        if item.destination.is_file() {
                            let _ = std::fs::remove_file(&item.destination);
                        }
                        failed.push(item.entry.name.clone());
                        if item.backup.exists() {
                            let _ = std::fs::rename(&item.backup, &item.destination);
                        }
                    }
                }
                let mut recovery = new_state.clone();
                for (filename, record) in &old_state.files {
                    recovery
                        .files
                        .entry(filename.clone())
                        .or_insert_with(|| record.clone());
                }
                let _ = recovery.save(&state_path);
                let detail = if failed.is_empty() {
                    String::new()
                } else {
                    format!(
                        ": {}",
                        failed
                            .iter()
                            .take(5)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                return Err(error).with_context(|| format!("не удалось скачать моды{detail}"));
            }
            for item in &pending {
                let _ = std::fs::remove_file(&item.backup);
                let _ = std::fs::remove_file(&item.disabled);
                new_state.files.insert(
                    item.filename.clone(),
                    ModRecord {
                        version_id: item.entry.version_id.clone(),
                        name: item.entry.name.clone(),
                    },
                );
            }
        }
        progress.finish();

        for filename in old_state.files.keys() {
            if !new_state.files.contains_key(filename) {
                let path = mods_dir.join(filename);
                if path.is_file() {
                    let _ = std::fs::remove_file(path);
                }
                let disabled = mods_dir.join(format!("{filename}.disabled"));
                if disabled.is_file() {
                    let _ = std::fs::remove_file(disabled);
                }
            }
        }
        new_state.save(&state_path)?;
        Ok(())
    }

    /// Собирает аргументы и запускает игру. Ждёт только старта процесса.
    pub async fn launch(
        &self,
        installed: &Installed,
        account: &Account,
        memory_mb: u32,
    ) -> Result<GameProcess> {
        let game_dir = self.game_dir();
        let instance = &installed.instance;
        Paths::ensure(&instance.logs_dir())?;
        let natives_dir = instance.natives_dir(&installed.version.id);

        let request = LaunchRequest {
            java: installed.java.exe.clone(),
            game_dir: instance.dir.clone(),
            assets_dir: game_dir.join("assets"),
            libraries_dir: game_dir.join("libraries"),
            natives_dir,
            client_jar: installed.client_jar.clone(),
            version: installed.version.clone(),
            version_name: if instance.config.name.is_empty() {
                installed.version.id.clone()
            } else {
                instance.config.name.clone()
            },
            memory_mb: memory_mb.clamp(512, 65536),
            width: self.settings.game_width.max(854),
            height: self.settings.game_height.max(480),
            extra_jvm: Vec::new(),
            extra_game: Vec::new(),
            demo: false,
            account: account.launch(),
        };

        let libraries = installed.libraries.clone();
        let logging_file = installed.logging_file.clone();
        let prepared = tokio::task::spawn_blocking(move || {
            launch::prepare(&request, &libraries, logging_file.as_deref())
        })
        .await
        .context("подготовка запуска прервана")??;

        let mut instance = installed.instance.clone();
        let process = launch::spawn(&prepared, &instance.launcher_log_file())?;
        // Запоминаем последний успешно запущенный профиль для экрана запуска.
        instance.touch_played();
        Ok(process)
    }

    /// Проверяет, что сборка установлена и готова.
    pub fn build_ready(&self, instance: &Instance) -> bool {
        instance.config.ready && instance.mods_dir().is_dir()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_spec_uses_main_profile() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-main-pipeline-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let launcher = Launcher::new(Some(dir.clone())).unwrap();
        let spec = VersionSpec::new("1.21.1", None);
        let instance = launcher.instance_for_spec(&spec).unwrap();
        assert_eq!(instance.dir, launcher.game_dir());
        assert_eq!(instance.config.kind, InstanceKind::Main);
        assert!(launcher.game_dir().join("instance.json").is_file());
        let fabric = VersionSpec::new("26.4", Some(crate::manifest::LoaderKind::Fabric));
        let quick = launcher.instance_for_spec(&fabric).unwrap();
        let reopened = Instance::open(quick.dir).unwrap();
        assert_eq!(
            reopened.config.loader.unwrap().kind,
            crate::manifest::LoaderKind::Fabric
        );
        assert!(!reopened.config.ready);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn rejects_optifine_for_neoforge() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-neoforge-optifine-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let launcher = Launcher::new(Some(dir.clone())).unwrap();
        let spec = VersionSpec::new("1.21.1", Some(LoaderKind::NeoForge));
        let error = launcher
            .create_profile(
                "NeoOpti",
                &spec,
                None,
                Some("HD_U_J1"),
                &[],
                &Progress::silent(),
            )
            .await
            .unwrap_err();
        let text = format!("{error:#}");
        assert!(text.contains("только с Forge"), "{text}");
        assert!(text.contains("NeoForge"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn canceled_install_leaves_profile_untouched() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-cancel-profile-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let launcher = Launcher::new(Some(dir.clone())).unwrap();
        let spec = VersionSpec::new("1.21.1", Some(LoaderKind::Forge));
        let instance = launcher.quick_instance(&spec).unwrap();
        let instance_file = instance.dir.join("instance.json");
        let before = std::fs::read(&instance_file).unwrap();
        let progress = Progress::silent();
        progress.begin(0, "install");
        progress.cancel();
        let error = launcher
            .install_spec(&spec, instance, &progress)
            .await
            .unwrap_err();
        assert!(format!("{error:#}").contains("отменена"), "{error:#}");
        assert_eq!(std::fs::read(&instance_file).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[tokio::test]
async fn installs_direct_mod_into_instance() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let body = b"fake mod jar payload".to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let payload = body.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 2048];
        let _ = stream.read(&mut buffer).unwrap();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
        stream.write_all(&payload).unwrap();
    });

    let root = std::env::temp_dir().join(format!(
        "okruga-mods-pipeline-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("direct-mods");
    let config = InstanceConfig {
        slug: "direct-mods".to_string(),
        name: "Direct mods".to_string(),
        kind: InstanceKind::Personal,
        minecraft: "1.21.1".to_string(),
        mods: vec![ProfileMod {
            project: "local".to_string(),
            version_id: "direct".to_string(),
            name: "Local mod".to_string(),
            filename: "local-mod.jar".to_string(),
            enabled: true,
            url: Some(format!("http://{address}/local-mod.jar")),
            sha512: None,
            size: Some(body.len() as u64),
            git_sha1: None,
        }],
        ..Default::default()
    };
    let instance = Instance::create(&dir, config).unwrap();
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    assert_eq!(std::fs::read(dir.join("mods/local-mod.jar")).unwrap(), body);
    assert!(dir.join("mods/.okruga-state.json").is_file());
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn batch_installs_and_removes_obsolete_mods() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut handlers = Vec::new();
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            handlers.push(std::thread::spawn(move || {
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let name = request
                    .strip_prefix("GET /")
                    .and_then(|rest| rest.split('.').next())
                    .unwrap_or("m");
                let body: &[u8] = match name {
                    "a" => b"amod",
                    "b" => b"bmod!",
                    _ => b"cmod!!",
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(body);
                let _ = stream.flush();
            }));
        }
        for handler in handlers {
            let _ = handler.join();
        }
    });

    let root = std::env::temp_dir().join(format!(
        "okruga-batch-mods-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("batch-mods");
    let make_mod = |name: &str, size: u64| ProfileMod {
        project: name.to_string(),
        version_id: name.to_string(),
        name: name.to_string(),
        filename: format!("{name}.jar"),
        enabled: true,
        url: Some(format!("http://{address}/{name}.jar")),
        sha512: None,
        size: Some(size),
        git_sha1: None,
    };
    let instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "batch-mods".to_string(),
            name: "Batch mods".to_string(),
            kind: InstanceKind::Personal,
            minecraft: "1.21.1".to_string(),
            mods: vec![make_mod("a", 4), make_mod("b", 5), make_mod("c", 6)],
            ..Default::default()
        },
    )
    .unwrap();
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    for (name, body) in [("a", "amod"), ("b", "bmod!"), ("c", "cmod!!")] {
        assert_eq!(
            std::fs::read(instance.mods_dir().join(format!("{name}.jar"))).unwrap(),
            body.as_bytes()
        );
    }
    let state = ModState::load(&instance.mods_dir().join(".okruga-state.json"));
    assert_eq!(state.files.len(), 3);

    let mut reduced = instance.clone();
    reduced.config.mods = vec![make_mod("a", 4), make_mod("c", 6)];
    launcher
        .install_mods(&reduced, &Progress::silent())
        .await
        .unwrap();
    assert!(instance.mods_dir().join("a.jar").is_file());
    assert!(instance.mods_dir().join("c.jar").is_file());
    assert!(!instance.mods_dir().join("b.jar").exists());
    let state = ModState::load(&instance.mods_dir().join(".okruga-state.json"));
    assert_eq!(state.files.len(), 2);
    assert!(state.files.contains_key("a.jar"));
    assert!(state.files.contains_key("c.jar"));

    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn canceled_mod_install_keeps_recovery_state() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let progress = Progress::silent();
    let server_progress = progress.clone();
    let fast_done = Arc::new(AtomicUsize::new(0));
    let server = std::thread::spawn(move || {
        let mut handlers = Vec::new();
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let fast_done = fast_done.clone();
            let server_progress = server_progress.clone();
            handlers.push(std::thread::spawn(move || {
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                if request.starts_with("GET /a.jar") || request.starts_with("GET /b.jar") {
                    let body = b"fast mod";
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.write_all(body);
                    fast_done.fetch_add(1, Ordering::SeqCst);
                } else {
                    // Ждём, пока a и b будут полностью отданы, чтобы отмена
                    // пришлась именно на медленный c.
                    for _ in 0..400 {
                        if fast_done.load(Ordering::SeqCst) >= 2 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    let total = 256 * 1024usize;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.write_all(&[b'c'; 8192]);
                    server_progress.cancel();
                    for _ in 0..200 {
                        if stream.write_all(&[b'c'; 8192]).is_err() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                let _ = stream.flush();
            }));
        }
        for handler in handlers {
            let _ = handler.join();
        }
    });

    let root = std::env::temp_dir().join(format!(
        "okruga-cancel-mods-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("cancel-mods");
    let make_mod = |name: &str, size: u64| ProfileMod {
        project: name.to_string(),
        version_id: name.to_string(),
        name: name.to_string(),
        filename: format!("{name}.jar"),
        enabled: true,
        url: Some(format!("http://{address}/{name}.jar")),
        sha512: None,
        size: Some(size),
        git_sha1: None,
    };
    let instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "cancel-mods".to_string(),
            name: "Cancel mods".to_string(),
            kind: InstanceKind::Personal,
            minecraft: "1.21.1".to_string(),
            mods: vec![
                make_mod("a", 8),
                make_mod("b", 8),
                make_mod("c", 256 * 1024),
            ],
            ..Default::default()
        },
    )
    .unwrap();

    let error = launcher
        .install_mods(&instance, &progress)
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("отменена"), "{text}");

    let state = ModState::load(&instance.mods_dir().join(".okruga-state.json"));
    assert!(state.files.contains_key("a.jar"), "state: {state:?}");
    assert!(state.files.contains_key("b.jar"), "state: {state:?}");
    assert!(!state.files.contains_key("c.jar"), "state: {state:?}");

    let mut reduced = instance.clone();
    reduced.config.mods = vec![make_mod("a", 8)];
    launcher
        .install_mods(&reduced, &Progress::silent())
        .await
        .unwrap();
    assert!(instance.mods_dir().join("a.jar").is_file());
    assert!(!instance.mods_dir().join("b.jar").exists());
    assert!(!instance.mods_dir().join("c.jar").exists());

    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn git_mods_redownload_on_corruption_and_change() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let body1 = b"mod version one!".to_vec();
    let body2 = b"mod version two extended!".to_vec();
    let wrong = b"wrong!".to_vec();
    let responses = vec![body1.clone(), body1.clone(), body2.clone(), wrong.clone()];
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        for body in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });

    let root = std::env::temp_dir().join(format!(
        "okruga-git-mods-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("git-mods");
    let make_entry = |body: &[u8], git_sha1: &str| ProfileMod {
        project: String::new(),
        version_id: String::new(),
        name: "Mod from GitHub".to_string(),
        filename: "mod.jar".to_string(),
        enabled: true,
        url: Some(format!("http://{address}/mod.jar")),
        sha512: None,
        size: Some(body.len() as u64),
        git_sha1: Some(git_sha1.to_string()),
    };
    let git1 = crate::hashes::git_blob_sha1_hex(&body1);
    let git2 = crate::hashes::git_blob_sha1_hex(&body2);
    let wrong_sha = crate::hashes::git_blob_sha1_hex(b"expected other");
    let instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "git-mods".to_string(),
            name: "Git mods".to_string(),
            kind: InstanceKind::Personal,
            minecraft: "26.4".to_string(),
            mods: vec![make_entry(&body1, &git1)],
            ..Default::default()
        },
    )
    .unwrap();

    // Первая установка скачивает файл.
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    let destination = instance.mods_dir().join("mod.jar");
    assert_eq!(std::fs::read(&destination).unwrap(), body1);

    // Повреждённый локальный файл перекачивается, даже если имя/версия те же.
    std::fs::write(&destination, b"broken").unwrap();
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), body1);

    // Изменился git SHA-1 в репозитории — файл заменяется новым содержимым.
    let mut changed = instance.clone();
    changed.config.mods = vec![make_entry(&body2, &git2)];
    launcher
        .install_mods(&changed, &Progress::silent())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), body2);

    // Сервер отдал не тот файл: проверка git SHA-1 обязана откатить замену.
    let mut bad = instance.clone();
    bad.config.mods = vec![make_entry(&wrong, &wrong_sha)];
    let error = launcher
        .install_mods(&bad, &Progress::silent())
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("git SHA-1"), "{text}");
    assert_eq!(std::fs::read(&destination).unwrap(), body2);
    let state = ModState::load(&instance.mods_dir().join(".okruga-state.json"));
    assert!(state.files.contains_key("mod.jar"), "state: {state:?}");

    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn reenabling_mod_removes_stale_disabled_file() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let body = b"toggleable mod".to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let payload = body.clone();
    let server = std::thread::spawn(move || {
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&payload);
            let _ = stream.flush();
        }
    });

    let root = std::env::temp_dir().join(format!(
        "okruga-toggle-mod-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("toggle-mod");
    let make_mod = |enabled: bool| ProfileMod {
        project: "toggle".to_string(),
        version_id: "1".to_string(),
        name: "Toggle".to_string(),
        filename: "toggle.jar".to_string(),
        enabled,
        url: Some(format!("http://{address}/toggle.jar")),
        sha512: None,
        size: Some(body.len() as u64),
        git_sha1: None,
    };
    let mut instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "toggle-mod".to_string(),
            name: "Toggle".to_string(),
            kind: InstanceKind::Personal,
            minecraft: "26.4".to_string(),
            mods: vec![make_mod(false)],
            ..Default::default()
        },
    )
    .unwrap();
    // Первое включение: файла ещё нет, скачивается.
    instance.config.mods = vec![make_mod(true)];
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    assert!(instance.mods_dir().join("toggle.jar").is_file());
    // Выключение переносит jar в .disabled и убирает старый .old.
    std::fs::write(instance.mods_dir().join("toggle.old"), b"stale").unwrap();
    instance.config.mods = vec![make_mod(false)];
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    assert!(instance.mods_dir().join("toggle.jar.disabled").is_file());
    assert!(!instance.mods_dir().join("toggle.jar").exists());
    assert!(!instance.mods_dir().join("toggle.old").exists());
    // Повторное включение скачивает файл заново и не оставляет старый .disabled.
    instance.config.mods = vec![make_mod(true)];
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    // Повторное выключение поверх устаревшего .disabled не должно оставлять
    // активный jar; затем включение снова скачивает файл.
    instance.config.mods = vec![make_mod(false)];
    std::fs::write(instance.mods_dir().join("toggle.jar.disabled"), b"stale").unwrap();
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    assert!(!instance.mods_dir().join("toggle.jar").exists());
    assert_eq!(
        std::fs::read(instance.mods_dir().join("toggle.jar.disabled")).unwrap(),
        body
    );
    instance.config.mods = vec![make_mod(true)];
    launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(instance.mods_dir().join("toggle.jar")).unwrap(),
        body
    );
    assert!(!instance.mods_dir().join("toggle.jar.disabled").exists());

    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn overrides_remove_only_unmodified_and_protect_instance_files() {
    let root = std::env::temp_dir().join(format!(
        "okruga-overrides-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("overrides-test");
    let mut instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "overrides-test".to_string(),
            name: "Overrides".to_string(),
            kind: InstanceKind::Build,
            minecraft: "26.4".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    let file = |path: &str, bytes: &[u8]| build::OverrideFile {
        path: path.to_string(),
        bytes: bytes.to_vec(),
    };
    let first = vec![
        file("config/a.txt", b"one"),
        file("config/b.txt", b"two"),
        file("config/c.txt", b"three"),
    ];
    launcher.apply_overrides(&mut instance, &first).unwrap();
    assert_eq!(std::fs::read(dir.join("config/a.txt")).unwrap(), b"one");
    assert_eq!(instance.config.applied_overrides.len(), 3);

    // Пользователь изменил a.txt, а новая версия сборки убрала a и изменила b.
    std::fs::write(dir.join("config/a.txt"), b"user edit").unwrap();
    let second = vec![
        file("config/b.txt", b"two-new"),
        file("config/c.txt", b"three"),
        file("instance.json", b"{}"),
        file("mods/.okruga-state.json", b"{}"),
        file("../escape.txt", b"bad"),
    ];
    launcher.apply_overrides(&mut instance, &second).unwrap();
    assert_eq!(
        std::fs::read(dir.join("config/a.txt")).unwrap(),
        b"user edit"
    );
    assert_eq!(std::fs::read(dir.join("config/b.txt")).unwrap(), b"two-new");
    assert_eq!(instance.config.applied_overrides.len(), 2);
    assert!(!root.join("escape.txt").exists());
    let saved: InstanceConfig =
        serde_json::from_slice(&std::fs::read(dir.join("instance.json")).unwrap()).unwrap();
    assert_eq!(saved.slug, "overrides-test");

    // Если b/c не менялись, при следующем обновлении без overrides они удаляются.
    launcher.apply_overrides(&mut instance, &[]).unwrap();
    assert!(!dir.join("config/b.txt").exists());
    assert!(!dir.join("config/c.txt").exists());
    assert!(dir.join("config/a.txt").is_file());
    assert!(instance.config.applied_overrides.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn play_instance_cancel_before_update_check() {
    let root = std::env::temp_dir().join(format!(
        "okruga-play-cancel-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("play-cancel");
    let instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "play-cancel".to_string(),
            name: "Play cancel".to_string(),
            kind: InstanceKind::Build,
            minecraft: "26.4".to_string(),
            source: Some(BuildSource::Url {
                url: "http://127.0.0.1:1/unreachable.json".to_string(),
            }),
            ready: true,
            ..Default::default()
        },
    )
    .unwrap();
    let progress = Progress::silent();
    progress.begin(0, "cancel");
    progress.cancel();
    let account = Account::offline("Tester");
    let error = match launcher
        .play_instance(&instance, &account, 1024, &progress)
        .await
    {
        Ok(_) => panic!("отменённый запуск не должен стартовать игру"),
        Err(error) => error,
    };
    let error = format!("{error:#}");
    assert!(error.contains("отменена"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn play_instance_cancel_interrupts_update_check() {
    use std::io::Read;
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            std::thread::sleep(std::time::Duration::from_millis(600));
        }
    });

    let root = std::env::temp_dir().join(format!(
        "okruga-play-cancel-net-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("play-cancel-net");
    let instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "play-cancel-net".to_string(),
            name: "Play cancel net".to_string(),
            kind: InstanceKind::Build,
            minecraft: "26.4".to_string(),
            source: Some(BuildSource::Url {
                url: format!("http://{address}/build.json"),
            }),
            ready: true,
            ..Default::default()
        },
    )
    .unwrap();
    let progress = Progress::silent();
    progress.begin(0, "check");
    let cancel_progress = progress.clone();
    let cancel_task = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        cancel_progress.cancel();
    });
    let started = std::time::Instant::now();
    let result = launcher
        .play_instance(&instance, &Account::offline("Tester"), 1024, &progress)
        .await;
    let elapsed = started.elapsed();
    cancel_task.await.unwrap();
    let error = match result {
        Ok(_) => panic!("отменённая проверка не должна запускать игру"),
        Err(error) => format!("{error:#}"),
    };
    assert!(error.contains("отменена"), "{error}");
    assert!(
        elapsed < std::time::Duration::from_millis(500),
        "отмена не прервала проверку обновлений: {elapsed:?}"
    );
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn rejects_case_insensitive_duplicate_mod_filenames() {
    let root = std::env::temp_dir().join(format!(
        "okruga-dup-filenames-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("dup-names");
    let entry = |filename: &str| ProfileMod {
        project: String::new(),
        version_id: String::new(),
        name: "Duplicate".to_string(),
        filename: filename.to_string(),
        enabled: true,
        url: Some("http://127.0.0.1:1/mod.jar".to_string()),
        sha512: None,
        size: None,
        git_sha1: None,
    };
    let instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "dup-names".to_string(),
            name: "Dup names".to_string(),
            kind: InstanceKind::Personal,
            minecraft: "26.4".to_string(),
            mods: vec![entry("Mod.jar"), entry("mod.jar")],
            ..Default::default()
        },
    )
    .unwrap();
    let error = launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("претендуют"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn rejects_unsafe_mod_filename_in_instance() {
    let root = std::env::temp_dir().join(format!(
        "okruga-unsafe-mod-name-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let dir = launcher
        .game_dir()
        .join(Instance::instances_dir(&launcher.game_dir()))
        .join("unsafe-name");
    let instance = Instance::create(
        &dir,
        InstanceConfig {
            slug: "unsafe-name".to_string(),
            name: "Unsafe name".to_string(),
            kind: InstanceKind::Personal,
            minecraft: "26.4".to_string(),
            mods: vec![ProfileMod {
                project: String::new(),
                version_id: String::new(),
                name: "Evil".to_string(),
                filename: "../escape.jar".to_string(),
                enabled: true,
                url: Some("http://127.0.0.1:1/mod.jar".to_string()),
                sha512: None,
                size: None,
                git_sha1: None,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let error = launcher
        .install_mods(&instance, &Progress::silent())
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("некорректное имя файла"), "{text}");
    assert!(!root.join("escape.jar").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn create_profile_cancel_before_network() {
    let root = std::env::temp_dir().join(format!(
        "okruga-create-cancel-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Launcher::new(Some(root.clone())).unwrap();
    let progress = Progress::silent();
    progress.cancel();
    let spec = VersionSpec::new("26.4", None);
    let error = launcher
        .create_profile("Cancel me", &spec, None, None, &[], &progress)
        .await
        .unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("отменена"), "{error}");
    assert!(!launcher.game_dir().join("instances").exists());
    let _ = std::fs::remove_dir_all(&root);
}
