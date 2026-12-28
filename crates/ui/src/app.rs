//! Состояние приложения и фоновые задачи.

use crate::images::ImageCache;
use crate::logtail::LogTail;
use crate::theme::{self, Icon};
use crate::views;
use eframe::egui;
use okruga_core::auth::{Account, AccountStore};
use okruga_core::build::{BuildSource, FetchedBuild, ResolvedBuild};
use okruga_core::catalog::{self, VersionSpec};
use okruga_core::instance::{Instance, InstanceKind, ProfileMod};
use okruga_core::java::{self, JavaInstall};
use okruga_core::manifest::LoaderKind;
use okruga_core::modrinth::{Project, SearchHit, SearchPage, Sort, Tag, Version};
use okruga_core::pipeline::Installed;
use okruga_core::update::UpdateInfo;
use okruga_core::{Launcher, Progress, ProgressSnapshot, Settings};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Home,
    Profiles,
    Mods,
    Builds,
    Settings,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Версии",
            Self::Profiles => "Библиотека",
            Self::Mods => "Каталог модов",
            Self::Builds => "Импорт сборки",
            Self::Settings => "Настройки",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModsView {
    Store,
    Installed,
}

impl ModsView {
    pub fn title(self) -> &'static str {
        match self {
            Self::Store => "Магазин",
            Self::Installed => "Установленные",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Paths,
    Accounts,
    Logs,
}

impl SettingsTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "Общие",
            Self::Appearance => "Внешний вид",
            Self::Paths => "Папка и Java",
            Self::Accounts => "Аккаунты",
            Self::Logs => "Логи",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    None,
    Download,
    Play,
    Build,
}

pub struct Message {
    pub text: String,
    pub error: bool,
    pub shown_at: f64,
}

impl Message {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
            shown_at: 0.0,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
            shown_at: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SettingsDraft {
    pub update_repo: String,
    pub game_dir: String,
    pub java_path: String,
    pub memory_mb: u32,
    pub game_width: u32,
    pub game_height: u32,
    pub close_on_launch: bool,
    pub microsoft_client_id: String,
    pub ely_client_id: String,
}

impl SettingsDraft {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            update_repo: settings.update_repo.clone().unwrap_or_default(),
            game_dir: settings
                .game_dir
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            java_path: settings
                .java_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            memory_mb: settings.memory_mb,
            game_width: settings.game_width,
            game_height: settings.game_height,
            close_on_launch: settings.close_on_launch,
            microsoft_client_id: settings.microsoft_client_id.clone(),
            ely_client_id: settings.ely_client_id.clone(),
        }
    }

    pub fn apply_to(&self, settings: &mut Settings) {
        settings.update_repo = optional(&self.update_repo);
        settings.game_dir = optional(&self.game_dir).map(PathBuf::from);
        settings.java_path = optional(&self.java_path).map(PathBuf::from);
        settings.memory_mb = self.memory_mb.clamp(512, 65536);
        settings.game_width = self.game_width.clamp(854, 7680);
        settings.game_height = self.game_height.clamp(480, 4320);
        settings.close_on_launch = self.close_on_launch;
        settings.microsoft_client_id = self.microsoft_client_id.trim().to_string();
        settings.ely_client_id = self.ely_client_id.trim().to_string();
    }
}

fn optional(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Проверяет путь к java.exe из настроек; относительный путь считается от
/// корня лаунчера, в настройки сохраняется абсолютный существующий файл.
fn resolve_java_path(root: &Path, value: &str) -> Result<PathBuf, String> {
    let raw = PathBuf::from(value);
    let path = if raw.is_absolute() {
        raw
    } else {
        root.join(raw)
    };
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!("Файл Java не найден: {}", path.display()))
    }
}

