//! Состояние приложения и фоновые задачи.

use crate::theme::{self, Icon};

use crate::views;

use eframe::egui;

use okruga_core::auth::{Account, AccountStore};

use okruga_core::catalog::{self, VersionSpec};

use okruga_core::instance::{Instance, InstanceKind, ProfileMod, MANAGED_SLUG};

use okruga_core::java::{self, JavaInstall};

use okruga_core::manifest::LoaderKind;

use okruga_core::modrinth::SearchHit;

use okruga_core::pipeline::{Installed, PackStatus};
use okruga_core::update::UpdateInfo;

use okruga_core::{Launcher, Pack, Progress, ProgressSnapshot, Settings};

use std::collections::{HashMap, HashSet};

use std::path::{Path, PathBuf};

use std::sync::mpsc::{self, Receiver, Sender};

use std::sync::Arc;

use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]

pub enum Tab {
    Home,

    Profiles,

    Settings,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Главная",

            Self::Profiles => "Профили",

            Self::Settings => "Настройки",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Home => Icon::Home,

            Self::Profiles => Icon::Layers,

            Self::Settings => Icon::Sliders,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]

pub enum SettingsTab {
    General,

    Paths,

    Accounts,

    Logs,
}

impl SettingsTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "Общие",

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
}

pub struct Message {
    pub text: String,

    pub error: bool,
}

impl Message {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),

            error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),

            error: true,
        }
    }
}

pub struct SettingsDraft {
    pub pack_url: String,

    pub update_repo: String,

    pub game_dir: String,

    pub java_path: String,

    pub memory_mb: u32,

    pub game_width: u32,

    pub game_height: u32,

    pub microsoft_client_id: String,

    pub ely_client_id: String,

    pub close_on_launch: bool,
}

impl SettingsDraft {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            pack_url: settings.pack_url.clone().unwrap_or_default(),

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

            microsoft_client_id: settings.microsoft_client_id.clone(),

            ely_client_id: settings.ely_client_id.clone(),

            close_on_launch: settings.close_on_launch,
        }
    }

    pub fn apply_to(&self, settings: &mut Settings) {
        settings.pack_url = optional(&self.pack_url);

        settings.update_repo = optional(&self.update_repo);

        settings.game_dir = optional(&self.game_dir).map(PathBuf::from);

        settings.java_path = optional(&self.java_path).map(PathBuf::from);

        settings.memory_mb = self.memory_mb.clamp(512, 65536);

        settings.game_width = self.game_width.clamp(854, 7680);

        settings.game_height = self.game_height.clamp(480, 4320);

        settings.microsoft_client_id = self.microsoft_client_id.trim().to_string();

        settings.ely_client_id = self.ely_client_id.trim().to_string();

        settings.close_on_launch = self.close_on_launch;
    }
}

