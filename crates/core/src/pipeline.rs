//! Оркестрация: установка версий и сборок, создание профилей, запуск игры.

use crate::assets;
use crate::auth::Account;
use crate::catalog::VersionSpec;
use crate::hashes::{hash_file, now_secs, safe_name, HashKind};
use crate::http::{FileSpec, Hash};
use crate::instance::{
    Instance, InstanceConfig, InstanceKind, ModRecord, ModState, ProfileMod, MANAGED_SLUG,
};
use crate::java::{self, JavaInstall};
use crate::launch::{self, GameProcess, LaunchRequest};
use crate::libraries::{self, LibraryFile};
use crate::manifest::{Pack, PackLoader, MAX_PACK_BYTES};
use crate::meta::{Env, Version};
use crate::paths::Paths;
use crate::progress::Progress;
use anyhow::{bail, Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::Launcher;

/// Запасной адрес, если манифест не задаёт сервер.
pub const DEFAULT_SERVER: &str = "bobik.sos-al.net";

#[derive(Clone, Copy, Debug, Default)]
pub struct InstallOptions {
    /// Пропустить загрузку ассетов (диагностика/быстрая проверка).
    pub skip_assets: bool,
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
    pub loader: Option<PackLoader>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackStatus {
    Missing,
    Current,
    Update { installed: u64 },
}

impl Launcher {
    /// Манифест: URL из настроек/env либо локальный `okruga.json`.
    pub async fn load_pack(&self) -> Result<Pack> {
        if let Some(url) = self.pack_url() {
            if !(url.starts_with("https://")
                || url.starts_with("http://127.0.0.1")
                || url.starts_with("http://localhost"))
            {
                bail!("адрес сборки должен начинаться с https://");
            }
            let bytes = self.http.get_bytes(&url).await?;
            if bytes.len() > MAX_PACK_BYTES {
                bail!("манифест больше {} КиБ", MAX_PACK_BYTES / 1024);
            }
            return Pack::parse(&bytes).with_context(|| format!("манифест {url}"));
        }

        for path in self.pack_candidates() {
            if path.is_file() {
                let bytes = std::fs::read(&path)
                    .with_context(|| format!("не удалось прочитать {}", path.display()))?;
                return Pack::parse(&bytes).with_context(|| format!("манифест {}", path.display()));
            }
        }
        bail!(
            "не найден okruga.json: укажите ссылку в настройках, переменную OKRUGA_PACK_URL \
             или положите файл рядом с лаунчером"
        )
    }

    pub fn pack_url(&self) -> Option<String> {
        std::env::var("OKRUGA_PACK_URL")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                self.settings
                    .pack_url
                    .clone()
                    .filter(|value| !value.trim().is_empty())
            })
    }

    fn pack_candidates(&self) -> Vec<PathBuf> {
        vec![
            self.game_dir().join("okruga.json"),
            self.paths.root.join("okruga.json"),
            crate::paths::Paths::exe_dir().join("okruga.json"),
        ]
    }

    /// Версия Minecraft с учётом загрузчика из манифеста.
    pub async fn resolve_version(&self, pack: &Pack) -> Result<Version> {
        match &pack.loader {
            None => self.meta.resolve(&pack.minecraft).await,
            Some(loader) => {
                crate::loader::resolve(&self.http, &self.meta, &pack.minecraft, loader).await
            }
        }
    }

    /// Разрешает выбранную пользователем версию и загрузчик.
    pub async fn resolve_spec(
        &self,
        spec: &VersionSpec,
        preferred_loader_version: Option<&str>,
    ) -> Result<ResolvedSpec> {
        match spec.loader {
            None => Ok(ResolvedSpec {
                version: self.meta.resolve(&spec.minecraft).await?,
                loader: None,
            }),
            Some(kind) => {
                let version = match preferred_loader_version {
                    Some(version) => version.to_string(),
                    None => crate::loader::latest(&self.http, kind, &spec.minecraft).await?,
                };
                let loader = PackLoader { kind, version };
                let resolved =
                    crate::loader::resolve(&self.http, &self.meta, &spec.minecraft, &loader)
                        .await?;
                Ok(ResolvedSpec {
                    version: resolved,
                    loader: Some(loader),
                })
            }
        }
    }

    /// Полная установка сборки сервера (управляемый профиль).
    pub async fn install(
        &self,
        pack: &Pack,
        options: InstallOptions,
        progress: &Progress,
    ) -> Result<Installed> {
        progress.begin(0, "Метаданные Minecraft");
        let version = self.resolve_version(pack).await?;
        let base = self
            .install_base(&version, &pack.minecraft, options.skip_assets, progress)
            .await?;

        let mut instance = Instance::ensure_managed(&self.game_dir(), pack)?;
        let mods: Vec<ProfileMod> = pack
            .mods
            .iter()
            .map(|entry| ProfileMod {
                project: String::new(),
                version_id: entry.version_id.clone(),
                name: entry.name.clone(),
                filename: String::new(),
            })
            .collect();
        self.install_mod_list(&mods, &instance, progress).await?;

        instance.config.kind = InstanceKind::Managed;
        instance.config.minecraft = pack.minecraft.clone();
        instance.config.loader = pack.loader.clone();
        instance.config.revision = Some(pack.revision);
        instance.config.pack_identity = Some(pack.identity.clone());
        instance.config.server = Some(pack.server_address(DEFAULT_SERVER).to_string());
        instance.config.auto_connect = true;
        instance.config.ready = true;
        instance.config.mods = mods;
        if instance.config.name.is_empty() {
            instance.config.name = "Округа".to_string();
        }
        instance.save()?;

        Ok(Installed {
            version,
            java: base.java,
            instance,
            libraries: base.libraries,
            client_jar: base.client_jar,
            logging_file: base.logging_file,
        })
    }

    /// Гарантирует установку выбранной версии в конкретный инстанс.
    pub async fn install_spec(
        &self,
        spec: &VersionSpec,
        mut instance: Instance,
        progress: &Progress,
    ) -> Result<Installed> {
        let preferred = instance
            .config
            .loader
            .as_ref()
            .filter(|loader| Some(loader.kind) == spec.loader)
            .map(|loader| loader.version.clone());
        progress.begin(0, "Метаданные Minecraft");
        let resolved = self.resolve_spec(spec, preferred.as_deref()).await?;
        let base = self
            .install_base(&resolved.version, &spec.minecraft, false, progress)
            .await?;
        self.install_mod_list(&instance.config.mods, &instance, progress)
            .await?;

        instance.config.minecraft = spec.minecraft.clone();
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
                kind: InstanceKind::Quick,
                minecraft: spec.minecraft.clone(),
                created_at: now_secs(),
                ..Default::default()
            },
        )
    }

    pub fn quick_ready(&self, spec: &VersionSpec) -> bool {
        Instance::open(Instance::path(&self.game_dir(), &spec.slug()))
            .map(|instance| instance.config.ready)
            .unwrap_or(false)
    }

    /// Личные и управляемый профили (быстрые версии с главной сюда не входят).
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
    pub async fn create_profile(
        &self,
        name: &str,
        spec: &VersionSpec,
        auto_connect: bool,
        server: Option<String>,
        mod_slugs: &[String],
        progress: &Progress,
    ) -> Result<Instance> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 32 {
            bail!("имя профиля: 1–32 символа");
        }
        progress.begin(0, "Загрузчик и моды");
        let resolved = self.resolve_spec(spec, None).await?;
        let mut mods = Vec::new();
        let mut seen = HashSet::new();
        let mut seen_projects = HashSet::new();
        for slug in mod_slugs {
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

        let mut slug = crate::instance::personal_slug(name)?;
        let mut counter = 2;
        while Instance::path(&self.game_dir(), &slug).exists() {
            slug = format!("{}-{counter}", crate::instance::personal_slug(name)?);
            counter += 1;
        }
        let server = server
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        Instance::create(
            Instance::path(&self.game_dir(), &slug),
            InstanceConfig {
                slug,
                name: name.to_string(),
                kind: InstanceKind::Personal,
                minecraft: spec.minecraft.clone(),
                loader: resolved.loader,
                auto_connect,
                server,
                ready: false,
                mods,
                created_at: now_secs(),
                ..Default::default()
            },
        )
    }

    /// Сохраняет изменения профиля (имя, автоподключение, моды).
    pub fn save_instance(&self, instance: &Instance) -> Result<()> {
        instance.save()
    }

    pub fn remove_instance(&self, instance: &Instance) -> Result<()> {
        if instance.config.kind == InstanceKind::Managed {
            bail!("управляемую сборку нельзя удалить");
        }
        std::fs::remove_dir_all(&instance.dir)
            .with_context(|| format!("не удалось удалить {}", instance.dir.display()))
    }

    /// Запускает профиль, при необходимости сначала устанавливая его.
    pub async fn play_instance(
        &self,
        instance: &Instance,
        account: &Account,
        memory_mb: u32,
        progress: &Progress,
    ) -> Result<GameProcess> {
        let installed = if instance.config.kind == InstanceKind::Managed {
            let pack = self.load_pack().await?;
            self.install(&pack, InstallOptions::default(), progress)
                .await?
        } else {
            let spec = VersionSpec::new(
                instance.config.minecraft.clone(),
                instance.config.loader.as_ref().map(|loader| loader.kind),
            );
            self.install_spec(&spec, instance.clone(), progress).await?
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
        for directory in ["libraries", "assets", "versions", "instances"] {
            Paths::ensure(&game_dir.join(directory))?;
        }

        progress.begin(0, "Java");
        let java_install = java::ensure(
            &self.http,
            version,
            self.settings.java_path.as_deref(),
            &self.paths.java_dir(),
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
        let mods_dir = instance.mods_dir();
        Paths::ensure(&mods_dir)?;
        let state_path = mods_dir.join(".okruga-state.json");
        let old_state = ModState::load(&state_path);

        progress.begin(0, "Проверка модов");
        let mut resolved = Vec::new();
        for entry in entries {
            progress.set_label(format!("Мод: {}", entry.name));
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
            resolved.push((entry.clone(), file, filename));
        }

        let total: u64 = resolved.iter().map(|(_, file, _)| file.size).sum();
        progress.begin(total, "Моды сборки");
        let mut new_state = ModState {
            revision: 0,
            files: HashMap::new(),
        };

        for (entry, file, filename) in resolved {
            let destination = mods_dir.join(&filename);
            let expected = file.hashes.get("sha512").cloned();
            let matches = expected
                .as_deref()
                .map(|expected| {
                    hash_file(&destination, HashKind::Sha512)
                        .map(|actual| actual.eq_ignore_ascii_case(expected))
                        .unwrap_or(false)
                })
                .unwrap_or(false);

            if matches {
                progress.add(file.size);
            } else {
                let backup = destination.with_extension("old");
                let had_backup = destination.exists();
                if had_backup {
                    let _ = std::fs::remove_file(&backup);
                    let _ = std::fs::rename(&destination, &backup);
                }
                let spec = FileSpec::new(file.url.clone())
                    .size(Some(file.size))
                    .hash(Hash::maybe(HashKind::Sha512, expected));
                match self.http.download(&spec, &destination, progress).await {
                    Ok(_) => {
                        let _ = std::fs::remove_file(&backup);
                    }
                    Err(error) => {
                        if had_backup {
                            let _ = std::fs::rename(&backup, &destination);
                        }
                        return Err(error)
                            .with_context(|| format!("не удалось скачать мод «{}»", entry.name));
                    }
                }
            }

            if new_state
                .files
                .insert(
                    filename.clone(),
                    ModRecord {
                        version_id: entry.version_id.clone(),
                        name: entry.name.clone(),
                    },
                )
                .is_some()
            {
                bail!("два мода претендуют на файл {filename}");
            }
        }

        for filename in old_state.files.keys() {
            if !new_state.files.contains_key(filename) {
                let path = mods_dir.join(filename);
                if path.is_file() {
                    let _ = std::fs::remove_file(path);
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
        let server = if instance.config.auto_connect {
            instance
                .config
                .server
                .clone()
                .filter(|value| !value.is_empty())
        } else {
            None
        };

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
            server,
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
        instance.touch_played();
        launch::ensure_launch_options(&instance.dir)?;
        launch::spawn(&prepared, &instance.launcher_log_file())
    }

    /// Состояние установленной сборки относительно манифеста.
    pub fn pack_status(&self, pack: &Pack) -> PackStatus {
        let dir = Instance::path(&self.game_dir(), MANAGED_SLUG);
        let Ok(instance) = Instance::open(dir) else {
            return PackStatus::Missing;
        };
        let installed = instance.config.revision.unwrap_or(0);
        if installed == pack.revision
            && instance.config.pack_identity.as_deref() == Some(pack.identity.as_str())
        {
            PackStatus::Current
        } else {
            PackStatus::Update { installed }
        }
    }
}