fn validate_game_dir(path: &Path) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(path.is_absolute(), "путь должен быть абсолютным");
    if path.exists() {
        anyhow::ensure!(path.is_dir(), "это файл, а не папка");
    }
    std::fs::create_dir_all(path)
        .map_err(|error| anyhow::anyhow!("не удалось создать {}: {error}", path.display()))?;
    let probe = path.join(".okruga-write-test");
    std::fs::write(&probe, b"ok")
        .map_err(|error| anyhow::anyhow!("нет прав записи в {}: {error}", path.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(path.to_path_buf())
}

#[derive(Clone)]
pub enum ProfileMode {
    Create,
    Edit(Box<Instance>),
}

pub struct ProfileForm {
    pub mode: ProfileMode,
    pub name: String,
    pub minecraft: String,
    pub loader: Option<LoaderKind>,
    /// Точная версия загрузчика; для OptiFine — `HD_U_J1`.
    pub loader_version: Option<String>,
    /// OptiFine edition/release для Forge-профиля (мод в `mods/`).
    pub optifine: Option<String>,
    pub version_filter: String,
    pub search_query: String,
    pub search_results: Vec<SearchHit>,
    pub search_loading: bool,
    pub search_error: Option<String>,
    /// Выбранные в поиске моды: (slug, название).
    pub selected: Vec<(String, String)>,
    pub mods: Vec<ProfileMod>,
    pub busy: bool,
}

impl ProfileForm {
    pub fn create(minecraft: String, loader: Option<LoaderKind>) -> Self {
        Self {
            mode: ProfileMode::Create,
            name: String::new(),
            minecraft,
            loader,
            loader_version: None,
            optifine: None,
            version_filter: String::new(),
            search_query: String::new(),
            search_results: Vec::new(),
            search_loading: false,
            search_error: None,
            selected: Vec::new(),
            mods: Vec::new(),
            busy: false,
        }
    }

    pub fn edit(instance: &Instance) -> Self {
        Self {
            mode: ProfileMode::Edit(Box::new(instance.clone())),
            name: instance.config.name.clone(),
            minecraft: instance.config.minecraft.clone(),
            loader: instance.config.loader.as_ref().map(|loader| loader.kind),
            loader_version: instance
                .config
                .loader
                .as_ref()
                .map(|loader| loader.version.clone()),
            optifine: instance.config.optifine.clone(),
            version_filter: String::new(),
            search_query: String::new(),
            search_results: Vec::new(),
            search_loading: false,
            search_error: None,
            selected: Vec::new(),
            mods: instance.config.mods.clone(),
            busy: false,
        }
    }
}

/// Применяет выбранный OptiFine installer к форме: Forge — как мод, иначе
/// standalone. Возвращает понятную ошибку для UI, не меняя выбор при сбое.
fn apply_optifine(
    form: &mut ProfileForm,
    installer: &okruga_core::loader::optifine::Installer,
) -> Result<(), String> {
    let editing = matches!(form.mode, ProfileMode::Edit(_));
    if form.loader == Some(LoaderKind::NeoForge) {
        return Err(
            "OptiFine несовместим с NeoForge (ломается OptiFineTransformationService); выберите Forge."
                .to_string(),
        );
    }
    if form.minecraft != installer.minecraft {
        return Err(format!(
            "OptiFine {} для Minecraft {}, а профиль на {}; выберите другой файл.",
            installer.edition_release, installer.minecraft, form.minecraft
        ));
    }
    if form.loader == Some(LoaderKind::Forge) {
        okruga_core::loader::optifine::validate_forge_mod(installer)
            .map_err(|error| format!("{error:#}"))?;
        form.optifine = Some(installer.edition_release.clone());
        if !editing {
            form.loader_version = None;
        }
    } else if form.loader == Some(LoaderKind::OptiFine) || !editing {
        form.loader = Some(LoaderKind::OptiFine);
        form.loader_version = Some(installer.edition_release.clone());
        form.optifine = None;
    } else {
        return Err(
            "В существующем профиле нельзя сменить загрузчик на OptiFine; создайте новый профиль."
                .to_string(),
        );
    }

    form.search_query.clear();
    form.search_results.clear();
    form.search_error = None;
    form.search_loading = false;
    if form.loader != Some(LoaderKind::Forge) {
        form.selected.clear();
    }
    if form.name.trim().is_empty() {
        form.name = if form.optifine.is_some() {
            format!("Forge + OptiFine {}", installer.minecraft)
        } else {
            format!("OptiFine {}", installer.minecraft)
        };
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildMode {
    Link,
    Json,
    File,
}

impl BuildMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Link => "Ссылка",
            Self::Json => "JSON",
            Self::File => "Файл",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BuildPreview {
    pub fetched: FetchedBuild,
    pub resolved: ResolvedBuild,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthProvider {
    Microsoft,
    Ely,
}

impl AuthProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::Microsoft => "Microsoft",
            Self::Ely => "Ely.by",
        }
    }
}

#[allow(clippy::large_enum_variant)]
pub enum Dialog {
    None,
    Accounts,
    Offline,
    Auth {
        provider: AuthProvider,
        code: Option<okruga_core::auth::microsoft::DeviceCode>,
        error: Option<String>,
    },
    DeleteAccount(String),
    Profile(ProfileForm),
    ModDetails,
    RemoveMod {
        index: usize,
        name: String,
    },
    DeleteProfile(Instance),
    Crash {
        code: i32,
        log: PathBuf,
        tail: String,
    },
}

#[allow(clippy::large_enum_variant)]
pub enum Event {
    Releases(Result<Vec<String>, String>),
    LoaderChecked(String, LoaderKind, Result<Option<String>, String>),
    OptiIndex(Option<Vec<OptiBuild>>),
    Progress(ProgressSnapshot),
    Installed(Box<Installed>),
    Launched {
        pid: Option<u32>,
    },
    Exited(Option<i32>),
    Failed(String),
    Status(String),
    ProfileCreated(Result<Instance, String>),
    ModSearch(u64, Option<LoaderKind>, Result<Vec<SearchHit>, String>),
    ModsSearch(u64, Result<SearchPage, String>),
    ModsCategories(Result<Vec<Tag>, String>),
    ModDetails(u64, Result<Box<ModDetailsData>, String>),
    ModImage {
        url: String,
        result: Result<Vec<u8>, String>,
    },
    ModsAdded(Result<String, String>),
    ModsInstalled(Result<String, String>),
    BuildPreview(u64, Result<Box<BuildPreview>, String>),
    BuildInstalled(Result<String, String>),
    JavaFound(Option<JavaInstall>),
    AuthCode(u64, okruga_core::auth::microsoft::DeviceCode),
    AuthResult(u64, Result<Account, String>),
    AccountRefreshed(Account),
    UpdateAvailable(Option<UpdateInfo>),
    InstancesChanged,
}

pub struct ModDetailsData {
    pub project: Project,
    pub versions: Vec<Version>,
}

const LOADERS: [LoaderKind; 4] = [
    LoaderKind::Fabric,
    LoaderKind::Quilt,
    LoaderKind::Forge,
    LoaderKind::NeoForge,
];
type LoaderCache = HashMap<LoaderKind, Result<Option<String>, String>>;

#[derive(Debug)]
pub struct OptiBuild {
    mc: String,
    edition: String,
    forge: Option<String>,
}
fn opti_index(html: &str) -> Option<Vec<OptiBuild>> {
    let rows: Vec<_> = html
        .split("</tr>")
        .filter_map(|row| {
            let file = row.split_once("OptiFine_")?.1.split_once(".jar")?.0;
            let (mc, edition) = file.split_once('_')?;
            if !mc.chars().all(|c| c.is_ascii_digit() || c == '.') || !edition.starts_with("HD_") {
                return None;
            }
            let forge = row
                .split("colForge")
                .nth(1)
                .and_then(|cell| cell.split_once('>'))
                .and_then(|(_, v)| v.split('<').next())
                .and_then(|v| v.trim().strip_prefix("Forge "))
                .filter(|v| v.contains('.') && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
                .map(str::to_string);
            Some(OptiBuild {
                mc: mc.into(),
                edition: edition.into(),
                forge,
            })
        })
        .collect();
    (!rows.is_empty()).then_some(rows)
}
#[test]
fn opti_versions_are_exact() {
    let rows=opti_index("f=OptiFine_1.21.1_HD_U_J1.jar<td class='colForge'>Forge 52.0.1</td></tr>f=preview_OptiFine_26.2_HD_U_K2_pre5.jar<td class='colForge'>Forge N/A</td></tr>").unwrap();
    assert_eq!(rows[0].forge.as_deref(), Some("52.0.1"));
    assert_ne!(rows[0].mc, "1.21");
    assert_eq!(rows[1].edition, "HD_U_K2_pre5");
    assert!(rows[1].forge.is_none());
    assert!(opti_index("error").is_none());
}

pub struct App {
    pub launcher: Launcher,
    pub accounts: AccountStore,
    pub account: Option<Account>,
    pub releases: Vec<String>,
    pub releases_error: Option<String>,
    pub search: String,
    pub installed_only: bool,
    pub library_selection: Option<PathBuf>,
    pub profile_section: views::ProfileSection,
    pub profile_search: String,
    pub selected_mc: Option<String>,
    pub selected_loader: Option<LoaderKind>,
    pub loader_cache: HashMap<String, LoaderCache>,
    opti_loading: bool,
    opti: Option<Vec<OptiBuild>>,
    opti_failed: bool,
    pub installed_specs: HashSet<String>,
    pub profiles: Vec<Instance>,
    quick_profiles: Vec<Instance>,
    /// Последний запущенный профиль/версия (по `last_played_at`).
    pub last_played: Option<Instance>,
    pub installed: Option<Installed>,
    pub last_instance: Option<Instance>,
    pub update: Option<UpdateInfo>,
    update_checked: bool,
    pub java: Option<JavaInstall>,
    pub java_loading: bool,
    pub tab: Tab,
    pub settings_tab: SettingsTab,
    pub busy: bool,
    pub playing: bool,
    pub job: JobKind,
    pub progress: Option<ProgressSnapshot>,
    /// Живой handle текущей операции — для кнопки «Отмена».
    pub active_progress: Option<Progress>,
    /// Кэш «база установлена» по path version JSON.
    asset_base_cache: std::sync::Mutex<HashMap<PathBuf, bool>>,
    pub stage: String,
    pub message: Option<Message>,
    pub dialog: Dialog,
    pub draft: SettingsDraft,
    pub offline_name: String,
    pub logs: Vec<String>,
    log_tail: LogTail,
    pub follow_logs: bool,
    pub build_mode: BuildMode,
    pub build_input: String,
    pub build_path: String,
    pub build_busy: bool,
    pub build_error: Option<String>,
    pub build_preview: Option<BuildPreview>,
    build_seq: u64,
    pub mods_slug: Option<String>,
    pub mods_query: String,
    pub mods_results: Vec<SearchHit>,
    pub mods_loading: bool,
    pub mods_loading_more: bool,
    pub mods_error: Option<String>,
    pub mods_busy: bool,
    pub mods_total: usize,
    pub mods_query_dirty_at: Option<f64>,
    pub mods_reset_scroll: bool,
    pub mods_focus_search: bool,
    pub mods_sort: Sort,
    pub mods_categories: Vec<Tag>,
    pub mods_categories_loading: bool,
    pub mods_category: Option<String>,
    pub mods_view: ModsView,
    pub mods_store_started: bool,
    pub mod_icon_cache: ImageCache,
    pub mod_details_hit: Option<SearchHit>,
    pub mod_details: Option<Project>,
    pub mod_details_versions: Vec<Version>,
    pub mod_details_loading: bool,
    pub mod_details_error: Option<String>,
    mods_seq: u64,
    mod_details_seq: u64,
    profile_search_seq: u64,
    pending_play: Option<Instance>,
    pending_home: bool,
    pending_build: bool,
    auth_seq: u64,
    last_log_read_ms: u64,
    last_log_path: PathBuf,
    last_viewport: Option<(u32, u32)>,
    runtime: tokio::runtime::Runtime,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    autoplay: bool,
    autoplay_done: bool,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn with_options(
        cc: &eframe::CreationContext<'_>,
        dir: Option<PathBuf>,
        tab: Tab,
        settings_tab: SettingsTab,
        autoplay: bool,
        open_accounts: bool,
        new_profile: bool,
        mod_search: Option<String>,
        crash_demo: bool,
    ) -> anyhow::Result<Self> {
        let launcher = Launcher::new(dir)?;
        let accounts = AccountStore::load(launcher.paths.accounts_file());
        let account = accounts
            .selected(launcher.settings.last_account.as_deref())
            .cloned();
        let draft = SettingsDraft::from_settings(&launcher.settings);

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let (tx, rx) = mpsc::channel();
        {
            let cleanup = launcher.clone();
            runtime.spawn_blocking(move || {
                cleanup.cleanup_partials();
            });
        }
        theme::install(&cc.egui_ctx, &launcher.settings.theme);

        let mut app = Self {
            launcher,
            accounts,
            account,
            releases: Vec::new(),
            releases_error: None,
            search: String::new(),
            installed_only: false,
            library_selection: None,
            profile_section: views::ProfileSection::Overview,
            profile_search: String::new(),
            selected_mc: None,
            selected_loader: None,
            loader_cache: HashMap::new(),
            opti_loading: false,
            opti: None,
            opti_failed: false,
            installed_specs: HashSet::new(),
            profiles: Vec::new(),
            quick_profiles: Vec::new(),
            last_played: None,
            installed: None,
            last_instance: None,
            update: None,
            update_checked: false,
            java: None,
            java_loading: false,
            tab,
            settings_tab,
            busy: false,
            playing: false,
            job: JobKind::None,
            progress: None,
            active_progress: None,
            asset_base_cache: std::sync::Mutex::new(HashMap::new()),
            stage: String::new(),
            message: None,
            dialog: Dialog::None,
            draft,
            offline_name: String::new(),
            logs: Vec::new(),
            log_tail: LogTail::default(),
            follow_logs: true,
            build_mode: BuildMode::Link,
            build_input: String::new(),
            build_path: String::new(),
            build_busy: false,
            build_error: None,
            build_preview: None,
            build_seq: 0,
            mods_slug: None,
            mods_query: String::new(),
            mods_results: Vec::new(),
            mods_loading: false,
            mods_loading_more: false,
            mods_error: None,
            mods_busy: false,
            mods_total: 0,
            mods_query_dirty_at: None,
            mods_reset_scroll: false,
            mods_focus_search: false,
            mods_sort: Sort::Relevance,
            mods_categories: Vec::new(),
            mods_categories_loading: false,
            mods_category: None,
            mods_view: ModsView::Store,
            mods_store_started: false,
            mod_icon_cache: ImageCache::default(),
            mod_details_hit: None,
            mod_details: None,
            mod_details_versions: Vec::new(),
            mod_details_loading: false,
            mod_details_error: None,
            mods_seq: 0,
            mod_details_seq: 0,
            profile_search_seq: 0,
            pending_play: None,
            pending_home: false,
            pending_build: false,
            auth_seq: 0,
            last_log_read_ms: 0,
            last_log_path: PathBuf::new(),
            last_viewport: None,
            runtime,
            tx,
            rx,
            autoplay,
            autoplay_done: false,
        };

        app.refresh_instances();
        app.last_instance = app.last_played.clone();

        if open_accounts {
            app.dialog = Dialog::Accounts;
        }
        if crash_demo {
            let log = crash_log_source(&app.log_path());
            let tail = crash_tail(&log);
            app.dialog = Dialog::Crash { code: 1, log, tail };
        }
        if new_profile {
            let form = ProfileForm::create("26.4".to_string(), Some(LoaderKind::Fabric));
            app.dialog = Dialog::Profile(form);
            if let Some(query) = mod_search.clone() {
                if let Dialog::Profile(form) = &mut app.dialog {
                    form.search_query = query.clone();
                    form.search_loading = true;
                }
                app.search_profile_mods(
                    &cc.egui_ctx,
                    query,
                    "26.4".to_string(),
                    Some(LoaderKind::Fabric),
                );
            }
        }

        app.load_releases(&cc.egui_ctx, false);
        app.check_update(&cc.egui_ctx);
        app.discover_java(&cc.egui_ctx);
        Ok(app)
    }

    pub fn discover_java(&mut self, ctx: &egui::Context) {
        let configured = self.launcher.settings.java_path.clone();
        let java_root = self.launcher.java_dir();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.java_loading = true;
        self.runtime.spawn(async move {
            let java = tokio::task::spawn_blocking(move || {
                java::discover(configured.as_deref(), &java_root)
                    .into_iter()
                    .next()
            })
            .await
            .ok()
            .flatten();
            let _ = tx.send(Event::JavaFound(java));
            ctx.request_repaint();
        });
    }

    pub fn notify(&mut self, ctx: &egui::Context, message: Message) {
        self.message = Some(Message {
            shown_at: ctx.input(|input| input.time),
            ..message
        });
    }

    pub fn progress(&mut self, ctx: &egui::Context) -> Progress {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let progress = Progress::new(
            0,
            Arc::new(move |update| {
                let _ = tx.send(Event::Progress(update));
                ctx.request_repaint();
            }),
        );
        self.active_progress = Some(progress.clone());
        progress
    }

    pub fn set_tab(&mut self, ctx: &egui::Context, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.refresh_instances();
            ctx.request_repaint();
        }
    }

    pub fn refresh_instances(&mut self) {
        if let Ok(mut cache) = self.asset_base_cache.lock() {
            cache.clear();
        }
        let game = self.launcher.game_dir();
        let instances = Instance::list(&game);
        let mut specs = HashSet::new();
        for instance in &instances {
            if !self.base_installed(instance) {
                continue;
            }
            let kind = instance.config.loader.as_ref().map(|loader| loader.kind);
            specs.insert(VersionSpec::new(instance.config.minecraft.clone(), kind).slug());
        }
        let last_played = Instance::last_played(&instances);
        self.installed_specs = specs;
        (self.quick_profiles, self.profiles) = instances
            .into_iter()
            .partition(|instance| instance.config.kind == InstanceKind::Quick);
        self.profiles
            .sort_by_key(|instance| match instance.config.kind {
                InstanceKind::Main => 0,
                InstanceKind::Build => 1,
                InstanceKind::Personal => 2,
                InstanceKind::Managed => 3,
                InstanceKind::Quick => 4,
            });
        self.last_played = last_played;
        let target_valid = self
            .mods_slug
            .as_ref()
            .map(|slug| {
                self.all_instances()
                    .iter()
                    .any(|instance| &instance.config.slug == slug)
            })
            .unwrap_or(false);
        if !target_valid {
            self.mods_slug = self
                .mods_target()
                .map(|instance| instance.config.slug.clone());
        }
    }

    /// Базовая версия уже лежит в общей папке versions.
    pub fn base_installed(&self, instance: &Instance) -> bool {
        let name = instance.config.minecraft.trim();
        if name.is_empty() {
            return false;
        }
        let dir = self.launcher.game_dir().join("versions").join(name);
        // JSON без клиента не считается установкой; но и одного jar мало:
        // после отмены Forge installer jar может быть, а assets/indexes — нет.
        let jar_ready = std::fs::metadata(dir.join(format!("{name}.jar")))
            .map(|metadata| metadata.is_file() && metadata.len() > 0)
            .unwrap_or(false);
        if !jar_ready {
            return false;
        }
        let json = dir.join(format!("{name}.json"));
        if let Ok(cache) = self.asset_base_cache.lock() {
            if let Some(cached) = cache.get(&json) {
                return *cached;
            }
        }
        let ready = okruga_core::meta::asset_index_ready(&self.launcher.game_dir(), name);
        if let Ok(mut cache) = self.asset_base_cache.lock() {
            cache.insert(json, ready);
        }
        ready
    }

    pub fn profile_instances(&self) -> impl Iterator<Item = &Instance> {
        self.profiles.iter().chain(&self.quick_profiles)
    }

    pub fn all_instances(&self) -> Vec<Instance> {
        self.profile_instances().cloned().collect()
    }

    pub fn library_profile(&self) -> Option<Instance> {
        let preferred = self
            .library_selection
            .as_ref()
            .or_else(|| self.last_played.as_ref().map(|instance| &instance.dir));
        preferred
            .and_then(|path| {
                self.profile_instances()
                    .find(|instance| &instance.dir == path)
            })
            .or_else(|| self.profile_instances().next())
            .cloned()
    }

    pub fn select_library_profile(&mut self, instance: &Instance) {
        self.library_selection = Some(instance.dir.clone());
        self.profile_section = views::ProfileSection::Overview;
    }

    pub fn main_profile(&self) -> Option<&Instance> {
        self.profiles
            .iter()
            .find(|instance| instance.config.kind == InstanceKind::Main)
    }

    pub fn instance_has_mods(instance: &Instance) -> bool {
        instance
            .config
            .loader
            .as_ref()
            .map(|loader| loader.kind.supports_mods())
            .unwrap_or(false)
    }

    pub fn mods_target(&self) -> Option<Instance> {
        let all = self.all_instances();
        if let Some(slug) = &self.mods_slug {
            if let Some(instance) = all
                .iter()
                .find(|instance| &instance.config.slug == slug && Self::instance_has_mods(instance))
            {
                return Some(instance.clone());
            }
        }
        if let Some(main) = self.main_profile() {
            if Self::instance_has_mods(main) {
                return Some(main.clone());
            }
        }
        all.into_iter().find(Self::instance_has_mods)
    }

    pub fn mods_enabled(&self) -> bool {
        self.mods_target().is_some()
    }

    pub fn selected_spec(&self) -> Option<VersionSpec> {
        self.selected_mc
            .clone()
            .map(|minecraft| VersionSpec::new(minecraft, self.selected_loader))
    }

    pub fn spec_installed(&self, spec: &VersionSpec) -> bool {
        self.installed_specs.contains(&spec.slug())
    }

    pub fn loader_version(&self, kind: LoaderKind) -> Option<&str> {
        let minecraft = self.selected_mc.as_ref()?;
        let cache = self.loader_cache.get(minecraft)?;
        cache.get(&kind)?.as_ref().ok()?.as_deref()
    }

    pub fn loader_picker(
        &mut self,
        ui: &mut egui::Ui,
        mc: &str,
        selected: &mut Option<LoaderKind>,
    ) {
        if mc.is_empty() {
            return;
        }
        self.load_loaders(ui.ctx(), mc.to_owned());
        let Some(cache) = self.loader_cache.get(mc) else {
            return;
        };
        let mut errors = Vec::new();
        ui.horizontal_wrapped(|ui| {
            if theme::chip(ui, "Vanilla", selected.is_none(), true).clicked() {
                *selected = None;
            }
            for kind in LOADERS {
                match cache.get(&kind) {
                    Some(Ok(Some(v))) => {
                        let chip = theme::chip(ui, kind.label(), *selected == Some(kind), true)
                            .clone()
                            .on_hover_text(v);
                        if chip.clicked() {
                            *selected = Some(kind)
                        }
                    }
                    Some(Err(_)) => errors.push(kind.label()),
                    _ => {}
                }
            }
            if cache.len() < LOADERS.len() {
                ui.spinner();
                ui.small("Проверяем совместимость…");
            }
        });
        if !errors.is_empty() && cache.len() == LOADERS.len() {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("Нет ответа от {}", errors.join(", ")));
                if ui.small_button("Повторить").clicked() {
                    if let Some(mut loaded) = self.loader_cache.remove(mc) {
                        loaded.retain(|_, result| result.is_ok());
                        self.request_missing(ui.ctx(), mc.to_owned(), loaded);
                    }
                    ui.ctx().request_repaint();
                }
            });
        }
    }

    pub fn select_release(&mut self, ctx: &egui::Context, id: String) {
        self.selected_mc = Some(id.clone());
        self.selected_loader = None;
        if !self.loader_cache.contains_key(&id) {
            self.load_loaders(ctx, id);
        }
    }

    fn load_loaders(&mut self, ctx: &egui::Context, minecraft: String) {
        if self.loader_cache.contains_key(&minecraft) {
            return;
        }
        self.request_missing(ctx, minecraft, HashMap::new());
    }

    fn request_missing(&mut self, ctx: &egui::Context, minecraft: String, loaded: LoaderCache) {
        let cache = self.loader_cache.entry(minecraft.clone()).or_insert(loaded);
        for kind in LOADERS {
            if cache.contains_key(&kind) {
                continue;
            }
            let (http, tx, ctx, mc) = (
                self.launcher.http.clone(),
                self.tx.clone(),
                ctx.clone(),
                minecraft.clone(),
            );
            self.runtime.spawn(async move {
                let result = match tokio::time::timeout(
                    std::time::Duration::from_secs(12),
                    okruga_core::loader::latest(&http, kind, &mc),
                )
                .await
                {
                    Ok(Ok(v)) => Ok(Some(v)),
                    Ok(Err(e)) if e.is::<okruga_core::loader::Unavailable>() => Ok(None),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("Таймаут".into()),
                };
                let _ = tx.send(Event::LoaderChecked(mc, kind, result));
                ctx.request_repaint();
            });
        }
    }

    pub fn check_update(&mut self, ctx: &egui::Context) {
        if self.update_checked {
            return;
        }
        let Some(repo) = self
            .launcher
            .settings
            .update_repo
            .clone()
            .filter(|value| !value.trim().is_empty())
        else {
            return;
        };
        self.update_checked = true;
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let current = env!("CARGO_PKG_VERSION").to_string();
        self.runtime.spawn(async move {
            let info = okruga_core::update::check_github(&http, &repo, &current)
                .await
                .ok()
                .flatten();
            let _ = tx.send(Event::UpdateAvailable(info));
            ctx_clone.request_repaint();
        });
    }

    pub fn load_releases(&mut self, ctx: &egui::Context, force: bool) {
        if force {
            self.launcher.meta.invalidate_manifest();
            self.loader_cache.retain(|_, c| c.len() < LOADERS.len());
            self.selected_loader = None;
            self.opti = None;
            self.opti_failed = false;
        }
        let meta = self.launcher.meta.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.runtime.spawn(async move {
            let result = catalog::releases(&meta)
                .await
                .map(|releases| releases.into_iter().map(|release| release.id).collect())
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(Event::Releases(result));
            ctx.request_repaint();
        });
    }

    pub fn start_download(&mut self, ctx: &egui::Context) {
        self.pending_home = false;
        self.pending_play = None;
        self.pending_build = false;
        self.install_selected(ctx, false);
    }

    pub fn start_play(&mut self, ctx: &egui::Context) {
        if self.busy || self.playing {
            return;
        }
        if self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь установки модов"));
            return;
        }
        if self.account.is_none() {
            self.pending_home = true;
            self.dialog = Dialog::Accounts;
            return;
        }
        self.install_selected(ctx, true);
    }

    fn install_selected(&mut self, ctx: &egui::Context, launch: bool) {
        if self.busy || self.playing {
            return;
        }
        let Some(spec) = self.selected_spec() else {
            return;
        };
        if launch && self.account.is_none() {
            self.pending_home = true;
            self.dialog = Dialog::Accounts;
            return;
        }
        let account = self
            .account
            .clone()
            .unwrap_or_else(|| Account::offline("Player"));
        let launcher = self.launcher.clone();
        let progress = self.progress(ctx);
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let memory = self.launcher.settings.memory_mb();
        let instance = match launcher.instance_for_spec(&spec) {
            Ok(instance) => instance,
            Err(error) => {
                self.notify(ctx, Message::error(format!("{error:#}")));
                return;
            }
        };
        self.last_instance = Some(instance.clone());
        self.busy = true;
        self.job = if launch {
            JobKind::Play
        } else {
            JobKind::Download
        };
        self.progress = None;
        self.stage = if launch {
            "Запуск"
        } else {
            "Загрузка"
        }
        .to_string();
        self.message = None;

        self.runtime.spawn(async move {
            let result = async {
                if launch {
                    let account = launcher.ensure_account(&account).await?;
                    let _ = tx.send(Event::AccountRefreshed(account.clone()));
                    let game = launcher
                        .play_instance(&instance, &account, memory, &progress)
                        .await?;
                    Ok::<Option<tokio::process::Child>, anyhow::Error>(Some(game.child))
                } else {
                    let installed = launcher.install_spec(&spec, instance, &progress).await?;
                    let _ = tx.send(Event::Installed(Box::new(installed)));
                    Ok(None)
                }
            }
            .await;
            match result {
                Ok(Some(mut child)) => {
                    let _ = tx.send(Event::Launched { pid: child.id() });
                    let code = child.wait().await.ok().and_then(|status| status.code());
                    let _ = tx.send(Event::Exited(code));
                }
                Ok(None) => {
                    let _ = tx.send(Event::Status("Версия готова к запуску".to_string()));
                    let _ = tx.send(Event::InstancesChanged);
                }
                Err(error) => {
                    let _ = tx.send(Event::Failed(format!("{error:#}")));
                }
            }
            ctx_clone.request_repaint();
        });
    }

    pub fn play_profile(&mut self, ctx: &egui::Context, instance: Instance) {
        self.install_instance(ctx, instance, true);
    }

    pub fn install_instance(&mut self, ctx: &egui::Context, instance: Instance, launch: bool) {
        if self.busy || self.playing {
            return;
        }
        if self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь установки модов"));
            return;
        }
        let account = match self.account.clone() {
            Some(account) => account,
            None if launch => {
                self.pending_play = Some(instance.clone());
                self.dialog = Dialog::Accounts;
                return;
            }
            None => Account::offline("Player"),
        };
        let launcher = self.launcher.clone();
        let progress = self.progress(ctx);
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let memory = self.launcher.settings.memory_mb();
        let spec = VersionSpec::new(
            instance.config.minecraft.clone(),
            instance.config.loader.as_ref().map(|loader| loader.kind),
        );
        self.last_instance = Some(instance.clone());
        self.busy = true;
        self.job = if launch {
            JobKind::Play
        } else {
            JobKind::Download
        };
        self.progress = None;
        self.stage = if launch {
            "Запуск"
        } else {
            "Загрузка"
        }
        .to_string();
        self.message = None;

        self.runtime.spawn(async move {
            if launch {
                let account = match launcher.ensure_account(&account).await {
                    Ok(account) => {
                        let _ = tx.send(Event::AccountRefreshed(account.clone()));
                        account
                    }
                    Err(error) => {
                        let _ = tx.send(Event::Failed(format!("{error:#}")));
                        ctx_clone.request_repaint();
                        return;
                    }
                };
                match launcher
                    .play_instance(&instance, &account, memory, &progress)
                    .await
                {
                    Ok(mut game) => {
                        let _ = tx.send(Event::InstancesChanged);
                        let _ = tx.send(Event::Launched {
                            pid: game.child.id(),
                        });
                        let code = game
                            .child
                            .wait()
                            .await
                            .ok()
                            .and_then(|status| status.code());
                        let _ = tx.send(Event::Exited(code));
                    }
                    Err(error) => {
                        let _ = tx.send(Event::Failed(format!("{error:#}")));
                    }
                }
            } else {
                match launcher.install_spec(&spec, instance, &progress).await {
                    Ok(installed) => {
                        let _ = tx.send(Event::Installed(Box::new(installed)));
                        let _ = tx.send(Event::InstancesChanged);
                    }
                    Err(error) => {
                        let _ = tx.send(Event::Failed(format!("{error:#}")));
                    }
                }
            }
            ctx_clone.request_repaint();
        });
    }

    pub fn resolve_build_input(&mut self, ctx: &egui::Context) {
        if self.build_busy || self.busy || self.playing || self.mods_busy {
            return;
        }
        let input = self.build_input.trim().to_string();
        if input.is_empty() && self.build_mode != BuildMode::Json {
            self.build_error = Some("Вставьте ссылку или выберите файл".to_string());
            return;
        }
        self.build_busy = true;
        self.build_error = None;
        self.build_preview = None;
        self.build_seq = self.build_seq.wrapping_add(1);
        let seq = self.build_seq;
        let launcher = self.launcher.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let mode = self.build_mode;
        let path = self.build_path.trim().to_string();
        self.runtime.spawn(async move {
            let result = async {
                let fetched = match mode {
                    BuildMode::Json => Launcher::parse_build_text(&input)?,
                    BuildMode::File => {
                        let source = BuildSource::local(PathBuf::from(&input));
                        launcher.fetch_build(&source).await?
                    }
                    BuildMode::Link => {
                        let mut source = BuildSource::from_input(&input)?;
                        if !path.is_empty() {
                            if let BuildSource::Github {
                                owner,
                                repo,
                                branch,
                                ..
                            } = source
                            {
                                source = BuildSource::Github {
                                    owner,
                                    repo,
                                    branch,
                                    path: Some(path.clone()),
                                };
                            }
                        }
                        launcher.fetch_build(&source).await?
                    }
                };
                let resolved = launcher.resolve_build(&fetched.spec).await?;
                Ok::<Box<BuildPreview>, anyhow::Error>(Box::new(BuildPreview { fetched, resolved }))
            }
            .await;
            let _ = tx.send(Event::BuildPreview(
                seq,
                result.map_err(|error| format!("{error:#}")),
            ));
            ctx_clone.request_repaint();
        });
    }

    /// Сбрасывает превью сборки и игнорирует результат уже идущей проверки.
    pub fn invalidate_build_preview(&mut self) {
        self.build_seq = self.build_seq.wrapping_add(1);
        self.build_busy = false;
        self.build_preview = None;
        self.build_error = None;
    }

    pub fn start_build_install(&mut self, ctx: &egui::Context, launch: bool) {
        if self.busy || self.playing || self.build_busy {
            return;
        }
        if self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь установки модов"));
            return;
        }
        if !launch {
            self.pending_build = false;
        }
        let Some(preview) = self.build_preview.clone() else {
            self.build_error = Some("Сначала проверьте сборку".to_string());
            return;
        };
        if launch && self.account.is_none() {
            self.pending_build = true;
            self.dialog = Dialog::Accounts;
            return;
        }
        let account = self
            .account
            .clone()
            .unwrap_or_else(|| Account::offline("Player"));
        let launcher = self.launcher.clone();
        let progress = self.progress(ctx);
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let memory = self.launcher.settings.memory_mb();
        let source = preview.fetched.source.clone();
        let spec = preview.fetched.spec.clone();
        self.busy = true;
        self.build_busy = true;
        self.job = JobKind::Build;
        self.progress = None;
        self.stage = "Сборка".to_string();
        self.message = None;

        self.runtime.spawn(async move {
            match launcher.install_build(&source, &spec, &progress).await {
                Ok((installed, _)) => {
                    let notify_installed = |tx: &Sender<Event>| {
                        let _ = tx.send(Event::Installed(Box::new(installed.clone())));
                        let _ = tx.send(Event::BuildInstalled(Ok(installed
                            .instance
                            .config
                            .name
                            .clone())));
                    };
                    if !launch {
                        notify_installed(&tx);
                    } else {
                        let account = match launcher.ensure_account(&account).await {
                            Ok(account) => {
                                let _ = tx.send(Event::AccountRefreshed(account.clone()));
                                account
                            }
                            Err(error) => {
                                notify_installed(&tx);
                                let _ = tx.send(Event::Failed(format!("{error:#}")));
                                ctx_clone.request_repaint();
                                return;
                            }
                        };
                        match launcher.launch(&installed, &account, memory).await {
                            Ok(mut game) => {
                                notify_installed(&tx);
                                let _ = tx.send(Event::Launched {
                                    pid: game.child.id(),
                                });
                                let code = game
                                    .child
                                    .wait()
                                    .await
                                    .ok()
                                    .and_then(|status| status.code());
                                let _ = tx.send(Event::Exited(code));
                            }
                            Err(error) => {
                                notify_installed(&tx);
                                let _ = tx.send(Event::Failed(format!("{error:#}")));
                            }
                        }
                    }
                }
                Err(error) => {
                    let _ = tx.send(Event::Failed(format!("{error:#}")));
                }
            }
            ctx_clone.request_repaint();
        });
    }

    pub fn update_build(&mut self, ctx: &egui::Context, instance: Instance) {
        if self.busy || self.playing || self.build_busy {
            return;
        }
        if self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь установки модов"));
            return;
        }
        let Some(source) = instance.config.source.clone() else {
            self.notify(ctx, Message::error("У сборки нет источника для обновления"));
            return;
        };
        let launcher = self.launcher.clone();
        let progress = self.progress(ctx);
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        self.busy = true;
        self.build_busy = true;
        self.job = JobKind::Build;
        self.progress = None;
        self.stage = "Обновление сборки".to_string();
        self.message = None;
        self.runtime.spawn(async move {
            let result = async {
                let fetched = launcher.fetch_build(&source).await?;
                let (installed, _) = launcher
                    .install_build(&source, &fetched.spec, &progress)
                    .await?;
                Ok::<Installed, anyhow::Error>(installed)
            }
            .await;
            match result {
                Ok(installed) => {
                    let _ = tx.send(Event::Installed(Box::new(installed.clone())));
                    let _ = tx.send(Event::BuildInstalled(Ok(installed.instance.config.name)));
                }
                Err(error) => {
                    let _ = tx.send(Event::Failed(format!("{error:#}")));
                }
            }
            ctx_clone.request_repaint();
        });
    }

    pub fn search_profile_mods(
        &mut self,
        ctx: &egui::Context,
        query: String,
        minecraft: String,
        loader: Option<LoaderKind>,
    ) {
        self.profile_search_seq = self.profile_search_seq.wrapping_add(1);
        let seq = self.profile_search_seq;
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        self.runtime.spawn(async move {
            let result = okruga_core::modrinth::search(&http, &query, &minecraft, loader, 12)
                .await
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(Event::ModSearch(seq, loader, result));
            ctx_clone.request_repaint();
        });
    }

    pub fn search_mods_tab(&mut self, ctx: &egui::Context) {
        self.mods_query_dirty_at = None;
        self.search_mods_page(ctx, false);
    }

    /// Живой поиск с задержкой после последнего символа.
    pub fn tick_mods_search(&mut self, ctx: &egui::Context) {
        if self.tab != Tab::Mods || self.mods_query_dirty_at.is_none() || !self.mods_enabled() {
            return;
        }
        let Some(at) = self.mods_query_dirty_at else {
            return;
        };
        let now = ctx.input(|input| input.time);
        if now - at < 0.45 {
            ctx.request_repaint_after(Duration::from_secs_f64(0.45 - (now - at)));
        } else {
            self.mods_query_dirty_at = None;
            self.search_mods_page(ctx, false);
        }
    }

    /// Магазин при первом открытии сам показывает популярные моды.
    pub fn ensure_mods_store(&mut self, ctx: &egui::Context) {
        if self.mods_store_started {
            return;
        }
        self.mods_store_started = true;
        self.load_mod_categories(ctx);
        self.search_mods_page(ctx, false);
    }

    pub fn reset_mods_store(&mut self, ctx: &egui::Context) {
        self.mods_results.clear();
        self.mods_total = 0;
        self.mods_loading = false;
        self.mods_loading_more = false;
        self.mods_error = None;
        self.mods_query_dirty_at = None;
        self.mods_store_started = false;
        self.ensure_mods_store(ctx);
    }

    pub fn load_more_mods(&mut self, ctx: &egui::Context) {
        if self.mods_loading || self.mods_loading_more {
            return;
        }
        if self.mods_results.len() >= self.mods_total {
            return;
        }
        self.search_mods_page(ctx, true);
    }

    fn load_mod_categories(&mut self, ctx: &egui::Context) {
        if self.mods_categories_loading || !self.mods_categories.is_empty() {
            return;
        }
        self.mods_categories_loading = true;
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        self.runtime.spawn(async move {
            let result = okruga_core::modrinth::categories(&http)
                .await
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(Event::ModsCategories(result));
            ctx_clone.request_repaint();
        });
    }

    fn search_mods_page(&mut self, ctx: &egui::Context, append: bool) {
        let Some(target) = self.mods_target() else {
            self.mods_error = Some("Нет профиля с загрузчиком".to_string());
            return;
        };
        let query = self.mods_query.trim().to_string();
        let offset = if append { self.mods_results.len() } else { 0 };
        if append {
            self.mods_loading_more = true;
        } else {
            self.mods_loading = true;
            self.mods_loading_more = false;
            self.mods_reset_scroll = true;
        }
        self.mods_error = None;
        self.mods_seq = self.mods_seq.wrapping_add(1);
        let seq = self.mods_seq;
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let minecraft = target.config.minecraft.clone();
        let loader = target.config.loader.as_ref().map(|loader| loader.kind);
        let sort = self.mods_sort;
        let categories: Vec<String> = self.mods_category.iter().cloned().collect();
        self.runtime.spawn(async move {
            let result = okruga_core::modrinth::search_page(
                &http,
                &okruga_core::modrinth::SearchRequest {
                    query: &query,
                    minecraft: &minecraft,
                    loader,
                    sort,
                    categories: &categories,
                    offset,
                    limit: 24,
                },
            )
            .await
            .map_err(|error| format!("{error:#}"));
            let _ = tx.send(Event::ModsSearch(seq, result));
            ctx_clone.request_repaint();
        });
    }

    /// Открывает подробную карточку мода и подгружает описание с версиями.
    pub fn open_mod_details(&mut self, ctx: &egui::Context, hit: SearchHit) {
        let mut hit = hit;
        if hit.title.is_empty() {
            hit.title = hit.slug.clone();
        }
        self.open_mod_details_slug(ctx, hit);
    }

    pub fn open_mod_details_slug(&mut self, ctx: &egui::Context, hit: SearchHit) {
        let Some(target) = self.mods_target() else {
            return;
        };
        self.dialog = Dialog::ModDetails;
        self.mod_details_hit = Some(hit.clone());
        self.mod_details = None;
        self.mod_details_versions.clear();
        self.mod_details_loading = true;
        self.mod_details_error = None;
        self.mod_details_seq = self.mod_details_seq.wrapping_add(1);
        let seq = self.mod_details_seq;
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let slug = hit.slug.clone();
        let minecraft = target.config.minecraft.clone();
        let loader = target.config.loader.as_ref().map(|loader| loader.kind);
        self.runtime.spawn(async move {
            let project = okruga_core::modrinth::project(&http, &slug);
            let versions =
                okruga_core::modrinth::project_versions(&http, &slug, &minecraft, loader);
            let (project, versions) = tokio::join!(project, versions);
            let result = match project {
                Ok(project) => Ok(Box::new(ModDetailsData {
                    project,
                    versions: versions.unwrap_or_default(),
                })),
                Err(error) => Err(format!("{error:#}")),
            };
            let _ = tx.send(Event::ModDetails(seq, result));
            ctx_clone.request_repaint();
        });
    }

    /// Ставит конкретную версию мода (кнопка в карточке).
    pub fn add_mod_version(&mut self, ctx: &egui::Context, version_id: String) {
        if self.busy || self.playing || self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь завершения игры/установки"));
            return;
        }
        let Some(target) = self.mods_target() else {
            return;
        };
        let Some(kind) = target.config.loader.as_ref().map(|loader| loader.kind) else {
            return;
        };
        self.mods_busy = true;
        self.mods_error = None;
        let install_now = self.base_installed(&target);
        let progress = self.progress(ctx);
        if install_now {
            self.busy = true;
            self.job = JobKind::Download;
            self.stage = "Скачивание модов".to_string();
            self.progress = None;
        }
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let launcher = self.launcher.clone();
        let minecraft = target.config.minecraft.clone();
        self.runtime.spawn(async move {
            let result = async {
                let group = okruga_core::modrinth::resolve_with_dependencies(
                    &http,
                    &version_id,
                    &minecraft,
                    Some(kind),
                )
                .await?;
                let mut instance = Instance::open(&target.dir)?;
                let selected_project = group
                    .first()
                    .map(|entry| entry.project.to_lowercase())
                    .unwrap_or_default();
                let replaced = instance
                    .config
                    .mods
                    .iter()
                    .any(|entry| entry.project.to_lowercase() == selected_project);
                let projects: HashSet<String> = group
                    .iter()
                    .map(|entry| entry.project.to_lowercase())
                    .collect();
                instance
                    .config
                    .mods
                    .retain(|entry| !projects.contains(&entry.project.to_lowercase()));
                let count = group.len();
                for entry in group {
                    instance.config.mods.push(entry);
                }
                instance.config.ready = false;
                launcher.save_instance(&instance)?;
                if install_now {
                    launcher.install_mods(&instance, &progress).await?;
                    instance.config.ready = true;
                    launcher.save_instance(&instance)?;
                }
                Ok::<String, anyhow::Error>(if replaced {
                    format!("Версия мода обновлена, файлов: {count}")
                } else {
                    format!("Добавлено модов: {count}")
                })
            }
            .await;
            let result = result.map_err(|error| format!("{error:#}"));
            let _ = tx.send(if install_now {
                Event::ModsInstalled(result)
            } else {
                Event::ModsAdded(result)
            });
            ctx_clone.request_repaint();
        });
    }

    /// Загружает иконку/скриншот Modrinth в фоне.
    pub fn request_mod_image(&mut self, ctx: &egui::Context, url: &str) {
        if !self.mod_icon_cache.request(url) {
            return;
        }
        let url = url.to_string();
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        self.runtime.spawn(async move {
            let result = http
                .get_bytes(&url)
                .await
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(Event::ModImage { url, result });
            ctx_clone.request_repaint();
        });
    }

    fn prune_mod_images(&mut self) {
        let mut keep: HashSet<String> = HashSet::new();
        for hit in &self.mods_results {
            if let Some(url) = &hit.icon_url {
                keep.insert(url.clone());
            }
            for url in &hit.gallery {
                keep.insert(url.clone());
            }
        }
        if let Some(hit) = &self.mod_details_hit {
            if let Some(url) = &hit.icon_url {
                keep.insert(url.clone());
            }
        }
        if let Some(project) = &self.mod_details {
            if let Some(url) = &project.icon_url {
                keep.insert(url.clone());
            }
            for item in &project.gallery {
                keep.insert(item.url.clone());
            }
        }
        self.mod_icon_cache.retain(|url| keep.contains(url));
    }

    pub fn add_mod(&mut self, ctx: &egui::Context, slug: String) {
        if self.busy || self.playing || self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь завершения игры/установки"));
            return;
        }
        let Some(target) = self.mods_target() else {
            return;
        };
        let Some(kind) = target.config.loader.as_ref().map(|loader| loader.kind) else {
            return;
        };
        self.mods_busy = true;
        self.mods_error = None;
        let install_now = self.base_installed(&target);
        let progress = self.progress(ctx);
        if install_now {
            self.busy = true;
            self.job = JobKind::Download;
            self.stage = "Скачивание модов".to_string();
            self.progress = None;
        }
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let launcher = self.launcher.clone();
        let minecraft = target.config.minecraft.clone();
        self.runtime.spawn(async move {
            let result = async {
                let selected =
                    okruga_core::modrinth::resolve_slug(&http, &slug, &minecraft, Some(kind))
                        .await?;
                let group = okruga_core::modrinth::resolve_with_dependencies(
                    &http,
                    &selected.version_id,
                    &minecraft,
                    Some(kind),
                )
                .await?;
                let mut instance = Instance::open(&target.dir)?;
                let mut seen: HashSet<String> = instance
                    .config
                    .mods
                    .iter()
                    .map(|entry| entry.project.to_lowercase())
                    .collect();
                for entry in group {
                    if seen.insert(entry.project.to_lowercase()) {
                        instance.config.mods.push(entry);
                    }
                }
                instance.config.ready = false;
                launcher.save_instance(&instance)?;
                if install_now {
                    launcher.install_mods(&instance, &progress).await?;
                    instance.config.ready = true;
                    launcher.save_instance(&instance)?;
                }
                Ok::<String, anyhow::Error>(if install_now {
                    format!("Мод добавлен и скачан: {}", instance.config.name)
                } else {
                    "Мод добавлен — файлы скачаются при запуске".to_string()
                })
            }
            .await;
            let result = result.map_err(|error| format!("{error:#}"));
            let _ = tx.send(if install_now {
                Event::ModsInstalled(result)
            } else {
                Event::ModsAdded(result)
            });
            ctx_clone.request_repaint();
        });
    }

    fn remove_mod_dialog(&mut self, ctx: &egui::Context, index: usize, name: String) {
        let mut confirm = false;
        let mut close = false;
        dialog_window(ctx, "Убрать мод", 430.0, |ui| {
            theme::title(ui, &name, 19.0);
            theme::label(
                ui,
                "Файл мода будет удалён из папки профиля. Это действие нельзя отменить.",
                11.5,
                theme::colors().muted,
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new(egui::RichText::new("Убрать")).fill(theme::colors().red))
                    .clicked()
                {
                    confirm = true;
                }
                if ui.button("Отмена").clicked() {
                    close = true;
                }
            });
        });
        if confirm {
            self.dialog = Dialog::None;
            self.remove_mod(ctx, index);
        } else if !close {
            self.dialog = Dialog::RemoveMod { index, name };
        }
    }

    pub fn remove_mod(&mut self, ctx: &egui::Context, index: usize) {
        if self.busy || self.playing || self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь завершения игры/установки"));
            return;
        }
        let Some(target) = self.mods_target() else {
            return;
        };
        let Ok(mut instance) = Instance::open(&target.dir) else {
            return;
        };
        if index >= instance.config.mods.len() {
            return;
        }
        let removed = instance.config.mods.remove(index);
        instance.config.ready = false;
        match self.launcher.save_instance(&instance) {
            Ok(()) => {
                if !removed.filename.is_empty() {
                    let _ = std::fs::remove_file(instance.mods_dir().join(&removed.filename));
                    let _ = std::fs::remove_file(
                        instance
                            .mods_dir()
                            .join(format!("{}.disabled", removed.filename)),
                    );
                    let _ = std::fs::remove_file(
                        instance
                            .mods_dir()
                            .join(&removed.filename)
                            .with_extension("old"),
                    );
                }
                self.refresh_instances();
                self.notify(ctx, Message::info(format!("Мод «{}» убран", removed.name)));
            }
            Err(error) => self.notify(ctx, Message::error(format!("{error:#}"))),
        }
    }

    pub fn toggle_mod(&mut self, ctx: &egui::Context, index: usize) {
        if self.busy || self.playing || self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь завершения игры/установки"));
            return;
        }
        let Some(target) = self.mods_target() else {
            return;
        };
        let Ok(mut instance) = Instance::open(&target.dir) else {
            return;
        };
        let Some(entry) = instance.config.mods.get(index) else {
            return;
        };
        let enabled = !entry.enabled;
        let filename = entry.filename.clone();
        let name = entry.name.clone();
        let dir = instance.mods_dir();
        let active = dir.join(&filename);
        let disabled = dir.join(format!("{filename}.disabled"));
        let mut moved = false;
        if enabled {
            if disabled.is_file() {
                if let Err(error) = std::fs::rename(&disabled, &active) {
                    self.notify(
                        ctx,
                        Message::error(format!("Не удалось включить мод «{name}»: {error}")),
                    );
                    return;
                }
                moved = true;
            }
        } else if active.is_file() {
            if let Err(error) = std::fs::rename(&active, &disabled) {
                self.notify(
                    ctx,
                    Message::error(format!("Не удалось выключить мод «{name}»: {error}")),
                );
                return;
            }
            moved = true;
        }
        if let Some(entry) = instance.config.mods.get_mut(index) {
            entry.enabled = enabled;
        }
        if let Err(error) = self.launcher.save_instance(&instance) {
            if moved {
                if enabled {
                    let _ = std::fs::rename(&active, &disabled);
                } else {
                    let _ = std::fs::rename(&disabled, &active);
                }
            }
            self.notify(ctx, Message::error(format!("{error:#}")));
            return;
        }
        self.refresh_instances();
        self.notify(
            ctx,
            Message::info(format!(
                "Мод «{name}» {}",
                if enabled {
                    "включён"
                } else {
                    "выключен"
                }
            )),
        );
    }

    pub fn update_mod(&mut self, ctx: &egui::Context, index: usize) {
        if self.busy || self.playing || self.mods_busy {
            self.notify(ctx, Message::error("Дождитесь завершения игры/установки"));
            return;
        }
        let Some(target) = self.mods_target() else {
            return;
        };
        let Ok(instance) = Instance::open(&target.dir) else {
            return;
        };
        let Some(entry) = instance.config.mods.get(index) else {
            return;
        };
        let project = entry.project.clone();
        let Some(kind) = instance.config.loader.as_ref().map(|loader| loader.kind) else {
            return;
        };
        if project.is_empty() {
            self.notify(
                ctx,
                Message::error("У мода нет проекта Modrinth для обновления"),
            );
            return;
        }
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let launcher = self.launcher.clone();
        let minecraft = instance.config.minecraft.clone();
        self.mods_busy = true;
        self.mods_error = None;
        let install_now = self.base_installed(&target);
        let progress = self.progress(ctx);
        if install_now {
            self.busy = true;
            self.job = JobKind::Download;
            self.stage = "Скачивание модов".to_string();
            self.progress = None;
        }
        self.runtime.spawn(async move {
            let result = async {
                let selected =
                    okruga_core::modrinth::resolve_slug(&http, &project, &minecraft, Some(kind))
                        .await?;
                let group = okruga_core::modrinth::resolve_with_dependencies(
                    &http,
                    &selected.version_id,
                    &minecraft,
                    Some(kind),
                )
                .await?;
                let mut instance = Instance::open(&instance.dir)?;
                let projects: HashSet<String> = group
                    .iter()
                    .map(|entry| entry.project.to_lowercase())
                    .collect();
                instance
                    .config
                    .mods
                    .retain(|entry| !projects.contains(&entry.project.to_lowercase()));
                for entry in group {
                    instance.config.mods.push(entry);
                }
                instance.config.ready = false;
                launcher.save_instance(&instance)?;
                if install_now {
                    launcher.install_mods(&instance, &progress).await?;
                    instance.config.ready = true;
                    launcher.save_instance(&instance)?;
                }
                Ok::<String, anyhow::Error>(format!("Мод «{project}» обновлён"))
            }
            .await;
            let result = result.map_err(|error| format!("{error:#}"));
            let _ = tx.send(if install_now {
                Event::ModsInstalled(result)
            } else {
                Event::ModsAdded(result)
            });
            ctx_clone.request_repaint();
        });
    }

    pub fn create_profile(&mut self, ctx: &egui::Context, form: &ProfileForm) {
        let spec = VersionSpec::new(form.minecraft.clone(), form.loader);
        let launcher = self.launcher.clone();
        self.busy = true;
        self.job = JobKind::Download;
        self.stage = "Создание профиля".to_string();
        self.progress = None;
        let progress = self.progress(ctx);
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        let name = form.name.clone();
        let loader_version = form.loader_version.clone();
        let optifine = form.optifine.clone();
        let mods: Vec<String> = form.selected.iter().map(|(slug, _)| slug.clone()).collect();
        self.runtime.spawn(async move {
            match launcher
                .create_profile(
                    &name,
                    &spec,
                    loader_version.as_deref(),
                    optifine.as_deref(),
                    &mods,
                    &progress,
                )
                .await
            {
                Ok(instance) => {
                    let _ = tx.send(Event::ProfileCreated(Ok(instance)));
                }
                Err(error) => {
                    let _ = tx.send(Event::ProfileCreated(Err(format!("{error:#}"))));
                }
            }
            ctx_clone.request_repaint();
        });
    }

    pub fn save_profile_edit(
        &mut self,
        ctx: &egui::Context,
        mut instance: Instance,
        form: &ProfileForm,
    ) -> bool {
        if self.busy || self.playing || self.mods_busy {
            self.notify(
                ctx,
                Message::error("Нельзя менять профиль, пока идёт установка или запущена игра"),
            );
            return false;
        }
        let name = form.name.trim();
        if name.is_empty() || name.chars().count() > 32 {
            self.notify(ctx, Message::error("Имя профиля: 1–32 символа"));
            return false;
        }
        let mods_changed = instance.config.mods != form.mods;
        let optifine_changed = instance.config.optifine != form.optifine;
        let loader_version_changed = instance
            .config
            .loader
            .as_ref()
            .map(|loader| Some(loader.version.as_str()) != form.loader_version.as_deref())
            .unwrap_or(false);
        instance.config.name = name.to_string();
        instance.config.mods = form.mods.clone();
        instance.config.optifine = form.optifine.clone();
        if loader_version_changed {
            if let (Some(loader), Some(version)) = (
                instance.config.loader.as_mut(),
                form.loader_version.as_deref(),
            ) {
                loader.version = version.to_string();
            }
        }
        if mods_changed || optifine_changed || loader_version_changed {
            instance.config.ready = false;
        }
        match instance.save() {
            Ok(()) => {
                self.dialog = Dialog::None;
                self.refresh_instances();
                self.notify(ctx, Message::info("Профиль сохранён"));
                true
            }
            Err(error) => {
                self.notify(ctx, Message::error(format!("{error:#}")));
                false
            }
        }
    }

    pub fn delete_profile(&mut self, ctx: &egui::Context, instance: Instance) {
        if self.busy || self.playing || self.mods_busy {
            self.notify(
                ctx,
                Message::error("Нельзя удалять профиль, пока игра запущена или идёт установка"),
            );
            self.dialog = Dialog::None;
            return;
        }
        let removed_dir = instance.dir.clone();
        match self.launcher.remove_instance(&instance) {
            Ok(()) => {
                self.dialog = Dialog::None;
                self.refresh_instances();
                if self
                    .last_instance
                    .as_ref()
                    .map(|current| current.dir == removed_dir)
                    .unwrap_or(false)
                {
                    self.last_instance = self.last_played.clone();
                }
                if self
                    .installed
                    .as_ref()
                    .map(|installed| installed.instance.dir == removed_dir)
                    .unwrap_or(false)
                {
                    self.installed = None;
                }
                self.notify(ctx, Message::info("Профиль удалён"));
            }
            Err(error) => self.notify(ctx, Message::error(format!("{error:#}"))),
        }
    }

    pub fn save_settings(&mut self, ctx: &egui::Context) -> bool {
        if self.busy || self.playing || self.mods_busy {
            self.notify(
                ctx,
                Message::error("Нельзя менять папку/Java, пока игра запущена или идёт установка"),
            );
            return false;
        }
        let path = optional(&self.draft.game_dir).map(PathBuf::from);
        let path = match path {
            Some(path) => {
                let path = if path.is_absolute() {
                    path
                } else {
                    self.launcher.paths.root.join(path)
                };
                match validate_game_dir(&path) {
                    Ok(path) => Some(path),
                    Err(error) => {
                        self.notify(ctx, Message::error(format!("{error:#}")));
                        return false;
                    }
                }
            }
            None => None,
        };
        if let Some(java) = optional(&self.draft.java_path) {
            let path = match resolve_java_path(&self.launcher.paths.root, &java) {
                Ok(path) => path,
                Err(error) => {
                    self.notify(ctx, Message::error(error));
                    return false;
                }
            };
            self.draft.java_path = path.display().to_string();
        }
        self.draft.game_dir = path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let old_game_dir = self.launcher.game_dir();
        let old_java_path = self.launcher.settings.java_path.clone();
        let old_update_repo = self.launcher.settings.update_repo.clone();
        self.draft.apply_to(&mut self.launcher.settings);
        match self.launcher.save_settings() {
            Ok(()) => {
                let game_changed = self.launcher.game_dir() != old_game_dir;
                let java_changed = self.launcher.settings.java_path != old_java_path;
                let update_changed = self.launcher.settings.update_repo != old_update_repo;
                self.launcher.reload_settings();
                if game_changed {
                    self.refresh_instances();
                    self.installed = None;
                    self.last_instance = self.last_played.clone();
                }
                if java_changed || game_changed {
                    self.java = None;
                    self.discover_java(ctx);
                }
                if update_changed {
                    self.update_checked = false;
                    self.check_update(ctx);
                }
                self.notify(ctx, Message::info("Настройки сохранены"));
                true
            }
            Err(error) => {
                self.notify(ctx, Message::error(format!("{error:#}")));
                false
            }
        }
    }

    pub fn set_appearance(&mut self, ctx: &egui::Context, theme: &str, animate: bool) {
        let mut settings = self.launcher.settings.clone();
        settings.theme = theme.to_string();
        settings.animations = animate;
        match settings.save(&self.launcher.paths.settings_file()) {
            Ok(()) => {
                self.launcher.settings = settings;
                theme::apply(ctx, theme);
            }
            Err(error) => self.notify(ctx, Message::error(format!("{error:#}"))),
        }
    }

    pub fn test_game_dir(&mut self, ctx: &egui::Context) {
        let path = optional(&self.draft.game_dir).map(PathBuf::from);
        let path = match path {
            Some(path) if path.is_absolute() => path,
            Some(path) => self.launcher.paths.root.join(path),
            None => self.launcher.game_dir(),
        };
        match validate_game_dir(&path) {
            Ok(path) => self.notify(
                ctx,
                Message::info(format!("Папка доступна для записи: {}", path.display())),
            ),
            Err(error) => self.notify(ctx, Message::error(format!("{error:#}"))),
        }
    }

    pub fn select_account(&mut self, id: &str) {
        let Some(account) = self.accounts.get(id).cloned() else {
            return;
        };
        self.account = Some(account);
        self.launcher.settings.last_account = Some(id.to_string());
        let _ = self.launcher.save_settings();
    }

    pub fn add_offline(&mut self, ctx: &egui::Context, name: &str) {
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > 16
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.notify(
                ctx,
                Message::error("Ник: 1–16 символов, латиница, цифры и подчёркивание"),
            );
            return;
        }
        let account = Account::offline(name);
        match self.accounts.add(account.clone()) {
            Ok(()) => {
                self.select_account(&account.id);
                self.dialog = Dialog::None;
                self.notify(
                    ctx,
                    Message::info(format!("Профиль {} добавлен", account.name)),
                );
                self.continue_pending(ctx);
            }
            Err(error) => self.notify(ctx, Message::error(format!("{error:#}"))),
        }
    }

    fn continue_pending(&mut self, ctx: &egui::Context) {
        if let Some(instance) = self.pending_play.take() {
            self.play_profile(ctx, instance);
        } else if self.pending_home {
            self.pending_home = false;
            self.start_play(ctx);
        } else if self.pending_build {
            self.pending_build = false;
            self.start_build_install(ctx, true);
        }
    }

    pub fn remove_account(&mut self, ctx: &egui::Context, id: &str) {
        if let Err(error) = self.accounts.remove(id) {
            self.notify(ctx, Message::error(format!("{error:#}")));
            return;
        }
        if self.account.as_ref().map(|account| account.id.as_str()) == Some(id) {
            self.account = self.accounts.selected(None).cloned();
            self.launcher.settings.last_account =
                self.account.as_ref().map(|account| account.id.clone());
            let _ = self.launcher.save_settings();
        }
        self.dialog = Dialog::None;
        self.notify(ctx, Message::info("Аккаунт удалён"));
    }

    pub fn start_login(&mut self, ctx: &egui::Context, provider: AuthProvider) {
        let client_id = match provider {
            AuthProvider::Microsoft => self.draft.microsoft_client_id.trim().to_string(),
            AuthProvider::Ely => self.draft.ely_client_id.trim().to_string(),
        };
        if client_id.is_empty() {
            self.notify(
                ctx,
                Message::error(format!(
                    "Укажите client id для {} в настройках аккаунтов",
                    provider.label()
                )),
            );
            return;
        }
        match provider {
            AuthProvider::Microsoft => {
                self.launcher.settings.microsoft_client_id = client_id.clone()
            }
            AuthProvider::Ely => self.launcher.settings.ely_client_id = client_id.clone(),
        }
        let _ = self.launcher.save_settings();
        self.auth_seq = self.auth_seq.wrapping_add(1);
        let seq = self.auth_seq;
        self.dialog = Dialog::Auth {
            provider,
            code: None,
            error: None,
        };
        let http = self.launcher.http.clone();
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        self.runtime.spawn(async move {
            let code_tx = tx.clone();
            let code_ctx = ctx_clone.clone();
            let callback = move |code: &okruga_core::auth::microsoft::DeviceCode| {
                let _ = code_tx.send(Event::AuthCode(seq, code.clone()));
                code_ctx.request_repaint();
            };
            let result = match provider {
                AuthProvider::Microsoft => {
                    okruga_core::auth::microsoft::login(&http, &client_id, callback).await
                }
                AuthProvider::Ely => {
                    okruga_core::auth::ely::login(&http, &client_id, callback).await
                }
            };
            let _ = tx.send(Event::AuthResult(
                seq,
                result.map_err(|error| format!("{error:#}")),
            ));
            ctx_clone.request_repaint();
        });
    }

    pub fn log_path(&self) -> PathBuf {
        if let Some(instance) = &self.last_instance {
            return instance.log_file();
        }
        if let Some(installed) = &self.installed {
            return installed.instance.log_file();
        }
        let game = self.launcher.game_dir();
        self.profiles
            .first()
            .map(|instance| instance.log_file())
            .unwrap_or_else(|| game.join("logs").join("latest.log"))
    }

    pub fn refresh_logs_at(&mut self, path: &Path, force: bool) {
        let now = now_ms();
        let same_path = self.last_log_path == path;
        if same_path && !force && now.saturating_sub(self.last_log_read_ms) < 1000 {
            return;
        }
        self.last_log_read_ms = now;
        self.last_log_path = path.to_path_buf();
        match self.log_tail.read(path, force || !same_path) {
            Ok(update) => {
                if update.reset {
                    self.logs.clear();
                }
                if !update.lines.is_empty() {
                    self.logs.extend(update.lines);
                    let excess = self.logs.len().saturating_sub(2500);
                    if excess > 0 {
                        self.logs.drain(0..excess);
                    }
                }
            }
            Err(_) => {
                self.logs.clear();
                self.log_tail.clear();
            }
        }
    }

    pub fn open_path(path: &Path) {
        // Папки профиля/версий/логов могут ещё не существовать до первого
        // запуска — создаём, иначе Explorer откроет не то или покажет ошибку.
        let _ = std::fs::create_dir_all(path);
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("explorer").arg(path).spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("xdg-open").arg(path).spawn();
        }
    }

    fn persist_window_size(&mut self) {
        if let Some((width, height)) = self.last_viewport {
            if width >= 980 && height >= 600 {
                self.launcher.settings.window_width = width;
                self.launcher.settings.window_height = height;
                let _ = self.launcher.save_settings();
            }
        }
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Releases(result) => match result {
                    Ok(releases) => {
                        let preferred = releases.first().cloned();
                        if let Some(first) = preferred {
                            if self.selected_mc.is_none() {
                                self.selected_mc = Some(first.clone());
                                self.load_loaders(ctx, first);
                            } else if let Some(selected) = &self.selected_mc {
                                if !self.loader_cache.contains_key(selected) {
                                    self.load_loaders(ctx, selected.clone());
                                }
                            }
                        }
                        self.releases = releases;
                        self.releases_error = None;
                        self.maybe_autoplay(ctx);
                    }
                    Err(error) => self.releases_error = Some(error),
                },
                Event::LoaderChecked(mc, kind, result) => {
                    if let Some(cache) = self.loader_cache.get_mut(&mc) {
                        cache.insert(kind, result);
                    }
                }
                Event::OptiIndex(rows) => {
                    self.opti_loading = false;
                    self.opti_failed = rows.is_none();
                    self.opti = rows;
                }
                Event::Progress(update) => {
                    if !update.label.is_empty() {
                        self.stage = update.label.clone();
                    }
                    self.progress = Some(update);
                }
                Event::Installed(installed) => {
                    let imported = self.tab == Tab::Builds && self.job == JobKind::Build;
                    if imported {
                        self.select_library_profile(&installed.instance);
                        self.set_tab(ctx, Tab::Profiles);
                    }
                    self.java = Some(installed.java.clone());
                    self.last_instance = Some(installed.instance.clone());
                    self.installed = Some(*installed);
                    self.refresh_instances();
                    self.busy = false;
                    self.job = JobKind::None;
                    self.stage.clear();
                    self.progress = None;
                }
                Event::Launched { pid } => {
                    self.busy = false;
                    self.playing = true;
                    self.job = JobKind::Play;
                    self.stage = "Игра запущена".to_string();
                    self.progress = None;
                    self.refresh_instances();
                    self.notify(
                        ctx,
                        Message::info(format!(
                            "Minecraft запущен{}",
                            pid.map(|id| format!(" · PID {id}")).unwrap_or_default()
                        )),
                    );
                    if self.launcher.settings.close_on_launch {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Event::Exited(code) => {
                    self.busy = false;
                    self.playing = false;
                    self.job = JobKind::None;
                    self.stage.clear();
                    self.progress = None;
                    if let Some(code) = code.filter(|code| *code != 0) {
                        let log = crash_log_source(&self.log_path());
                        let tail = crash_tail(&log);
                        self.dialog = Dialog::Crash { code, log, tail };
                    } else {
                        self.notify(
                            ctx,
                            Message::info(match code {
                                Some(code) => format!("Minecraft завершился с кодом {code}"),
                                None => "Minecraft завершился".to_string(),
                            }),
                        );
                    }
                }
                Event::Failed(error) => {
                    self.busy = false;
                    self.playing = false;
                    self.job = JobKind::None;
                    self.progress = None;
                    self.stage.clear();
                    self.build_busy = false;
                    self.mods_busy = false;
                    self.refresh_instances();
                    if error.contains("отменена") {
                        self.notify(
                            ctx,
                            Message::info(
                                "Операция отменена. Нажмите «Играть» ещё раз, чтобы продолжить установку."
                                    .to_string(),
                            ),
                        );
                    } else {
                        self.notify(
                            ctx,
                            Message::error(format!(
                                "{error}\nУстановка могла остановиться на модах — нажмите «Играть» ещё раз, чтобы докачать."
                            )),
                        );
                    }
                    if let Dialog::Profile(form) = &mut self.dialog {
                        form.busy = false;
                    }
                }
                Event::Status(text) => self.notify(ctx, Message::info(text)),
                Event::ModSearch(seq, loader, result) => {
                    if let Dialog::Profile(form) = &mut self.dialog {
                        if seq != self.profile_search_seq || form.loader != loader {
                            continue;
                        }
                        form.search_loading = false;
                        match result {
                            Ok(hits) => {
                                form.search_results = hits;
                                form.search_error = None;
                            }
                            Err(error) => {
                                form.search_results.clear();
                                form.search_error = Some(error);
                            }
                        }
                    }
                }
                Event::ModsSearch(seq, result) => {
                    if seq != self.mods_seq {
                        continue;
                    }
                    self.mods_loading = false;
                    self.mods_loading_more = false;
                    match result {
                        Ok(page) => {
                            if page.offset == 0 {
                                self.mods_results = page.hits;
                            } else {
                                self.mods_results.extend(page.hits);
                            }
                            self.mods_total = page.total_hits;
                            self.mods_error = None;
                            self.prune_mod_images();
                        }
                        Err(error) => {
                            if self.mods_results.is_empty() {
                                self.mods_error = Some(error);
                            } else {
                                self.notify(ctx, Message::error(error));
                            }
                        }
                    }
                }
                Event::ModsCategories(result) => {
                    self.mods_categories_loading = false;
                    match result {
                        Ok(tags) if !tags.is_empty() => self.mods_categories = tags,
                        _ => {
                            self.mods_categories = okruga_core::modrinth::default_categories();
                        }
                    }
                }
                Event::ModDetails(seq, result) => {
                    if seq != self.mod_details_seq {
                        continue;
                    }
                    self.mod_details_loading = false;
                    match result {
                        Ok(data) => {
                            let data = *data;
                            self.mod_details = Some(data.project);
                            self.mod_details_versions = data.versions;
                            self.mod_details_error = None;
                            self.prune_mod_images();
                        }
                        Err(error) => {
                            self.mod_details = None;
                            self.mod_details_versions.clear();
                            self.mod_details_error = Some(error);
                        }
                    }
                }
                Event::ModImage { url, result } => match result {
                    Ok(bytes) => {
                        self.mod_icon_cache.insert(ctx, &url, &bytes);
                    }
                    Err(_) => self.mod_icon_cache.mark_failed(&url),
                },
                Event::ModsAdded(result) => {
                    self.mods_busy = false;
                    self.refresh_instances();
                    match result {
                        Ok(text) => self.notify(ctx, Message::info(text)),
                        Err(error) => self.notify(ctx, Message::error(error)),
                    }
                }
                Event::ModsInstalled(result) => {
                    self.mods_busy = false;
                    self.busy = false;
                    self.job = JobKind::None;
                    self.stage.clear();
                    self.progress = None;
                    self.refresh_instances();
                    match result {
                        Ok(text) => self.notify(ctx, Message::info(text)),
                        Err(error) if error.contains("отменена") => self.notify(
                            ctx,
                            Message::info(
                                "Операция отменена. Нажмите «Играть» ещё раз, чтобы продолжить установку."
                                    .to_string(),
                            ),
                        ),
                        Err(error) => self.notify(ctx, Message::error(error)),
                    }
                }
                Event::BuildPreview(seq, result) => {
                    if seq == self.build_seq {
                        self.build_busy = false;
                        match result {
                            Ok(preview) => {
                                self.build_preview = Some(*preview);
                                self.build_error = None;
                            }
                            Err(error) => {
                                self.build_preview = None;
                                self.build_error = Some(error);
                            }
                        }
                    }
                }
                Event::BuildInstalled(result) => {
                    self.build_busy = false;
                    match result {
                        Ok(name) => {
                            self.notify(ctx, Message::info(format!("Сборка «{name}» установлена")))
                        }
                        Err(error) => self.notify(ctx, Message::error(error)),
                    }
                }
                Event::JavaFound(java) => {
                    self.java = java;
                    self.java_loading = false;
                }
                Event::AuthCode(seq, code) => {
                    if seq == self.auth_seq {
                        if let Dialog::Auth {
                            code: current,
                            error,
                            ..
                        } = &mut self.dialog
                        {
                            *current = Some(code);
                            *error = None;
                        }
                    }
                }
                Event::AuthResult(seq, result) if seq == self.auth_seq => match result {
                    Ok(account) => {
                        let name = account.name.clone();
                        if let Err(error) = self.accounts.add(account.clone()) {
                            self.notify(ctx, Message::error(format!("{error:#}")));
                        } else {
                            self.select_account(&account.id);
                            self.dialog = Dialog::None;
                            self.notify(ctx, Message::info(format!("Вход выполнен: {name}")));
                            self.continue_pending(ctx);
                        }
                    }
                    Err(error) => {
                        if let Dialog::Auth {
                            error: slot, code, ..
                        } = &mut self.dialog
                        {
                            *slot = Some(error);
                            *code = None;
                        } else {
                            self.notify(ctx, Message::error(error));
                        }
                    }
                },
                Event::AuthResult(_, _) => {}
                Event::AccountRefreshed(account) => {
                    if let Err(error) = self.accounts.add(account.clone()) {
                        self.notify(ctx, Message::error(format!("{error:#}")));
                    }
                    if self.account.as_ref().map(|current| current.id.as_str())
                        == Some(account.id.as_str())
                    {
                        self.account = Some(account);
                    }
                }
                Event::ProfileCreated(result) => {
                    self.busy = false;
                    self.job = JobKind::None;
                    self.stage.clear();
                    self.progress = None;
                    match result {
                        Ok(instance) => {
                            self.select_library_profile(&instance);
                            if matches!(self.dialog, Dialog::Profile(_)) {
                                self.dialog = Dialog::None;
                            }
                            self.refresh_instances();
                            self.notify(ctx, Message::info("Профиль создан"));
                        }
                        Err(error) => {
                            if let Dialog::Profile(form) = &mut self.dialog {
                                form.busy = false;
                            }
                            let cancelled = error.contains("отменена");
                            if cancelled {
                                self.refresh_instances();
                                self.notify(
                                    ctx,
                                    Message::info("Создание профиля отменено".to_string()),
                                );
                            } else {
                                self.notify(ctx, Message::error(error));
                            }
                        }
                    }
                }
                Event::UpdateAvailable(info) => self.update = info,
                Event::InstancesChanged => self.refresh_instances(),
            }
        }
    }

    fn maybe_autoplay(&mut self, ctx: &egui::Context) {
        if self.autoplay_done {
            return;
        }
        if self.autoplay && self.selected_spec().is_some() {
            self.autoplay_done = true;
            self.start_play(ctx);
        }
    }

    fn open_catalog(&mut self, ctx: &egui::Context) {
        let target = (self.tab == Tab::Profiles)
            .then(|| self.library_profile())
            .flatten()
            .filter(Self::instance_has_mods);
        self.set_tab(ctx, Tab::Mods);
        self.mods_view = ModsView::Store;
        if let Some(profile) = target {
            if self.mods_slug.as_ref() != Some(&profile.config.slug) {
                self.mods_slug = Some(profile.config.slug);
                self.reset_mods_store(ctx);
            }
        }
    }

    fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        let (home, profiles, settings, mods, builds, play, accounts) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::F1),
                input.key_pressed(egui::Key::F2),
                input.key_pressed(egui::Key::F3),
                input.key_pressed(egui::Key::F4),
                input.key_pressed(egui::Key::F7),
                input.key_pressed(egui::Key::F5),
                input.key_pressed(egui::Key::F6),
            )
        });
        if home {
            self.set_tab(ctx, Tab::Home);
        }
        if ctx.input(|input| input.modifiers.command && input.key_pressed(egui::Key::F)) {
            self.open_catalog(ctx);
            self.mods_focus_search = true;
        }
        if profiles {
            self.set_tab(ctx, Tab::Profiles);
        }
        if settings {
            self.set_tab(ctx, Tab::Settings);
        }
        if mods {
            self.open_catalog(ctx);
        }
        if builds {
            self.set_tab(ctx, Tab::Builds);
        }
        if play {
            match self.tab {
                Tab::Home => self.start_play(ctx),
                Tab::Profiles => {
                    if let Some(instance) = self.library_profile() {
                        self.play_profile(ctx, instance);
                    }
                }
                _ => {}
            }
        }
        if accounts {
            self.dialog = Dialog::Accounts;
        }
    }

    fn job_bar(&mut self, ctx: &egui::Context) {
        if !self.busy && !self.playing {
            return;
        }
        egui::TopBottomPanel::bottom("job-bar")
            .exact_height(64.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::colors().surface)
                    .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
                    .inner_margin(egui::Margin::symmetric(18, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.playing {
                        theme::status_dot(ui, theme::colors().green, "Игра запущена");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::label(
                                ui,
                                "Minecraft работает в отдельном окне",
                                10.5,
                                theme::colors().faint,
                            );
                        });
                    } else {
                        ui.allocate_ui(
                            egui::vec2((ui.available_width() - 112.0).max(200.0), 48.0),
                            |ui| {
                                if let Some(progress) = &self.progress {
                                    let fraction = if progress.total > 0 {
                                        progress.done as f32 / progress.total as f32
                                    } else {
                                        0.0
                                    };
                                    let detail = if progress.total > 0 {
                                        format!(
                                            "{:>5.1}% · {:.1} / {:.1} МБ",
                                            fraction * 100.0,
                                            progress.done as f64 / 1048576.0,
                                            progress.total as f64 / 1048576.0
                                        )
                                    } else {
                                        "подготовка…".to_string()
                                    };
                                    theme::progress(ui, fraction, &self.stage, &detail);
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        theme::label(ui, &self.stage, 11.0, theme::colors().muted);
                                    });
                                }
                            },
                        );
                        if self.busy {
                            ui.add_space(6.0);
                            if theme::secondary_button(ui, "Отмена", true).clicked() {
                                if let Some(progress) = &self.active_progress {
                                    progress.cancel();
                                }
                                self.stage = "Отмена…".to_string();
                            }
                        }
                    }
                });
            });
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(theme::colors().surface)
                    .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    use theme::icons;
                    theme::brand(ui);
                    ui.add_space(8.);
                    for (tab, art) in [
                        (Tab::Profiles, icons::Art::Library),
                        (Tab::Home, icons::Art::Blocks),
                        (Tab::Mods, icons::Art::Potion),
                        (Tab::Settings, icons::Art::Settings),
                    ] {
                        let selected =
                            self.tab == tab || (tab == Tab::Profiles && self.tab == Tab::Builds);
                        if icons::tab(ui, art, tab.label(), selected) {
                            if tab == Tab::Mods {
                                self.open_catalog(ctx);
                            } else {
                                self.set_tab(ctx, tab);
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let account = self
                            .account
                            .as_ref()
                            .map(|account| account.name.as_str())
                            .unwrap_or("Войти");
                        let label = shorten(account, 18);
                        if theme::chip(ui, &label, false, true).clicked() {
                            self.dialog = Dialog::Accounts;
                        }
                        if let Some(update) = &self.update {
                            if ui
                                .link("Есть обновление")
                                .on_hover_text(&update.version)
                                .clicked()
                            {
                                let _ = webbrowser::open(&update.url);
                            }
                        }
                    });
                });
            });
    }

    fn content(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::colors().bg)
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                match self.tab {
                    Tab::Home => views::home(self, ui),
                    Tab::Profiles => views::profiles(self, ui),
                    Tab::Mods => views::mods(self, ui),
                    Tab::Builds => {
                        egui::ScrollArea::vertical()
                            .id_salt("import")
                            .show(ui, |ui| views::builds(self, ui));
                    }
                    Tab::Settings => views::settings(self, ui),
                }
                if let Some(message) = &self.message {
                    if views::toast(ui, message) {
                        self.message = None;
                    }
                }
            });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let dialog = std::mem::replace(&mut self.dialog, Dialog::None);
        match dialog {
            Dialog::None => {}
            Dialog::Accounts => self.accounts_dialog(ctx),
            Dialog::Offline => self.offline_dialog(ctx),
            Dialog::Auth {
                provider,
                code,
                error,
            } => self.auth_dialog(ctx, provider, code, error),
            Dialog::DeleteAccount(id) => self.delete_account_dialog(ctx, id),
            Dialog::Profile(form) => self.profile_dialog(ctx, form),
            Dialog::ModDetails => self.mod_details_dialog(ctx),
            Dialog::RemoveMod { index, name } => self.remove_mod_dialog(ctx, index, name),
            Dialog::DeleteProfile(instance) => self.delete_dialog(ctx, instance),
            Dialog::Crash { code, log, tail } => self.crash_dialog(ctx, code, log, &tail),
        }
    }

    fn accounts_dialog(&mut self, ctx: &egui::Context) {
        let mut select = None;
        let mut remove = None;
        let mut offline = false;
        let mut close = false;
        let outside = dialog_window(ctx, "Аккаунты", 450.0, |ui| {
            theme::label(ui, "ОФЛАЙН-ВХОД", 9.5, theme::colors().faint);
            theme::label(
                ui,
                "Ник и UUID создаются локально и хранятся только на этом компьютере.",
                11.0,
                theme::colors().muted,
            );
            ui.add_space(6.0);
            for account in self.accounts.accounts() {
                let selected = self
                    .account
                    .as_ref()
                    .map(|current| current.id == account.id)
                    .unwrap_or(false);
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 60.0),
                    egui::Sense::click(),
                );
                let hover = ui.ctx().animate_bool_with_time(
                    egui::Id::new(("account-hover", &account.id)),
                    response.hovered(),
                    0.12,
                );
                let painter = ui.painter();
                let fill = if selected {
                    theme::colors().accent_dim
                } else if hover > 0.01 {
                    theme::colors().surface
                } else {
                    egui::Color32::TRANSPARENT
                };
                painter.rect_filled(rect, egui::CornerRadius::same(10), fill);
                if selected {
                    painter.rect_stroke(
                        rect,
                        egui::CornerRadius::same(10),
                        egui::Stroke::new(1.0_f32, theme::colors().accent),
                        egui::StrokeKind::Inside,
                    );
                }
                let avatar = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + 34.0, rect.center().y),
                    egui::vec2(36.0, 36.0),
                );
                painter.circle_filled(avatar.center(), 18.0, theme::colors().accent_dim);
                painter.text(
                    avatar.center(),
                    egui::Align2::CENTER_CENTER,
                    account
                        .name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string(),
                    theme::proportional(15.0),
                    theme::colors().text,
                );
                painter.text(
                    egui::pos2(rect.left() + 62.0, rect.center().y - 8.0),
                    egui::Align2::LEFT_CENTER,
                    &account.name,
                    theme::proportional(14.0),
                    theme::colors().text,
                );
                painter.text(
                    egui::pos2(rect.left() + 62.0, rect.center().y + 10.0),
                    egui::Align2::LEFT_CENTER,
                    format!(
                        "{} · {}",
                        account.kind.label(),
                        &account.uuid[..8.min(account.uuid.len())]
                    ),
                    theme::proportional(10.5),
                    theme::colors().muted,
                );
                let trash_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 24.0, rect.center().y),
                    egui::vec2(30.0, 30.0),
                );
                let trash = ui.interact(
                    trash_rect,
                    egui::Id::new(("remove-account", &account.id)),
                    egui::Sense::click(),
                );
                theme::icon(
                    ui.painter(),
                    trash_rect.shrink(3.0),
                    Icon::Trash,
                    if trash.hovered() {
                        theme::colors().red
                    } else {
                        theme::colors().muted
                    },
                );
                if selected {
                    let check = egui::Rect::from_center_size(
                        egui::pos2(rect.right() - 62.0, rect.center().y),
                        egui::Vec2::splat(24.0),
                    );
                    theme::icon(ui.painter(), check, Icon::Check, theme::colors().accent);
                }
                let trash = trash.on_hover_text("Удалить аккаунт");
                if trash.clicked() {
                    remove = Some(account.id.clone());
                }
                if response.clicked() {
                    select = Some(account.id.clone());
                }
            }
            if self.accounts.accounts().is_empty() {
                theme::surface().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    theme::label(
                        ui,
                        "Пока нет ни одного аккаунта",
                        12.0,
                        theme::colors().muted,
                    );
                });
            }
            ui.add_space(6.0);
            theme::divider(ui);
            ui.add_space(4.0);
            theme::label(
                ui,
                if self.accounts.tokens_secure() && cfg!(windows) {
                    "Токены Microsoft/Ely.by хранятся в защищённом хранилище Windows (Credential Manager), не в accounts.json."
                } else if cfg!(windows) {
                    "Хранилище Windows сейчас недоступно: токены Microsoft/Ely.by лежат в accounts.json."
                } else {
                    "Системное хранилище паролей недоступно на этой ОС: токены Microsoft/Ely.by лежат в accounts.json."
                },
                9.5,
                theme::colors().faint,
            );
            ui.add_space(4.0);
            if theme::primary_button(ui, "Добавить офлайн-профиль", true, Some(Icon::Plus))
                .clicked()
            {
                offline = true;
            }
            ui.add_space(2.0);
            if theme::secondary_button(ui, "Закрыть", true).clicked() {
                close = true;
            }
        });
        if let Some(id) = select {
            self.select_account(&id);
            let pending = self.pending_play.is_some() || self.pending_home || self.pending_build;
            if pending {
                self.dialog = Dialog::None;
                self.continue_pending(ctx);
                return;
            }
        }
        if let Some(id) = remove {
            self.dialog = Dialog::DeleteAccount(id);
        } else if offline {
            self.offline_name.clear();
            self.dialog = Dialog::Offline;
        } else if !close && !outside {
            self.dialog = Dialog::Accounts;
        } else {
            self.pending_play = None;
            self.pending_home = false;
            self.pending_build = false;
        }
    }

    fn delete_account_dialog(&mut self, ctx: &egui::Context, id: String) {
        let name = self
            .accounts
            .get(&id)
            .map(|account| account.name.clone())
            .unwrap_or_else(|| id.clone());
        let mut delete = false;
        let mut cancel = false;
        dialog_window(ctx, "Удалить аккаунт?", 380.0, |ui| {
            theme::label(
                ui,
                &format!("Аккаунт «{name}» будет удалён с этого компьютера."),
                12.5,
                theme::colors().text,
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Удалить")).fill(theme::colors().red),
                    )
                    .clicked()
                {
                    delete = true;
                }
                if ui.button("Отмена").clicked() {
                    cancel = true;
                }
            });
        });
        if delete {
            self.remove_account(ctx, &id);
        } else if !cancel {
            self.dialog = Dialog::DeleteAccount(id);
        }
    }

    fn auth_dialog(
        &mut self,
        ctx: &egui::Context,
        provider: AuthProvider,
        code: Option<okruga_core::auth::microsoft::DeviceCode>,
        error: Option<String>,
    ) {
        let mut close = false;
        let mut open = false;
        let url = code.as_ref().map(|code| code.verification_uri.clone());
        dialog_window(ctx, &format!("Вход {}", provider.label()), 460.0, |ui| {
            theme::label(
                ui,
                "Откройте страницу входа и введите код. Окно можно не закрывать — после подтверждения аккаунт появится автоматически.",
                11.0,
                theme::colors().muted,
            );
            if let Some(error) = &error {
                ui.add_space(6.0);
                theme::label(ui, error, 11.0, theme::colors().red);
            }
            if let Some(code) = &code {
                ui.add_space(10.0);
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 54.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(
                    rect,
                    egui::CornerRadius::same(10),
                    theme::colors().surface,
                );
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    &code.user_code,
                    theme::mono(28.0),
                    theme::colors().accent,
                );
                ui.add_space(4.0);
                theme::label(ui, &code.verification_uri, 10.5, theme::colors().faint);
                if !code.message.is_empty() {
                    theme::label(ui, &code.message, 10.0, theme::colors().muted);
                }
                ui.add_space(6.0);
                if theme::secondary_button(ui, "Открыть страницу входа", true).clicked()
                {
                    open = true;
                }
                ui.horizontal(|ui| {
                    ui.spinner();
                    theme::label(ui, "Ждём подтверждения…", 10.5, theme::colors().muted);
                });
            } else if error.is_none() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    theme::label(ui, "Получаем код устройства…", 10.5, theme::colors().muted);
                });
            }
            ui.add_space(8.0);
            if theme::secondary_button(ui, "Закрыть", true).clicked() {
                close = true;
            }
        });
        if open {
            if let Some(url) = &url {
                let _ = webbrowser::open(url);
            }
        }
        if close {
            self.pending_play = None;
            self.pending_home = false;
            self.pending_build = false;
            self.auth_seq = self.auth_seq.wrapping_add(1);
            self.dialog = Dialog::None;
        } else {
            self.dialog = Dialog::Auth {
                provider,
                code,
                error,
            };
        }
    }

    fn offline_dialog(&mut self, ctx: &egui::Context) {
        let mut create = false;
        let mut cancel = false;
        dialog_window(ctx, "Новый офлайн-профиль", 400.0, |ui| {
            ui.horizontal(|ui| {
                let avatar = egui::Rect::from_center_size(
                    egui::pos2(ui.cursor().left() + 24.0, ui.cursor().top() + 24.0),
                    egui::vec2(48.0, 48.0),
                );
                ui.painter()
                    .circle_filled(avatar.center(), 24.0, theme::colors().accent_dim);
                let initial = self
                    .offline_name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string();
                ui.painter().text(
                    avatar.center(),
                    egui::Align2::CENTER_CENTER,
                    initial,
                    theme::proportional(20.0),
                    theme::colors().text,
                );
                ui.add_space(56.0);
                ui.vertical(|ui| {
                    theme::label(ui, "Профиль для игры", 13.0, theme::colors().text);
                    theme::label(
                        ui,
                        "UUID создастся автоматически",
                        10.5,
                        theme::colors().muted,
                    );
                });
            });
            ui.add_space(8.0);
            theme::label(ui, "Ник", 11.0, theme::colors().muted);
            ui.add(egui::TextEdit::singleline(&mut self.offline_name).desired_width(f32::INFINITY));
            theme::label(
                ui,
                "Например: Steve. 1–16 символов: латиница, цифры, подчёркивание",
                10.5,
                theme::colors().faint,
            );
            ui.add_space(8.0);
            if theme::primary_button(ui, "Создать профиль", true, Some(Icon::Check)).clicked()
            {
                create = true;
            }
            ui.add_space(2.0);
            if theme::secondary_button(ui, "Отмена", true).clicked() {
                cancel = true;
            }
        });
        if create {
            let name = self.offline_name.clone();
            self.add_offline(ctx, &name);
        } else if !cancel {
            self.dialog = Dialog::Offline;
        } else {
            self.pending_play = None;
            self.pending_home = false;
            self.pending_build = false;
        }
    }

    fn profile_dialog(&mut self, ctx: &egui::Context, mut form: ProfileForm) {
        let editing = matches!(form.mode, ProfileMode::Edit(_));
        let mut submit = false;
        let mut cancel = false;
        let mut do_search = false;
        let mut choose_optifine = false;
        let mut cached_optifine = None;
        if !self.opti_loading && self.opti.is_none() && !self.opti_failed {
            self.opti_loading = true;
            let (http, tx, ctx) = (self.launcher.http.clone(), self.tx.clone(), ctx.clone());
            self.runtime.spawn(async move {
                let rows = http
                    .get_bytes_limited("https://optifine.net/downloads", 4_000_000)
                    .await
                    .ok()
                    .and_then(|b| opti_index(&String::from_utf8_lossy(&b)));
                let _ = tx.send(Event::OptiIndex(rows));
                ctx.request_repaint();
            });
        }

        let width = 620.0;
        let busy = form.busy;
        let can_submit = std::cell::Cell::new(false);
        dialog_window_footer(
            ctx,
            if editing {
                "Профиль"
            } else {
                "Новый профиль"
            },
            width,
            |ui| {
                theme::label(ui, "Название", 11.0, theme::colors().muted);
                ui.add(
                    egui::TextEdit::singleline(&mut form.name)
                        .hint_text("Например, С выживанием")
                        .desired_width(f32::INFINITY),
                );
                let previous = (form.minecraft.clone(), form.loader);
                ui.horizontal(|ui| {
                    theme::label(ui, "Minecraft", 14.0, theme::colors().muted);
                    if editing {
                        ui.label(&form.minecraft);
                    } else {
                        egui::ComboBox::from_id_salt("minecraft-release")
                            .selected_text(&form.minecraft)
                            .width(160.0)
                            .height(280.0)
                            .show_ui(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut form.version_filter)
                                        .desired_width(145.0)
                                        .hint_text("Найти версию"),
                                );
                                let query = form.version_filter.trim().to_lowercase();
                                let mut found = false;
                                for version in &self.releases {
                                    if !version.to_lowercase().contains(&query) {
                                        continue;
                                    }
                                    found = true;
                                    if ui
                                        .selectable_label(form.minecraft == *version, version)
                                        .clicked()
                                    {
                                        form.minecraft.clone_from(version);
                                        form.version_filter.clear();
                                        ui.close_menu();
                                    }
                                }
                                if !found {
                                    ui.label("Нет подходящих версий");
                                }
                            });
                        if self.releases.is_empty() {
                            if self.releases_error.is_some() {
                                if ui.button("Загрузить версии").clicked() {
                                    self.load_releases(ctx, true);
                                }
                            } else {
                                ui.spinner();
                            }
                        }
                    }
                });
                if editing {
                    ui.label(form.loader.map_or("Vanilla", |k| k.label()));
                } else {
                    if previous.0 != form.minecraft {
                        form.loader = None;
                    }
                    ui.add_enabled_ui(!busy, |ui| {
                        self.loader_picker(ui, &form.minecraft, &mut form.loader);
                    });
                }
                if previous != (form.minecraft.clone(), form.loader) {
                    self.profile_search_seq = self.profile_search_seq.wrapping_add(1);
                    if form.loader == Some(LoaderKind::OptiFine) {
                        form.loader = None;
                    }
                    form.loader_version = None;
                    form.optifine = None;
                    form.search_results.clear();
                    form.search_error = None;
                    form.search_loading = false;
                    form.selected.clear();
                }
                if let Some(version) = form.optifine.clone() {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "OptiFine {version} · Forge {}",
                            form.loader_version.as_deref().unwrap_or_default()
                        ));
                        if ui.small_button("Убрать").clicked() {
                            form.optifine = None;
                            if !editing {
                                form.loader_version = None;
                            }
                        }
                    });
                }
                let forge = form.loader == Some(LoaderKind::Forge);
                let opti = form.loader == Some(LoaderKind::OptiFine);
                let builds: Vec<_> = self
                    .opti
                    .iter()
                    .flatten()
                    .filter(|b| {
                        b.mc == form.minecraft
                            && (!forge
                                || b.forge.is_some()
                                    && (!editing || b.forge == form.loader_version))
                    })
                    .collect();
                if (opti || forge || !editing && form.loader.is_none())
                    && (!builds.is_empty() || self.opti_failed || opti || form.optifine.is_some())
                {
                    let current = if forge {
                        form.optifine.as_deref()
                    } else {
                        form.loader_version.as_deref()
                    };
                    let label = if self.opti_failed {
                        "Локальный JAR · каталог OptiFine недоступен".to_owned()
                    } else {
                        format!(
                            "OptiFine · {}",
                            current
                                .or_else(|| builds.first().map(|b| b.edition.as_str()))
                                .unwrap_or("JAR")
                        )
                    };
                    egui::CollapsingHeader::new(label)
                        .id_salt("optifine-file")
                        .show(ui, |ui| {
                            if self.opti_failed && ui.small_button("Повторить проверку").clicked()
                            {
                                self.opti_failed = false;
                            }
                            if forge && self.opti_failed {
                                ui.small("Для проверки версии Forge нужен каталог OptiFine.");
                                return;
                            }
                            ui.hyperlink_to(
                                "Официальные загрузки OptiFine",
                                "https://optifine.net/downloads",
                            );
                            if ui.button("Выбрать JAR для этой версии").clicked()
                            {
                                choose_optifine = true;
                            }
                            if forge && !editing {
                                ui.small("Версия Forge будет подобрана по таблице OptiFine.");
                            }
                            for installer in okruga_core::loader::optifine::list_cached(
                                &self.launcher.game_dir(),
                            )
                            .into_iter()
                            .filter(|i| {
                                i.minecraft == form.minecraft
                                    && (self.opti_failed
                                        || builds.iter().any(|b| b.edition == i.edition_release))
                            })
                            .take(6)
                            {
                                if ui
                                    .small_button(format!(
                                        "Из кэша · {}",
                                        installer.edition_release
                                    ))
                                    .clicked()
                                {
                                    cached_optifine = Some(installer);
                                }
                            }
                        });
                }
                if let Some(error) = &form.search_error {
                    theme::label(ui, error, 11.0, theme::colors().red);
                }
                if editing || form.loader.is_some_and(|kind| kind.supports_mods()) {
                    ui.collapsing("Моды Modrinth", |ui| {
                if editing {
                    let mut remove_index = None;
                    for (index, profile_mod) in form.mods.iter().enumerate() {
                        ui.horizontal(|ui| {
                            theme::label(ui, &profile_mod.name, 12.0, theme::colors().text);
                            if ui.small_button("Убрать").clicked() {
                                remove_index = Some(index);
                            }
                        });
                    }
                    if let Some(index) = remove_index {
                        form.mods.remove(index);
                    }
                    theme::label(
                        ui,
                        "Добавлять моды удобнее на вкладке «Моды».",
                        10.5,
                        theme::colors().faint,
                    );
                } else {
                    if form.optifine.is_some() {
                        theme::label(
                            ui,
                            "OptiFine будет добавлен в mods/ как Forge-мод; остальные моды ставятся ниже.",
                            11.0,
                            theme::colors().faint,
                        );
                    }
                    ui.horizontal(|ui| {
                        let button_width = 82.0;
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut form.search_query)
                                .hint_text("Поиск: sodium, iris, lithium…")
                                .desired_width(
                                    (ui.available_width() - button_width - 8.0).max(120.0),
                                ),
                        );
                        if (response.has_focus()
                            && !form.search_query.trim().is_empty()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                            || (ui.button("Найти").clicked()
                                && !form.search_query.trim().is_empty())
                        {
                            do_search = true;
                        }
                    });
                    if form.search_loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            theme::label(ui, "Ищем моды…", 10.5, theme::colors().muted);
                        });
                    }

                    if !form.search_results.is_empty() {
                        let mut add = None;
                        egui::Frame::new()
                            .fill(theme::colors().surface)
                            .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for (index, hit) in form.search_results.iter().take(10).enumerate()
                                {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.set_max_width(ui.available_width() - 90.0);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&hit.title)
                                                        .font(theme::proportional(12.5))
                                                        .color(theme::colors().text),
                                                )
                                                .wrap(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(shorten(
                                                        &hit.description,
                                                        92,
                                                    ))
                                                    .font(theme::proportional(10.0))
                                                    .color(theme::colors().muted),
                                                )
                                                .wrap(),
                                            );
                                            theme::label(
                                                ui,
                                                &format!(
                                                    "{} · {}",
                                                    format_count(
                                                        hit.downloads,
                                                        "загрузка",
                                                        "загрузки",
                                                        "загрузок"
                                                    ),
                                                    hit.slug
                                                ),
                                                9.0,
                                                theme::colors().faint,
                                            );
                                        });
                                        let added =
                                            form.selected.iter().any(|(slug, _)| slug == &hit.slug);
                                        if added {
                                            theme::label(
                                                ui,
                                                "Добавлено",
                                                9.5,
                                                theme::colors().green,
                                            );
                                        } else if ui.small_button("Добавить").clicked() {
                                            add = Some(index);
                                        }
                                    });
                                }
                            });
                        if let Some(index) = add {
                            if let Some(hit) = form.search_results.get(index) {
                                if !form.selected.iter().any(|(slug, _)| slug == &hit.slug) {
                                    form.selected.push((hit.slug.clone(), hit.title.clone()));
                                }
                            }
                        }
                    }
                    if !form.selected.is_empty() {
                        let mut remove_selected = None;
                        for (index, (slug, title)) in form.selected.iter().enumerate() {
                            ui.horizontal(|ui| {
                                theme::label(ui, title, 11.5, theme::colors().text);
                                theme::label(ui, slug, 9.5, theme::colors().faint);
                                if ui.small_button("Убрать").clicked() {
                                    remove_selected = Some(index);
                                }
                            });
                        }
                        if let Some(index) = remove_selected {
                            form.selected.remove(index);
                        }
                    }
                }
                });
                }
                can_submit.set(
                    !form.busy
                        && !form.name.trim().is_empty()
                        && (editing
                            || !form.minecraft.trim().is_empty()
                                && form.loader.is_none_or(|k| {
                                    k == LoaderKind::OptiFine
                                        || matches!(
                                            self.loader_cache
                                                .get(&form.minecraft)
                                                .and_then(|c| c.get(&k)),
                                            Some(Ok(Some(_)))
                                        )
                                }))
                        && (form.loader != Some(LoaderKind::OptiFine)
                            || form.loader_version.is_some()),
                );
            },
            |ui| {
                ui.horizontal(|ui| {
                    let can_submit = can_submit.get();
                    if ui
                        .add_enabled(
                            can_submit,
                            egui::Button::new(
                                egui::RichText::new(if editing {
                                    "Сохранить"
                                } else {
                                    "Создать профиль"
                                })
                                .color(theme::colors().accent_ink),
                            )
                            .fill(theme::colors().accent),
                        )
                        .clicked()
                    {
                        submit = true;
                    }
                    if ui.button("Отмена").clicked() {
                        cancel = true;
                    }
                    if busy {
                        ui.spinner();
                    }
                });
            },
        );

        if choose_optifine || cached_optifine.is_some() {
            use okruga_core::loader::optifine;
            let file = if choose_optifine {
                rfd::FileDialog::new()
                    .add_filter("OptiFine", &["jar"])
                    .set_title("Выберите официальный установщик OptiFine")
                    .pick_file()
            } else {
                None
            };
            let apply = || -> Result<(), String> {
                let installer = if let Some(path) = &file {
                    optifine::inspect(path).map_err(|e| format!("{e:#}"))?
                } else if let Some(i) = cached_optifine {
                    i
                } else {
                    return Ok(());
                };
                let row = self.opti.iter().flatten().find(|b| {
                    b.mc == installer.minecraft && b.edition == installer.edition_release
                });
                if self.opti.is_some() && row.is_none() {
                    return Err("Этого выпуска нет в каталоге OptiFine".into());
                }
                let forge = form.loader == Some(LoaderKind::Forge);
                let pin = row.and_then(|b| b.forge.clone());
                if forge && (pin.is_none() || editing && pin != form.loader_version) {
                    return Err("Совместимость с этой версией Forge не подтверждена".into());
                }
                if form.minecraft != installer.minecraft {
                    return Err(format!(
                        "Этот файл для Minecraft {}. Нужен файл для {}.",
                        installer.minecraft, form.minecraft
                    ));
                }
                if let Some(path) = file {
                    optifine::cache(&self.launcher.game_dir(), &path)
                        .map_err(|e| format!("{e:#}"))?;
                }
                apply_optifine(&mut form, &installer)?;
                if forge {
                    form.loader_version = pin;
                }
                Ok(())
            };
            if let Err(e) = apply() {
                form.search_error = Some(e);
            }
            self.dialog = Dialog::Profile(form);
            return;
        }

        if do_search {
            form.search_loading = true;
            form.search_error = None;
            let query = form.search_query.clone();
            let minecraft = form.minecraft.clone();
            let loader = form.loader;
            self.search_profile_mods(ctx, query, minecraft, loader);
            self.dialog = Dialog::Profile(form);
            return;
        }
        if submit {
            if self.busy || self.playing || self.mods_busy {
                self.notify(ctx, Message::error("Дождитесь завершения игры/установки"));
                self.dialog = Dialog::Profile(form);
                return;
            }
            if let ProfileMode::Edit(instance) = &form.mode {
                let instance = instance.as_ref().clone();
                if !self.save_profile_edit(ctx, instance, &form) {
                    self.dialog = Dialog::Profile(form);
                }
            } else {
                form.busy = true;
                self.create_profile(ctx, &form);
                self.dialog = Dialog::Profile(form);
            }
        } else if !cancel {
            self.dialog = Dialog::Profile(form);
        }
    }

    fn mod_details_dialog(&mut self, ctx: &egui::Context) {
        let hit = self.mod_details_hit.clone();
        let project = self.mod_details.clone();
        let versions = self.mod_details_versions.clone();
        let loading = self.mod_details_loading;
        let error = self.mod_details_error.clone();
        let busy = self.mods_busy || self.busy || self.playing;
        let installed: HashSet<String> = self
            .mods_target()
            .map(|instance| {
                instance
                    .config
                    .mods
                    .iter()
                    .map(|entry| entry.project.to_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        let installed_here = hit
            .as_ref()
            .map(|hit| installed.contains(&hit.slug.to_lowercase()))
            .unwrap_or(false);
        let icon_url = project
            .as_ref()
            .and_then(|project| project.icon_url.clone())
            .or_else(|| hit.as_ref().and_then(|hit| hit.icon_url.clone()));
        let display_title = project
            .as_ref()
            .map(|project| project.title.clone())
            .filter(|title| !title.is_empty())
            .or_else(|| hit.as_ref().map(|hit| hit.title.clone()))
            .unwrap_or_else(|| "Мод".to_string());
        let categories: Vec<String> = project
            .as_ref()
            .filter(|project| !project.categories.is_empty())
            .map(|project| project.categories.clone())
            .or_else(|| hit.as_ref().map(|hit| hit.categories.clone()))
            .unwrap_or_default();
        let downloads = project
            .as_ref()
            .map(|project| project.downloads)
            .or_else(|| hit.as_ref().map(|hit| hit.downloads))
            .unwrap_or(0);
        let followers = project
            .as_ref()
            .map(|project| project.followers)
            .or_else(|| hit.as_ref().map(|hit| hit.follows))
            .unwrap_or(0);
        let author = hit
            .as_ref()
            .map(|hit| hit.author.clone())
            .filter(|author| !author.is_empty())
            .or_else(|| hit.as_ref().map(|hit| hit.slug.clone()))
            .unwrap_or_default();
        let license = project
            .as_ref()
            .and_then(|project| project.license.as_ref().map(|license| license.name.clone()))
            .filter(|license| !license.is_empty())
            .or_else(|| hit.as_ref().and_then(|hit| hit.license.clone()));

        let mut close = false;
        let mut retry = false;
        let mut open_url: Option<String> = None;
        let install_latest = std::cell::Cell::new(false);
        let mut install_version: Option<String> = None;

        let title = display_title.clone();

        dialog_window_footer(
            ctx,
            &title,
            760.0,
            |ui| {
                ui.horizontal(|ui| {
                    self.mod_thumb(ui, icon_url.as_deref(), egui::vec2(76.0, 76.0));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        theme::title(ui, &display_title, 24.0);
                        theme::label(
                            ui,
                            &format!(
                                "{} · {} · {} загрузок",
                                author,
                                format_count(followers, "подписчик", "подписчика", "подписчиков"),
                                format_count(downloads, "загрузка", "загрузки", "загрузок"),
                            ),
                            11.0,
                            theme::colors().muted,
                        );
                        ui.horizontal_wrapped(|ui| {
                            for category in categories.iter().take(6) {
                                tag_badge(ui, &category_label(category), theme::colors().accent);
                            }
                            if let Some(license) = &license {
                                tag_badge(ui, license, theme::colors().faint);
                            }
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if installed_here {
                            tag_badge(ui, "В профиле", theme::colors().green);
                        } else if theme::primary_button_sized(
                            ui,
                            "Установить",
                            150.0,
                            !busy && !loading,
                            Some(Icon::Plus),
                        )
                        .clicked()
                        {
                            install_latest.set(true);
                        }
                    });
                });

                if loading && project.is_none() {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        theme::label(
                            ui,
                            "Загружаем карточку с Modrinth…",
                            11.5,
                            theme::colors().muted,
                        );
                    });
                }
                if let Some(error) = &error {
                    ui.add_space(8.0);
                    theme::label(ui, error, 11.0, theme::colors().red);
                    if theme::secondary_button(ui, "Повторить", true).clicked() {
                        retry = true;
                    }
                }

                if let Some(project) = &project {
                    ui.add_space(10.0);
                    let mut links: Vec<(&str, &str)> = Vec::new();
                    if let Some(url) = &project.source_url {
                        links.push(("Исходники", url));
                    }
                    if let Some(url) = &project.issues_url {
                        links.push(("Ошибки", url));
                    }
                    if let Some(url) = &project.wiki_url {
                        links.push(("Вики", url));
                    }
                    if let Some(url) = &project.discord_url {
                        links.push(("Discord", url));
                    }
                    ui.horizontal_wrapped(|ui| {
                        theme::label(
                            ui,
                            &format!("Minecraft {}", tail_versions(&project.game_versions, 5)),
                            10.0,
                            theme::colors().faint,
                        );
                        for (label, url) in links {
                            if ui.link(label).clicked() {
                                open_url = Some(url.to_string());
                            }
                        }
                        if ui.link("Открыть на Modrinth").clicked() {
                            open_url = Some(format!("https://modrinth.com/mod/{}", project.slug));
                        }
                    });

                    if !project.gallery.is_empty() {
                        ui.add_space(8.0);
                        egui::ScrollArea::horizontal()
                            .id_salt("mod-gallery")
                            .max_height(190.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    for item in project.gallery.iter().take(8) {
                                        let response = self.mod_thumb(
                                            ui,
                                            Some(&item.url),
                                            egui::vec2(250.0, 140.0),
                                        );
                                        if response.hovered() {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if response.clicked() {
                                            open_url = Some(item.url.clone());
                                        }
                                    }
                                });
                            });
                    }

                    if !versions.is_empty() {
                        ui.add_space(12.0);
                        theme::divider(ui);
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            theme::label(ui, "ВЕРСИИ", 10.0, theme::colors().faint);
                            theme::label(
                                ui,
                                &format!("{} совместимых", versions.len()),
                                10.0,
                                theme::colors().faint,
                            );
                        });
                        for version in versions.iter().take(10) {
                            ui.horizontal(|ui| {
                                theme::label(
                                    ui,
                                    &format!(
                                        "{} · {}",
                                        version.version_number,
                                        if version.name.is_empty() {
                                            version.id.as_str()
                                        } else {
                                            version.name.as_str()
                                        }
                                    ),
                                    11.5,
                                    theme::colors().text,
                                );
                                tag_badge(
                                    ui,
                                    match version.version_type.as_str() {
                                        "release" | "" => "release",
                                        "beta" => "beta",
                                        other => other,
                                    },
                                    if matches!(version.version_type.as_str(), "release" | "") {
                                        theme::colors().green
                                    } else {
                                        theme::colors().accent
                                    },
                                );
                                theme::label(
                                    ui,
                                    &short_date(&version.date_published),
                                    9.5,
                                    theme::colors().faint,
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new("Поставить").small(),
                                            )
                                            .clicked()
                                        {
                                            install_version = Some(version.id.clone());
                                        }
                                    },
                                );
                            });
                        }
                        if versions.len() > 10 {
                            theme::label(
                                ui,
                                &format!(
                                    "И ещё {} версий — доступны через API",
                                    versions.len() - 10
                                ),
                                9.5,
                                theme::colors().faint,
                            );
                        }
                    }

                    ui.add_space(12.0);
                    theme::divider(ui);
                    ui.add_space(8.0);
                    theme::label(ui, "ОПИСАНИЕ", 10.0, theme::colors().faint);
                    ui.add_space(2.0);
                    if project.body.trim().is_empty() {
                        theme::label(ui, &project.description, 11.5, theme::colors().muted);
                    } else {
                        render_markdown(ui, &project.body);
                    }
                }
            },
            |ui| {
                ui.horizontal(|ui| {
                    if project.is_some()
                        && theme::primary_button_sized(
                            ui,
                            if installed_here {
                                "Установить снова"
                            } else {
                                "Установить в профиль"
                            },
                            230.0,
                            !busy && !versions.is_empty(),
                            Some(Icon::Download),
                        )
                        .clicked()
                    {
                        install_latest.set(true);
                    }
                    if busy {
                        ui.spinner();
                        theme::label(ui, "Ставим мод и зависимости…", 10.5, theme::colors().muted);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::secondary_button(ui, "Закрыть", true).clicked() {
                            close = true;
                        }
                    });
                });
            },
        );

        if let Some(url) = open_url {
            webbrowser::open(&url).ok();
        }
        if retry {
            if let Some(hit) = hit {
                self.open_mod_details(ctx, hit);
                return;
            }
        }
        if install_latest.get() {
            if let Some(version) = versions.first() {
                self.add_mod_version(ctx, version.id.clone());
            } else if let Some(hit) = &hit {
                self.add_mod(ctx, hit.slug.clone());
            }
        } else if let Some(version) = install_version {
            self.add_mod_version(ctx, version);
        }
        if !close && !retry {
            self.dialog = Dialog::ModDetails;
        }
    }

    pub fn mod_thumb(
        &mut self,
        ui: &mut egui::Ui,
        url: Option<&str>,
        size: egui::Vec2,
    ) -> egui::Response {
        let texture = url.and_then(|url| {
            self.request_mod_image(ui.ctx(), url);
            self.mod_icon_cache.get(url)
        });
        if let Some(texture) = texture {
            let source = texture.size_vec2();
            let target = size.x / size.y.max(1.0);
            let source_aspect = source.x / source.y.max(1.0);
            let mut uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            if source_aspect > target {
                let width = (target / source_aspect).min(1.0);
                uv.min.x = (1.0 - width) * 0.5;
                uv.max.x = uv.min.x + width;
            } else {
                let height = (source_aspect / target).min(1.0);
                uv.min.y = (1.0 - height) * 0.5;
                uv.max.y = uv.min.y + height;
            }
            return ui.add(
                egui::Image::new(egui::load::SizedTexture::new(texture.id(), size))
                    .uv(uv)
                    .corner_radius(egui::CornerRadius::same(9)),
            );
        }
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(9), theme::colors().surface_2);
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(9),
            egui::Stroke::new(1.0_f32, theme::colors().border),
            egui::StrokeKind::Inside,
        );
        theme::icon(
            ui.painter(),
            egui::Rect::from_center_size(
                rect.center(),
                egui::Vec2::splat((size.y * 0.5).max(24.).min(size.min_elem())),
            ),
            Icon::Mods,
            theme::colors().faint,
        );
        response
    }

    fn crash_dialog(&mut self, ctx: &egui::Context, code: i32, log: PathBuf, tail: &str) {
        let mut open_folder = false;
        let mut open_log = false;
        let mut close = false;
        let tail = tail.to_string();
        dialog_window(
            ctx,
            "Minecraft завершился с ошибкой",
            520.0,
            |ui| {
                ui.label(
                    egui::RichText::new(format!("Код выхода: {code}"))
                        .font(theme::proportional(13.0))
                        .color(theme::colors().red),
                );
                theme::label(
                    ui,
                    "Игра закрылась аварийно. Ниже — последние строки лога.",
                    11.5,
                    theme::colors().muted,
                );
                theme::label(ui, &log.display().to_string(), 9.5, theme::colors().faint);
                if !tail.is_empty() {
                    egui::Frame::new()
                        .fill(theme::colors().surface)
                        .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(180.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&tail)
                                                .font(theme::mono(10.0))
                                                .color(theme::colors().muted),
                                        )
                                        .wrap(),
                                    );
                                });
                        });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Открыть лог").clicked() {
                        open_log = true;
                    }
                    if ui.button("Папка логов").clicked() {
                        open_folder = true;
                    }
                    if ui.button("Закрыть").clicked() {
                        close = true;
                    }
                });
            },
        );
        if open_log {
            #[cfg(windows)]
            let _ = std::process::Command::new("notepad").arg(&log).spawn();
            #[cfg(not(windows))]
            let _ = std::process::Command::new("xdg-open").arg(&log).spawn();
        }
        if open_folder {
            App::open_path(&log_directory(&log));
        }
        if !close {
            self.dialog = Dialog::Crash { code, log, tail };
        }
    }

    fn delete_dialog(&mut self, ctx: &egui::Context, instance: Instance) {
        if instance.config.kind == InstanceKind::Main {
            self.notify(ctx, Message::error("Основную папку игры нельзя удалить"));
            self.dialog = Dialog::None;
            return;
        }
        let mut delete = false;
        let mut cancel = false;
        dialog_window(ctx, "Удалить профиль?", 380.0, |ui| {
            theme::label(
                ui,
                &format!(
                    "Профиль «{}» и его папка будут удалены.",
                    instance.config.name
                ),
                12.5,
                theme::colors().text,
            );
            theme::label(
                ui,
                "Миры и настройки этого профиля тоже исчезнут.",
                11.0,
                theme::colors().muted,
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Удалить")).fill(theme::colors().red),
                    )
                    .clicked()
                {
                    delete = true;
                }
                if ui.button("Отмена").clicked() {
                    cancel = true;
                }
            });
        });
        if delete {
            self.delete_profile(ctx, instance);
        } else if !cancel {
            self.dialog = Dialog::DeleteProfile(instance);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(rect) = ctx.input(|input| input.viewport().inner_rect) {
            self.last_viewport = Some((rect.width() as u32, rect.height() as u32));
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            self.persist_window_size();
        }
        if let Some(message) = &self.message {
            let age = ctx.input(|input| input.time) - message.shown_at;
            if age < 6.0 {
                ctx.request_repaint_after(Duration::from_secs_f64(6.0 - age));
            } else {
                self.message = None;
            }
        }
        self.handle_events(ctx);
        self.tick_mods_search(ctx);
        if ctx.input(|input| input.key_pressed(egui::Key::Escape))
            && !matches!(self.dialog, Dialog::None)
        {
            self.pending_play = None;
            self.pending_home = false;
            self.pending_build = false;
            if matches!(self.dialog, Dialog::Auth { .. }) {
                self.auth_seq = self.auth_seq.wrapping_add(1);
            }
            self.dialog = Dialog::None;
        }
        if matches!(self.dialog, Dialog::None) {
            self.handle_hotkeys(ctx);
        }
        self.top_bar(ctx);
        self.job_bar(ctx);
        self.content(ctx);
        self.dialogs(ctx);
        if self.busy && !self.playing {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn dialog_window(
    ctx: &egui::Context,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui),
) -> bool {
    dialog_window_footer(ctx, title, width, add, |_| {})
}

fn dialog_window_footer(
    ctx: &egui::Context,
    title: &str,
    width: f32,
    body: impl FnOnce(&mut egui::Ui),
    footer: impl FnOnce(&mut egui::Ui),
) -> bool {
    let body_height = (ctx.screen_rect().height() - 196.).clamp(120., 560.);
    // Backdrop and contents must share one layer, even after a background click.
    egui::Modal::new(egui::Id::new(("launcher-dialog", title)))
        .backdrop_color(egui::Color32::from_black_alpha(114))
        .frame(
            egui::Frame::new()
                .fill(theme::colors().surface_2)
                .stroke(egui::Stroke::new(1.0_f32, theme::colors().border))
                .corner_radius(egui::CornerRadius::same(14))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width((width - 36.).min(ctx.screen_rect().width() - 68.));
            theme::title(ui, title, 22.);
            theme::divider(ui);
            egui::ScrollArea::vertical()
                .max_height(body_height)
                .show(ui, body);
            theme::divider(ui);
            ui.add_space(6.0);
            footer(ui);
        })
        .backdrop_response
        .clicked()
}