fn optional(value: &str) -> Option<String> {
    let trimmed = value.trim();

    (!trimmed.is_empty()).then(|| trimmed.to_string())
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

    pub auto_connect: bool,

    pub server: String,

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
    pub fn create(minecraft: String, loader: Option<LoaderKind>, server: String) -> Self {
        Self {
            mode: ProfileMode::Create,

            name: String::new(),

            minecraft,

            loader,

            auto_connect: true,

            server,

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

            auto_connect: instance.config.auto_connect,

            server: instance.config.server.clone().unwrap_or_default(),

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

pub enum Dialog {
    None,

    Accounts,

    Offline,

    Update { installed: u64 },

    Profile(ProfileForm),

    DeleteProfile(Instance),

    Crash { code: i32, log: PathBuf },
}

pub enum Event {
    Pack(Box<Pack>, PackStatus),

    PackError(String),

    Releases(Result<Vec<String>, String>),

    Loaders {
        minecraft: String,

        fabric: Option<String>,

        quilt: Option<String>,
    },

    Progress(ProgressSnapshot),

    Installed(Box<Installed>),

    Launched {
        pid: Option<u32>,
    },

    Exited(Option<i32>),

    Failed(String),

    Status(String),

    ProfileCreated(Result<Instance, String>),

    ModSearch(Result<Vec<SearchHit>, String>),

    UpdateAvailable(Option<UpdateInfo>),

    InstancesChanged,
}

#[derive(Clone, Default)]

pub struct LoaderCache {
    pub fabric: Option<String>,

    pub quilt: Option<String>,
}

pub struct App {
    pub launcher: Launcher,

    pub accounts: AccountStore,

    pub account: Option<Account>,

    pub pack: Option<Pack>,

    pub pack_error: Option<String>,

    pub status: PackStatus,

    pub releases: Vec<String>,

    pub releases_error: Option<String>,

    pub search: String,

    pub installed_only: bool,

    pub server_only: bool,

    pub selected_mc: Option<String>,

    pub selected_loader: Option<LoaderKind>,

    pub loader_cache: HashMap<String, LoaderCache>,

    pub loader_loading: bool,

    pub installed_specs: HashSet<String>,

    pub profiles: Vec<Instance>,

    pub installed: Option<Installed>,

    pub update: Option<UpdateInfo>,

    update_checked: bool,

    pub java: Option<JavaInstall>,

    pub tab: Tab,

    pub settings_tab: SettingsTab,

    pub busy: bool,

    pub playing: bool,

    pub job: JobKind,

    pub progress: Option<ProgressSnapshot>,

    pub stage: String,

    pub message: Option<Message>,

    pub dialog: Dialog,

    pub draft: SettingsDraft,

    pub offline_name: String,

    pub snow: Vec<theme::Snowflake>,

    pub logs: Vec<String>,

    pub follow_logs: bool,

    pub tab_started: f64,

    last_log_read_ms: u64,

    runtime: tokio::runtime::Runtime,

    tx: Sender<Event>,

    rx: Receiver<Event>,

    autoplay: bool,

    autoplay_pack: bool,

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

        autoplay_pack: bool,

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

        let java = java::discover(
            launcher.settings.java_path.as_deref(),
            &launcher.paths.java_dir(),
        )
        .into_iter()
        .next();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;

        let (tx, rx) = mpsc::channel();

        theme::install(&cc.egui_ctx);

        let mut app = Self {
            launcher,

            accounts,

            account,

            pack: None,

            pack_error: None,

            status: PackStatus::Missing,

            releases: Vec::new(),

            releases_error: None,

            search: String::new(),

            installed_only: false,

            server_only: false,

            selected_mc: None,

            selected_loader: None,

            loader_cache: HashMap::new(),

            loader_loading: false,

            installed_specs: HashSet::new(),

            profiles: Vec::new(),

            installed: None,

            update: None,

            update_checked: false,

            java,

            tab,

            settings_tab,

            busy: false,

            playing: false,

            job: JobKind::None,

            progress: None,

            stage: String::new(),

            message: None,

            dialog: Dialog::None,

            draft,

            offline_name: String::new(),

            snow: theme::snowflakes(42),

            logs: Vec::new(),

            follow_logs: true,

            tab_started: 0.0,

            last_log_read_ms: 0,

            runtime,

            tx,

            rx,

            autoplay,

            autoplay_pack,

            autoplay_done: false,
        };

        if open_accounts {
            app.dialog = Dialog::Accounts;
        }
        if crash_demo {
            app.dialog = Dialog::Crash {
                code: 1,
                log: app.log_path(),
            };
        }

        if new_profile {
            let form = ProfileForm::create(
                "26.3".to_string(),
                Some(LoaderKind::Fabric),
                okruga_core::pipeline::DEFAULT_SERVER.to_string(),
            );

            app.dialog = Dialog::Profile(form);

            if let Some(query) = mod_search.clone() {
                if let Dialog::Profile(form) = &mut app.dialog {
                    form.search_query = query.clone();

                    form.search_loading = true;
                }

                app.search_mods(
                    &cc.egui_ctx,
                    query,
                    "26.3".to_string(),
                    Some(LoaderKind::Fabric),
                );
            }
        }

        app.refresh_instances();

        app.reload_pack(&cc.egui_ctx);

        app.load_releases(&cc.egui_ctx);

        app.check_update(&cc.egui_ctx);

        Ok(app)
    }

    pub fn progress(&self, ctx: &egui::Context) -> Progress {
        let tx = self.tx.clone();

        let ctx = ctx.clone();

        Progress::new(
            0,
            Arc::new(move |update| {
                let _ = tx.send(Event::Progress(update));

                ctx.request_repaint();
            }),
        )
    }

    pub fn set_tab(&mut self, ctx: &egui::Context, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;

            self.tab_started = ctx.input(|input| input.time);

            ctx.request_repaint();
        }
    }

    pub fn refresh_instances(&mut self) {
        let game = self.launcher.game_dir();

        let instances = Instance::list(&game);

        let mut specs = HashSet::new();

        for instance in &instances {
            if !instance.config.ready {
                continue;
            }

            let kind = instance.config.loader.as_ref().map(|loader| loader.kind);

            specs.insert(VersionSpec::new(instance.config.minecraft.clone(), kind).slug());
        }

        self.installed_specs = specs;

        self.profiles = instances
            .into_iter()
            .filter(|instance| instance.config.kind != InstanceKind::Quick)
            .collect();

        self.profiles
            .sort_by_key(|instance| match instance.config.kind {
                InstanceKind::Managed => 0,

                _ => 1,
            });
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

        match kind {
            LoaderKind::Fabric => cache.fabric.as_deref(),

            LoaderKind::Quilt => cache.quilt.as_deref(),

            _ => None,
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
        self.loader_loading = true;

        let http = self.launcher.http.clone();

        let tx = self.tx.clone();

        let ctx_clone = ctx.clone();

        self.runtime.spawn(async move {
            let minecraft_clone = minecraft.clone();

            let fabric = okruga_core::loader::latest(&http, LoaderKind::Fabric, &minecraft)
                .await
                .ok();

            let quilt = okruga_core::loader::latest(&http, LoaderKind::Quilt, &minecraft_clone)
                .await
                .ok();

            let _ = tx.send(Event::Loaders {
                minecraft,

                fabric,

                quilt,
            });

            ctx_clone.request_repaint();
        });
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

    pub fn reload_pack(&mut self, ctx: &egui::Context) {
        let launcher = self.launcher.clone();

        let tx = self.tx.clone();

        let ctx = ctx.clone();

        self.runtime.spawn(async move {
            match launcher.load_pack().await {
                Ok(pack) => {
                    let status = launcher.pack_status(&pack);

                    let _ = tx.send(Event::Pack(Box::new(pack), status));
                }

                Err(error) => {
                    let _ = tx.send(Event::PackError(format!("{error:#}")));
                }
            }

            ctx.request_repaint();
        });
    }

    pub fn load_releases(&mut self, ctx: &egui::Context) {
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
        self.install_selected(ctx, false);
    }

    pub fn start_play(&mut self, ctx: &egui::Context) {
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

        self.busy = true;

        self.job = if launch {
            JobKind::Play
        } else {
            JobKind::Download
        };

        self.progress = None;

        self.stage = if launch {
            "Запуск".to_string()
        } else {
            "Загрузка".to_string()
        };

        self.message = None;

        self.runtime.spawn(async move {
            let result = async {
                let instance = launcher.quick_instance(&spec)?;

                if launch {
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

    pub fn play_pack(&mut self, ctx: &egui::Context) {
        if self.busy || self.playing {
            return;
        }
        let Some(pack) = self.pack.clone() else {
            return;
        };
        if self.account.is_none() {
            self.dialog = Dialog::Accounts;
            return;
        }
        match Instance::ensure_managed(&self.launcher.game_dir(), &pack) {
            Ok(instance) => self.play_profile(ctx, instance),
            Err(error) => self.message = Some(Message::error(format!("{error:#}"))),
        }
    }

    pub fn play_profile(&mut self, ctx: &egui::Context, instance: Instance) {
        if self.busy || self.playing {
            return;
        }

        let Some(account) = self.account.clone() else {
            self.dialog = Dialog::Accounts;

            return;
        };

        let launcher = self.launcher.clone();

        let progress = self.progress(ctx);

        let tx = self.tx.clone();

        let ctx_clone = ctx.clone();

        let memory = self.launcher.settings.memory_mb();

        self.busy = true;

        self.job = JobKind::Play;

        self.progress = None;

        self.stage = "Запуск".to_string();

        self.message = None;

        self.runtime.spawn(async move {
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

            ctx_clone.request_repaint();
        });
    }

    pub fn search_mods(
        &mut self,

        ctx: &egui::Context,

        query: String,

        minecraft: String,

        loader: Option<LoaderKind>,
    ) {
        let http = self.launcher.http.clone();

        let tx = self.tx.clone();

        let ctx_clone = ctx.clone();

        self.runtime.spawn(async move {
            let result = okruga_core::modrinth::search(&http, &query, &minecraft, loader, 8)
                .await
                .map_err(|error| format!("{error:#}"));

            let _ = tx.send(Event::ModSearch(result));

            ctx_clone.request_repaint();
        });
    }

    pub fn create_profile(&mut self, ctx: &egui::Context, form: &ProfileForm) {
        let spec = VersionSpec::new(form.minecraft.clone(), form.loader);

        let launcher = self.launcher.clone();

        let progress = self.progress(ctx);

        let tx = self.tx.clone();

        let ctx_clone = ctx.clone();

        let name = form.name.clone();

        let auto_connect = form.auto_connect;

        let server = optional(&form.server);

        let mods: Vec<String> = form.selected.iter().map(|(slug, _)| slug.clone()).collect();

        self.runtime.spawn(async move {
            match launcher
                .create_profile(&name, &spec, auto_connect, server, &mods, &progress)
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

    pub fn save_profile_edit(&mut self, mut instance: Instance, form: &ProfileForm) {
        instance.config.name = form.name.trim().to_string();

        instance.config.auto_connect = form.auto_connect;

        instance.config.server = optional(&form.server);

        instance.config.mods = form.mods.clone();

        instance.config.ready = false;

        match instance.save() {
            Ok(()) => {
                self.dialog = Dialog::None;

                self.refresh_instances();

                self.message = Some(Message::info("Профиль сохранён"));
            }

            Err(error) => self.message = Some(Message::error(format!("{error:#}"))),
        }
    }

    pub fn delete_profile(&mut self, instance: Instance) {
        match self.launcher.remove_instance(&instance) {
            Ok(()) => {
                self.dialog = Dialog::None;

                self.refresh_instances();

                self.message = Some(Message::info("Профиль удалён"));
            }

            Err(error) => self.message = Some(Message::error(format!("{error:#}"))),
        }
    }

    pub fn save_settings(&mut self, ctx: &egui::Context) {
        self.draft.apply_to(&mut self.launcher.settings);

        match self.launcher.save_settings() {
            Ok(()) => {
                self.message = Some(Message::info("Настройки сохранены"));

                self.draft = SettingsDraft::from_settings(&self.launcher.settings);

                self.update_checked = false;

                self.check_update(ctx);

                self.reload_pack(ctx);
            }

            Err(error) => self.message = Some(Message::error(format!("{error:#}"))),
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

    pub fn add_offline(&mut self, name: &str) {
        let name = name.trim();

        if name.is_empty()
            || name.chars().count() > 16
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.message = Some(Message::error(
                "Ник: 1–16 символов, латиница, цифры и подчёркивание",
            ));

            return;
        }

        let account = Account::offline(name);

        match self.accounts.add(account.clone()) {
            Ok(()) => {
                self.select_account(&account.id);

                self.dialog = Dialog::None;

                self.message = Some(Message::info(format!("Профиль {} добавлен", account.name)));
            }

            Err(error) => self.message = Some(Message::error(format!("{error:#}"))),
        }
    }

    pub fn remove_account(&mut self, id: &str) {
        if let Err(error) = self.accounts.remove(id) {
            self.message = Some(Message::error(format!("{error:#}")));

            return;
        }

        if self.account.as_ref().map(|account| account.id.as_str()) == Some(id) {
            self.account = self.accounts.selected(None).cloned();

            self.launcher.settings.last_account =
                self.account.as_ref().map(|account| account.id.clone());

            let _ = self.launcher.save_settings();
        }
    }

    pub fn log_path(&self) -> PathBuf {
        self.installed
            .as_ref()
            .map(|installed| installed.instance.log_file())
            .unwrap_or_else(|| {
                Instance::path(&self.launcher.game_dir(), MANAGED_SLUG)
                    .join("logs")
                    .join("latest.log")
            })
    }

    pub fn refresh_logs(&mut self, force: bool) {
        let now = now_ms();

        if !force && now.saturating_sub(self.last_log_read_ms) < 1000 {
            return;
        }

        self.last_log_read_ms = now;

        let mut path = self.log_path();

        if std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) == 0 {
            if let Some(installed) = &self.installed {
                path = installed.instance.launcher_log_file();
            }
        }

        let Ok(bytes) = std::fs::read(&path) else {
            self.logs.clear();

            return;
        };

        let text = String::from_utf8_lossy(&bytes);

        let total = text.lines().count();

        self.logs = text
            .lines()
            .skip(total.saturating_sub(2500))
            .map(str::to_string)
            .collect();
    }

    pub fn open_path(path: &Path) {
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("explorer").arg(path).spawn();
        }

        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("xdg-open").arg(path).spawn();
        }
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Pack(pack, status) => {
                    self.pack = Some(*pack);

                    self.status = status;

                    self.pack_error = None;

                    self.maybe_autoplay(ctx);
                }

                Event::PackError(error) => {
                    self.pack_error = Some(error);

                    self.pack = None;
                }

                Event::Releases(result) => match result {
                    Ok(releases) => {
                        let preferred = self
                            .pack
                            .as_ref()
                            .map(|pack| pack.minecraft.clone())
                            .filter(|minecraft| releases.contains(minecraft))
                            .or_else(|| releases.first().cloned());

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

                Event::Loaders {
                    minecraft,

                    fabric,

                    quilt,
                } => {
                    self.loader_cache
                        .insert(minecraft, LoaderCache { fabric, quilt });

                    self.loader_loading = false;
                }

                Event::Progress(update) => {
                    if !update.label.is_empty() {
                        self.stage = update.label.clone();
                    }

                    self.progress = Some(update);
                }

                Event::Installed(installed) => {
                    self.java = Some(installed.java.clone());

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

                    self.message = Some(Message::info(format!(
                        "Minecraft запущен{}",
                        pid.map(|id| format!(" · PID {id}")).unwrap_or_default()
                    )));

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

                    self.message = Some(Message::info(match code {
                        Some(code) => format!("Minecraft завершился с кодом {code}"),

                        None => "Minecraft завершился".to_string(),
                    }));
                }

                Event::Failed(error) => {
                    self.busy = false;

                    self.playing = false;

                    self.job = JobKind::None;

                    self.progress = None;

                    self.stage.clear();

                    self.message = Some(Message::error(error));

                    if let Dialog::Profile(form) = &mut self.dialog {
                        form.busy = false;
                    }
                }

                Event::Status(text) => {
                    self.message = Some(Message::info(text));
                }

                Event::ModSearch(result) => {
                    if let Dialog::Profile(form) = &mut self.dialog {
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

                Event::ProfileCreated(result) => match result {
                    Ok(_) => {
                        self.dialog = Dialog::None;

                        self.refresh_instances();

                        self.message = Some(Message::info("Профиль создан"));
                    }

                    Err(error) => {
                        if let Dialog::Profile(form) = &mut self.dialog {
                            form.busy = false;
                        }

                        self.message = Some(Message::error(error));
                    }
                },

                Event::UpdateAvailable(info) => {
                    self.update = info;
                }
                Event::InstancesChanged => {
                    self.refresh_instances();
                }
            }
        }
    }

    fn maybe_autoplay(&mut self, ctx: &egui::Context) {
        if self.autoplay_done {
            return;
        }
        if self.autoplay_pack && self.pack.is_some() {
            self.autoplay_done = true;
            self.play_pack(ctx);
            return;
        }
        if self.autoplay && self.pack.is_some() && self.selected_spec().is_some() {
            self.autoplay_done = true;
            self.start_play(ctx);
        }
    }

    fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        let (home, profiles, settings, play, accounts) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::F1),
                input.key_pressed(egui::Key::F2),
                input.key_pressed(egui::Key::F3),
                input.key_pressed(egui::Key::F5),
                input.key_pressed(egui::Key::F6),
            )
        });

        if home {
            self.set_tab(ctx, Tab::Home);
        }

        if profiles {
            self.set_tab(ctx, Tab::Profiles);
        }

        if settings {
            self.set_tab(ctx, Tab::Settings);
        }

        if play {
            self.start_play(ctx);
        }

        if accounts {
            self.dialog = Dialog::Accounts;
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(232.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(14, 18)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());

                    theme::logo(ui.painter(), rect, theme::ACCENT);

                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("ОКРУГА")
                                .font(theme::display(18.0))
                                .color(theme::TEXT),
                        );

                        ui.label(
                            egui::RichText::new("лаунчер сервера")
                                .font(theme::proportional(10.0))
                                .color(theme::MUTED),
                        );
                    });
                });

                ui.add_space(26.0);

                for tab in [Tab::Home, Tab::Profiles, Tab::Settings] {
                    if theme::nav_item(ui, tab.label(), tab.icon(), tab.label(), self.tab == tab)
                        .clicked()
                    {
                        self.set_tab(ctx, tab);
                    }
                }

                ui.add_space(22.0);

                theme::divider(ui);

                ui.add_space(14.0);

                theme::label(ui, "СБОРКА", 10.0, theme::FAINT);

                if let Some(pack) = &self.pack {
                    theme::label(
                        ui,
                        &format!("Округа · #{}", pack.revision),
                        13.0,
                        theme::TEXT,
                    );

                    theme::status_dot(
                        ui,
                        match self.status {
                            PackStatus::Current => theme::GREEN,

                            PackStatus::Update { .. } => theme::ACCENT,

                            PackStatus::Missing => theme::FAINT,
                        },
                        match self.status {
                            PackStatus::Current => "готова",

                            PackStatus::Update { .. } => "есть обновление",

                            PackStatus::Missing => "не установлена",
                        },
                    );
                } else {
                    theme::label(ui, "манифест не загружен", 12.0, theme::MUTED);
                }

                if let Some(update) = self.update.clone() {
                    ui.add_space(8.0);
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 28.0),
                        egui::Sense::click(),
                    );
                    if response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            egui::CornerRadius::same(8),
                            theme::SURFACE_2,
                        );
                    }
                    theme::icon(
                        ui.painter(),
                        egui::Rect::from_center_size(
                            egui::pos2(rect.left() + 14.0, rect.center().y),
                            egui::vec2(14.0, 14.0),
                        ),
                        Icon::Download,
                        theme::ACCENT,
                    );
                    ui.painter().text(
                        egui::pos2(rect.left() + 30.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        format!("Обновление {}", update.version),
                        theme::proportional(11.5),
                        theme::ACCENT,
                    );
                    if response.clicked() {
                        let _ = webbrowser::open(&update.url);
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.label(
                        egui::RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                            .font(theme::proportional(10.0))
                            .color(theme::FAINT),
                    );

                    ui.add_space(10.0);

                    self.account_card(ui);
                });
            });
    }

    fn account_card(&mut self, ui: &mut egui::Ui) {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 62.0), egui::Sense::click());

        let hover = ui.ctx().animate_bool_with_time(
            egui::Id::new("account-card"),
            response.hovered(),
            0.12,
        );

        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(10),
            theme::lerp(theme::SURFACE, theme::SURFACE_3, hover),
        );

        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(10),
            egui::Stroke::new(1.0, theme::BORDER),
            egui::StrokeKind::Inside,
        );

        let avatar = egui::Rect::from_center_size(
            egui::Pos2::new(rect.left() + 31.0, rect.center().y),
            egui::vec2(34.0, 34.0),
        );

        ui.painter()
            .circle_filled(avatar.center(), 17.0, theme::ACCENT_DIM);

        let initial = self
            .account
            .as_ref()
            .map(|account| account.name.chars().next().unwrap_or('?'))
            .unwrap_or('?');

        ui.painter().text(
            avatar.center(),
            egui::Align2::CENTER_CENTER,
            initial.to_uppercase().to_string(),
            theme::proportional(15.0),
            theme::TEXT,
        );

        let name = self
            .account
            .as_ref()
            .map(|account| account.name.as_str())
            .unwrap_or("Войти");

        ui.painter().text(
            egui::Pos2::new(rect.left() + 58.0, rect.center().y - 8.0),
            egui::Align2::LEFT_CENTER,
            name,
            theme::proportional(13.5),
            theme::TEXT,
        );

        let subtitle = self
            .account
            .as_ref()
            .map(|account| format!("{} · сменить", account.kind.label()))
            .unwrap_or_else(|| "офлайн-профиль".to_string());

        ui.painter().text(
            egui::Pos2::new(rect.left() + 58.0, rect.center().y + 9.0),
            egui::Align2::LEFT_CENTER,
            subtitle,
            theme::proportional(10.5),
            theme::MUTED,
        );

        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        if response.clicked() {
            self.dialog = Dialog::Accounts;
        }
    }

    fn content(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(30, 24)),
            )
            .show(ctx, |ui| {
                let dt = ctx.input(|input| input.stable_dt).min(0.1);

                theme::paint_canvas(ui, &mut self.snow, dt, self.tab == Tab::Home);

                let fade = ((ctx.input(|input| input.time) - self.tab_started) / 0.16)
                    .clamp(0.0, 1.0) as f32;

                ui.set_opacity(if self.tab_started == 0.0 { 1.0 } else { fade });

                if self.tab_started != 0.0 && fade < 1.0 {
                    ui.add_space((1.0 - fade) * 6.0);
                }

                match self.tab {
                    Tab::Home => views::home(self, ui),

                    Tab::Profiles => views::profiles(self, ui),

                    Tab::Settings => views::settings(self, ui),
                }

                if let Some(message) = &self.message {
                    views::toast(ui, message);
                }
            });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if !matches!(self.dialog, Dialog::None) {
            theme::modal_backdrop(ctx);
        }
        let dialog = std::mem::replace(&mut self.dialog, Dialog::None);

        match dialog {
            Dialog::None => {}

            Dialog::Accounts => self.accounts_dialog(ctx),

            Dialog::Offline => self.offline_dialog(ctx),

            Dialog::Update { installed } => self.update_dialog(ctx, installed),

            Dialog::Profile(form) => self.profile_dialog(ctx, form),

            Dialog::DeleteProfile(instance) => self.delete_dialog(ctx, instance),
            Dialog::Crash { code, log } => self.crash_dialog(ctx, code, log),
        }
    }

    fn accounts_dialog(&mut self, ctx: &egui::Context) {
        let mut select = None;
        let mut remove = None;
        let mut offline = false;
        let mut close = false;
        dialog_window(ctx, "Аккаунты", 450.0, |ui| {
            theme::label(ui, "ОФЛАЙН-ВХОД", 9.5, theme::FAINT);
            theme::label(
                ui,
                "Ник и UUID создаются локально. Сервер «Округа» работает в офлайн-режиме.",
                11.0,
                theme::MUTED,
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
                    egui::Color32::from_rgba_unmultiplied(214, 164, 76, 24)
                } else if hover > 0.01 {
                    theme::SURFACE
                } else {
                    egui::Color32::TRANSPARENT
                };
                painter.rect_filled(rect, egui::CornerRadius::same(10), fill);
                if selected {
                    painter.rect_stroke(
                        rect,
                        egui::CornerRadius::same(10),
                        egui::Stroke::new(1.0, theme::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                }
                let avatar = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + 34.0, rect.center().y),
                    egui::vec2(36.0, 36.0),
                );
                painter.circle_filled(avatar.center(), 18.0, theme::ACCENT_DIM);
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
                    theme::TEXT,
                );
                painter.text(
                    egui::pos2(rect.left() + 62.0, rect.center().y - 8.0),
                    egui::Align2::LEFT_CENTER,
                    &account.name,
                    theme::proportional(14.0),
                    theme::TEXT,
                );
                painter.text(
                    egui::pos2(rect.left() + 62.0, rect.center().y + 10.0),
                    egui::Align2::LEFT_CENTER,
                    format!(
                        "Офлайн-профиль · {}",
                        &account.uuid[..8.min(account.uuid.len())]
                    ),
                    theme::proportional(10.5),
                    theme::MUTED,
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
                    trash_rect.shrink(8.0),
                    Icon::Trash,
                    if trash.hovered() {
                        theme::RED
                    } else {
                        theme::FAINT
                    },
                );
                if selected {
                    let check = egui::Rect::from_center_size(
                        egui::pos2(rect.right() - 56.0, rect.center().y),
                        egui::vec2(16.0, 16.0),
                    );
                    theme::icon(ui.painter(), check, Icon::Check, theme::ACCENT);
                }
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
                    theme::label(ui, "Пока нет ни одного аккаунта", 12.0, theme::MUTED);
                });
            }

            ui.add_space(6.0);
            theme::divider(ui);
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
        }
        if let Some(id) = remove {
            self.remove_account(&id);
        }
        if offline {
            self.offline_name.clear();
            self.dialog = Dialog::Offline;
        } else if !close {
            self.dialog = Dialog::Accounts;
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
                    .circle_filled(avatar.center(), 24.0, theme::ACCENT_DIM);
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
                    theme::TEXT,
                );
                ui.add_space(56.0);
                ui.vertical(|ui| {
                    theme::label(ui, "Профиль для игры", 13.0, theme::TEXT);
                    theme::label(ui, "UUID создастся автоматически", 10.5, theme::MUTED);
                });
            });
            ui.add_space(8.0);
            theme::label(ui, "Ник", 11.0, theme::MUTED);
            ui.add(egui::TextEdit::singleline(&mut self.offline_name).desired_width(f32::INFINITY));
            theme::label(
                ui,
                "Например: Steve. 1–16 символов: латиница, цифры, подчёркивание",
                10.5,
                theme::FAINT,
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
            self.add_offline(&name);
        } else if !cancel {
            self.dialog = Dialog::Offline;
        }
    }

    fn update_dialog(&mut self, ctx: &egui::Context, installed: u64) {
        let mut update = false;

        let mut later = false;

        let new_revision = self.pack.as_ref().map(|pack| pack.revision).unwrap_or(0);

        dialog_window(ctx, "Обновление сборки", 430.0, |ui| {
            theme::label(
                ui,
                &format!("Установлена ревизия {installed}, доступна {new_revision}."),
                13.0,
                theme::TEXT,
            );

            theme::label(
                ui,
                "Скачать обновление? Личные моды сохранятся.",
                11.0,
                theme::MUTED,
            );

            ui.add_space(4.0);

            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Обновить и играть").color(theme::ACCENT_INK),
                        )
                        .fill(theme::ACCENT),
                    )
                    .clicked()
                {
                    update = true;
                }

                if ui.button("Позже").clicked() {
                    later = true;
                }
            });
        });

        if update {
            self.install_selected(ctx, true);
        } else if !later {
            self.dialog = Dialog::Update { installed };
        }
    }

    fn profile_dialog(&mut self, ctx: &egui::Context, mut form: ProfileForm) {
        let editing = matches!(form.mode, ProfileMode::Edit(_));

        let mut submit = false;

        let mut cancel = false;

        let mut do_search = false;

        let width = 560.0;

        dialog_window(
            ctx,
            if editing {
                "Профиль"
            } else {
                "Новый профиль"
            },
            width,
            |ui| {
                theme::label(ui, "Название", 11.0, theme::MUTED);

                ui.add(
                    egui::TextEdit::singleline(&mut form.name)
                        .hint_text("Например, С выживанием")
                        .desired_width(f32::INFINITY),
                );

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        theme::label(ui, "Версия Minecraft", 11.0, theme::MUTED);

                        if editing {
                            theme::label(ui, &form.minecraft, 13.0, theme::TEXT);
                        } else {
                            ui.add(
                                egui::TextEdit::singleline(&mut form.minecraft)
                                    .desired_width(160.0),
                            );
                        }
                    });

                    ui.add_space(12.0);

                    ui.vertical(|ui| {
                        theme::label(ui, "Загрузчик", 11.0, theme::MUTED);

                        ui.horizontal(|ui| {
                            for (kind, label) in [
                                (None, "Vanilla"),
                                (Some(LoaderKind::Fabric), "Fabric"),
                                (Some(LoaderKind::Quilt), "Quilt"),
                            ] {
                                if ui
                                    .add_enabled(
                                        !editing,
                                        egui::Button::new(label).selected(form.loader == kind),
                                    )
                                    .clicked()
                                {
                                    form.loader = kind;
                                }
                            }
                        });
                    });
                });

                ui.add_space(4.0);

                ui.checkbox(&mut form.auto_connect, "Подключаться к серверу при запуске");

                if form.auto_connect {
                    ui.add(
                        egui::TextEdit::singleline(&mut form.server)
                            .hint_text("play.example.net:25565")
                            .desired_width(f32::INFINITY),
                    );
                }

                ui.add_space(4.0);

                theme::label(ui, "Моды Modrinth", 11.0, theme::MUTED);

                if editing {
                    let mut remove_index = None;

                    for (index, profile_mod) in form.mods.iter().enumerate() {
                        ui.horizontal(|ui| {
                            theme::label(ui, &profile_mod.name, 12.0, theme::TEXT);

                            if ui.small_button("Убрать").clicked() {
                                remove_index = Some(index);
                            }
                        });
                    }

                    if let Some(index) = remove_index {
                        form.mods.remove(index);
                    }
                } else if form.loader.is_none() {
                    theme::label(
                        ui,
                        "Моды доступны только с Fabric или Quilt.",
                        11.0,
                        theme::FAINT,
                    );
                } else {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut form.search_query)
                                .hint_text("Поиск: sodium, iris, lithium…")
                                .desired_width(f32::INFINITY),
                        );

                        if ui.button("Найти").clicked() && !form.search_query.trim().is_empty()
                        {
                            do_search = true;
                        }
                    });

                    if form.search_loading {
                        ui.horizontal(|ui| {
                            ui.spinner();

                            theme::label(ui, "Ищем моды…", 10.5, theme::MUTED);
                        });
                    }

                    if let Some(error) = &form.search_error {
                        theme::label(ui, error, 10.5, theme::RED);
                    }

                    if !form.search_results.is_empty() {
                        let mut add = None;

                        egui::Frame::new()
                            .fill(theme::SURFACE)
                            .stroke(egui::Stroke::new(1.0, theme::BORDER))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for (index, hit) in form.search_results.iter().take(2).enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.set_max_width(ui.available_width() - 90.0);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&hit.title)
                                                        .font(theme::proportional(12.5))
                                                        .color(theme::TEXT),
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
                                                    .color(theme::MUTED),
                                                )
                                                .wrap(),
                                            );
                                        });
                                        if ui.small_button("Добавить").clicked() {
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

                            form.search_results.clear();
                        }
                    }

                    if !form.selected.is_empty() {
                        let mut remove_selected = None;

                        for (index, (slug, title)) in form.selected.iter().enumerate() {
                            ui.horizontal(|ui| {
                                theme::label(ui, title, 11.5, theme::TEXT);

                                theme::label(ui, slug, 9.5, theme::FAINT);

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

                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let can_submit = !form.busy
                        && !form.name.trim().is_empty()
                        && (!form.auto_connect || !form.server.trim().is_empty());

                    if ui
                        .add_enabled(
                            can_submit,
                            egui::Button::new(
                                egui::RichText::new(if editing {
                                    "Сохранить"
                                } else {
                                    "Создать профиль"
                                })
                                .color(theme::ACCENT_INK),
                            )
                            .fill(theme::ACCENT),
                        )
                        .clicked()
                    {
                        submit = true;
                    }

                    if ui.button("Отмена").clicked() {
                        cancel = true;
                    }

                    if form.busy {
                        ui.spinner();
                    }
                });
            },
        );

        if do_search {
            form.search_loading = true;

            form.search_error = None;

            let query = form.search_query.clone();

            let minecraft = form.minecraft.clone();

            let loader = form.loader;

            self.search_mods(ctx, query, minecraft, loader);

            self.dialog = Dialog::Profile(form);

            return;
        }

        if submit {
            if let ProfileMode::Edit(instance) = &form.mode {
                let instance = instance.as_ref().clone();

                self.save_profile_edit(instance, &form);
            } else {
                form.busy = true;

                self.create_profile(ctx, &form);

                self.dialog = Dialog::Profile(form);
            }
        } else if !cancel {
            self.dialog = Dialog::Profile(form);
        }
    }

    fn crash_dialog(&mut self, ctx: &egui::Context, code: i32, log: PathBuf) {
        let mut open_folder = false;
        let mut open_log = false;
        let mut close = false;
        dialog_window(
            ctx,
            "Minecraft завершился с ошибкой",
            480.0,
            |ui| {
                ui.label(
                    egui::RichText::new(format!("Код выхода: {code}"))
                        .font(theme::proportional(13.0))
                        .color(theme::RED),
                );
                theme::label(
                    ui,
                    "Игра закрылась аварийно. Откройте лог, чтобы понять причину.",
                    11.5,
                    theme::MUTED,
                );
                theme::label(ui, &log.display().to_string(), 9.5, theme::FAINT);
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
            if let Some(parent) = log.parent() {
                App::open_path(parent);
            }
        }
        if !close && !open_log && !open_folder {
            self.dialog = Dialog::Crash { code, log };
        }
    }

    fn delete_dialog(&mut self, ctx: &egui::Context, instance: Instance) {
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
                theme::TEXT,
            );

            theme::label(
                ui,
                "Миры и настройки этого профиля тоже исчезнут.",
                11.0,
                theme::MUTED,
            );

            ui.add_space(4.0);

            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Удалить").color(egui::Color32::WHITE),
                        )
                        .fill(theme::RED),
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
            self.delete_profile(instance);
        } else if !cancel {
            self.dialog = Dialog::DeleteProfile(instance);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events(ctx);

        self.handle_hotkeys(ctx);

        self.sidebar(ctx);

        self.content(ctx);

        self.dialogs(ctx);

        if self.tab == Tab::Home || self.playing || self.busy {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
}

fn dialog_window(ctx: &egui::Context, title: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Window::new(title)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .collapsible(false)
        .resizable(false)
        .default_width(width)
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE_2)
                .stroke(egui::Stroke::new(1.0, theme::BORDER))
                .corner_radius(egui::CornerRadius::same(14))
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(width - 36.0);

            ui.set_min_width(width - 80.0);

            egui::ScrollArea::vertical().max_height(640.0).show(ui, add);
        });
}

fn shorten(value: &str, limit: usize) -> String {
    let mut text: String = value.chars().take(limit).collect();

    if value.chars().count() > limit {
        text.push('…');
    }

    text
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