fn shorten(value: &str, limit: usize) -> String {
    let mut text: String = value.chars().take(limit).collect();
    if value.chars().count() > limit {
        text.push('…');
    }
    text
}

pub fn category_label(name: &str) -> String {
    match name {
        "adventure" => "Приключения",
        "cursed" => "Проклятые",
        "decoration" => "Украшения",
        "economy" => "Экономика",
        "equipment" => "Снаряжение",
        "food" => "Еда",
        "game-mechanics" => "Механики",
        "library" => "Библиотеки",
        "magic" => "Магия",
        "management" => "Управление",
        "minigame" => "Мини-игры",
        "mobs" => "Мобы",
        "optimization" => "Оптимизация",
        "social" => "Социальные",
        "storage" => "Хранение",
        "technology" => "Технологии",
        "transportation" => "Транспорт",
        "utility" => "Утилиты",
        "worldgen" => "Генерация мира",
        other => return other.to_string(),
    }
    .to_string()
}

pub fn tag_badge(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    let font = theme::proportional(9.5);
    let width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_string(), font.clone(), color)
            .size()
            .x
    }) + 14.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 19.0), egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(6),
        egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 26),
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        color,
    );
}

pub fn format_count(value: u64, one: &str, few: &str, many: &str) -> String {
    let number = if value >= 1_000_000 {
        format!("{:.1} млн", value as f64 / 1_000_000.0)
    } else if value >= 10_000 {
        format!("{:.0} тыс.", value as f64 / 1_000.0)
    } else {
        value.to_string()
    };
    let last_two = value % 100;
    let last = value % 10;
    let word = if (11..=14).contains(&last_two) {
        many
    } else if last == 1 {
        one
    } else if (2..=4).contains(&last) {
        few
    } else {
        many
    };
    format!("{number} {word}")
}

fn short_date(value: &str) -> String {
    if value.len() >= 10 {
        let parts: Vec<&str> = value[..10].split('-').collect();
        if parts.len() == 3 {
            return format!("{}.{}.{}", parts[2], parts[1], parts[0]);
        }
    }
    value.to_string()
}

fn tail_versions(versions: &[String], count: usize) -> String {
    let mut list: Vec<&str> = versions
        .iter()
        .rev()
        .take(count)
        .map(String::as_str)
        .collect();
    list.reverse();
    if list.is_empty() {
        "—".to_string()
    } else {
        list.join(", ")
    }
}

/// Простое форматирование Markdown из описаний Modrinth без внешних зависимостей.
fn render_markdown(ui: &mut egui::Ui, body: &str) {
    const LIMIT: usize = 6000;
    let limit = body
        .char_indices()
        .nth(LIMIT)
        .map(|(index, _)| index)
        .unwrap_or(body.len());
    let text = &body[..limit];
    let mut code = false;
    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            code = !code;
            if code {
                ui.add_space(4.0);
            }
            continue;
        }
        if code {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(line)
                        .font(theme::mono(10.0))
                        .color(theme::colors().muted),
                )
                .wrap(),
            );
            continue;
        }
        if trimmed.is_empty() {
            ui.add_space(5.0);
            continue;
        }
        if trimmed.starts_with("![") || trimmed.starts_with("<img") {
            continue;
        }
        let heading = trimmed.chars().take_while(|value| *value == '#').count();
        if heading > 0 && trimmed.chars().nth(heading) == Some(' ') {
            let text = strip_inline(trimmed[heading + 1..].trim());
            ui.add_space(5.0);
            theme::title(
                ui,
                &text,
                match heading {
                    1 => 18.0,
                    2 => 15.5,
                    _ => 13.5,
                },
            );
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            theme::divider(ui);
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            ui.horizontal_wrapped(|ui| {
                theme::label(ui, "•", 11.0, theme::colors().accent);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(strip_inline(rest))
                            .font(theme::proportional(11.5))
                            .color(theme::colors().muted),
                    )
                    .wrap(),
                );
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(strip_inline(rest.trim()))
                        .font(theme::proportional(11.0))
                        .color(theme::colors().faint)
                        .italics(),
                )
                .wrap(),
            );
            continue;
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(strip_inline(trimmed))
                    .font(theme::proportional(11.5))
                    .color(theme::colors().muted),
            )
            .wrap(),
        );
    }
    if limit < body.len() {
        ui.add_space(4.0);
        theme::label(
            ui,
            &format!(
                "Описание сокращено. Полный текст — на странице Modrinth ({} символов).",
                body.chars().count()
            ),
            9.5,
            theme::colors().faint,
        );
    }
}

fn strip_inline(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '!' && chars.get(index + 1) == Some(&'[') {
            if let Some((_, end)) = take_link(&chars, index + 1) {
                index = end;
                continue;
            }
        }
        if ch == '[' {
            if let Some((text, end)) = take_link(&chars, index) {
                out.push_str(&strip_inline(&text));
                index = end;
                continue;
            }
        }
        if ch == '<' {
            if let Some(end) = chars[index..].iter().position(|value| *value == '>') {
                index += end + 1;
                continue;
            }
        }
        if matches!(ch, '*' | '_' | '`' | '~') {
            index += 1;
            continue;
        }
        out.push(ch);
        index += 1;
    }
    out.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

fn take_link(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut index = start;
    let mut depth = 0i32;
    let mut text = String::new();
    while index < chars.len() {
        match chars[index] {
            '[' => {
                depth += 1;
                if depth > 1 {
                    text.push('[');
                }
            }
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                text.push(']');
            }
            value => {
                if depth >= 1 {
                    text.push(value);
                }
            }
        }
        index += 1;
    }
    if index >= chars.len() {
        return None;
    }
    index += 1;
    if chars.get(index) != Some(&'(') {
        return None;
    }
    index += 1;
    let mut parens = 1i32;
    while index < chars.len() {
        match chars[index] {
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens == 0 {
                    return Some((text, index + 1));
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

/// Выбирает самый информативный источник для краш-диалога: свежий
/// `crash-reports/*.txt`, затем `debug.log` (NeoForge/Forge пишут туда
/// больше, чем в `latest.log`), иначе исходный `latest.log`.
/// Папка логов для кнопки «Папка логов» в краш-диалоге: выбранный crash-report
/// лежит в `crash-reports/`, но открывать нужно соседнюю `logs/`.
fn log_directory(log: &Path) -> PathBuf {
    let parent = log.parent().unwrap_or_else(|| Path::new("."));
    if parent.file_name().and_then(|name| name.to_str()) == Some("crash-reports") {
        parent
            .parent()
            .map(|instance| instance.join("logs"))
            .unwrap_or_else(|| parent.to_path_buf())
    } else {
        parent.to_path_buf()
    }
}

fn crash_log_source(log: &Path) -> PathBuf {
    let logs_dir = log.parent().unwrap_or_else(|| Path::new("."));
    let instance_dir = logs_dir.parent().unwrap_or(logs_dir);
    let latest_modified = std::fs::metadata(log)
        .and_then(|metadata| metadata.modified())
        .ok();
    let report = newest_file(&instance_dir.join("crash-reports"), "txt");
    let debug = logs_dir.join("debug.log");

    // Если latest.log вообще не создан (падение до инициализации логов),
    // выбираем самый свежий из crash-report и debug.log, а не первый старый.
    let Some(latest_modified) = latest_modified else {
        let debug_candidate = std::fs::metadata(&debug)
            .and_then(|metadata| metadata.modified())
            .ok()
            .map(|modified| (debug, modified));
        return match (report, debug_candidate) {
            (Some((report, report_time)), Some((debug, debug_time))) => {
                if debug_time > report_time {
                    debug
                } else {
                    report
                }
            }
            (Some((report, _)), None) => report,
            (None, Some((debug, _))) => debug,
            (None, None) => log.to_path_buf(),
        };
    };

    if let Some((report, modified)) = report {
        // Небольшой допуск на расхождение часов/округление mtime.
        if modified + std::time::Duration::from_secs(2) >= latest_modified {
            return report;
        }
    }

    let latest_len = std::fs::metadata(log)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if latest_len < 256 {
        if let Ok(metadata) = std::fs::metadata(&debug) {
            if metadata.len() > latest_len {
                return debug;
            }
        }
    }
    log.to_path_buf()
}

/// Читает только хвост лога (64 КБ, последние 24 строки), чтобы краш-диалог
/// не грузил в память гигабайтный latest.log.
fn crash_tail(path: &Path) -> String {
    const MAX_BYTES: u64 = 64 * 1024;
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    if length > MAX_BYTES && file.seek(SeekFrom::End(-(MAX_BYTES as i64))).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    lines
        .iter()
        .skip(lines.len().saturating_sub(24))
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

fn newest_file(dir: &Path, extension: &str) -> Option<(PathBuf, std::time::SystemTime)> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(PathBuf, std::time::SystemTime)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some(extension) {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else {
            continue;
        };
        let newer = match &best {
            Some((_, best_time)) => modified > *best_time,
            None => true,
        };
        if newer {
            best = Some((path, modified));
        }
    }
    best
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_dismisses_reopened_account_picker_without_click_through() {
        use egui::{Event as Input, Pos2, Rect};
        let ctx = egui::Context::default();
        theme::install(&ctx, "winter");
        let draw = |open: bool, button: Option<bool>, pos: Pos2| {
            let mut events = vec![Input::PointerMoved(pos)];
            if let Some(pressed) = button {
                events.push(Input::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut outside = false;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(980., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(!ui
                            .allocate_rect(ui.max_rect(), egui::Sense::click())
                            .clicked());
                    });
                    if open {
                        outside = dialog_window(ctx, "Аккаунты", 450., |ui| {
                            ui.allocate_space(egui::vec2(300., 150.));
                        });
                    }
                },
            );
            outside
        };
        for _ in 0..3 {
            let middle = egui::pos2(490., 300.);
            let edge = egui::pos2(40., 50.);
            for _ in 0..3 {
                assert!(!draw(true, None, middle));
            }
            assert!(!draw(true, Some(true), middle));
            assert!(!draw(true, Some(false), middle));
            assert!(!draw(true, Some(true), edge));
            assert!(draw(true, Some(false), edge));
            draw(false, None, edge);
        }
    }

    #[test]
    fn crash_tail_reads_only_last_lines() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-crash-tail-{}-{}",
            std::process::id(),
            super::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("latest.log");
        let text = (0..100)
            .map(|index| format!("line-{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&path, text).unwrap();
        let tail = crash_tail(&path);
        assert!(tail.contains("line-99"));
        assert!(!tail.contains("line-0"));
        assert_eq!(tail.lines().count(), 24);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_source_prefers_report_then_debug() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-crash-source-{}-{}",
            std::process::id(),
            super::now_ms()
        ));
        let logs = dir.join("logs");
        std::fs::create_dir_all(dir.join("crash-reports")).unwrap();
        std::fs::create_dir_all(&logs).unwrap();
        let latest = logs.join("latest.log");
        std::fs::write(&latest, b"latest").unwrap();
        let report = dir.join("crash-reports/crash-2026-12-13.txt");
        std::fs::write(&report, b"report").unwrap();
        assert_eq!(crash_log_source(&latest), report);

        std::fs::remove_file(&report).unwrap();
        let debug = logs.join("debug.log");
        std::fs::write(&debug, vec![b'd'; 1024]).unwrap();
        assert_eq!(crash_log_source(&latest), debug);

        std::fs::write(&latest, vec![b'l'; 2048]).unwrap();
        assert_eq!(crash_log_source(&latest), latest);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crashes_use_latest_when_other_logs_are_absent() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-crash-only-{}-{}",
            std::process::id(),
            super::now_ms()
        ));
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let latest = dir.join("logs/latest.log");
        std::fs::write(&latest, b"panic").unwrap();
        assert_eq!(crash_log_source(&latest), latest);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_dialog_opens_logs_directory() {
        assert_eq!(
            log_directory(Path::new("game/instances/build/crash-reports/crash-1.txt")),
            PathBuf::from("game/instances/build/logs")
        );
        assert_eq!(
            log_directory(Path::new("game/instances/build/logs/latest.log")),
            PathBuf::from("game/instances/build/logs")
        );
    }

    #[test]
    fn crash_source_without_latest_picks_newest_candidate() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-crash-fresh-{}-{}",
            std::process::id(),
            super::now_ms()
        ));
        let logs = dir.join("logs");
        std::fs::create_dir_all(dir.join("crash-reports")).unwrap();
        std::fs::create_dir_all(&logs).unwrap();
        let latest = logs.join("latest.log");
        let report = dir.join("crash-reports/crash-old.txt");
        let debug = logs.join("debug.log");
        std::fs::write(&report, b"old report").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&debug, b"new debug").unwrap();
        assert_eq!(crash_log_source(&latest), debug);

        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&report, b"new report").unwrap();
        assert_eq!(crash_log_source(&latest), report);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strips_markdown_from_mod_descriptions() {
        assert_eq!(strip_inline("**Sodium** is `fast`"), "Sodium is fast");
        assert_eq!(
            strip_inline("see [Modrinth](https://modrinth.com/mod/sodium)"),
            "see Modrinth"
        );
        assert_eq!(
            strip_inline("[![Buy me a coffee](https://img)](https://donate)"),
            ""
        );
        assert_eq!(strip_inline("&amp; &lt;ok&gt;"), "& <ok>");
    }

    #[test]
    fn resolves_relative_java_path_and_rejects_missing() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-java-path-test-{}-{}",
            std::process::id(),
            super::now_ms()
        ));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let java = dir.join("bin/java.exe");
        std::fs::write(&java, b"fake").unwrap();
        assert_eq!(
            resolve_java_path(&dir, "bin/java.exe").unwrap(),
            dir.join("bin/java.exe")
        );
        assert!(resolve_java_path(&dir, "bin/missing.exe").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_counts_and_dates() {
        assert_eq!(short_date("2026-12-07T10:00:00Z"), "07.12.2026");
        assert_eq!(short_date("unknown"), "unknown");
        assert!(format_count(44_000, "a", "b", "c").contains("44"));
    }
}
