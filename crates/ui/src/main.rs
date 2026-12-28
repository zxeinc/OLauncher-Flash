#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod images;
mod logtail;
mod theme;
mod views;

use app::{App, SettingsTab, Tab};
use eframe::egui;
use fs2::FileExt;
use okruga_core::{Paths, Settings};
use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

/// Блокировка единственного экземпляра через файл в temp: не зависит от
/// занятости TCP-порта другими программами и снимается ОС при выходе.
fn acquire_instance_lock() -> std::io::Result<Option<File>> {
    lock_file(&std::env::temp_dir().join("okruga-launcher.lock"))
}

fn lock_file(path: &std::path::Path) -> std::io::Result<Option<File>> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock_exclusive() {
        Ok(()) => Ok(Some(file)),
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || matches!(error.raw_os_error(), Some(32 | 33)) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn main() -> eframe::Result<()> {
    // Один экземпляр лаунчера: файловая блокировка, а не фиксированный порт.
    let _single_instance = match acquire_instance_lock() {
        Ok(Some(file)) => file,
        Ok(None) => {
            let _ = rfd::MessageDialog::new()
                .set_title("Округа")
                .set_description("Лаунчер уже запущен. Закройте его или используйте открытое окно.")
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
        Err(error) => {
            let _ = rfd::MessageDialog::new()
                .set_title("Округа")
                .set_description(format!("Не удалось проверить запущенные копии: {error}"))
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
    };
    let args = Args::parse();
    let settings = load_initial_settings(args.dir.clone());

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([
            settings.window_width.max(980) as f32,
            settings.window_height.max(600) as f32,
        ])
        .with_min_inner_size([980.0, 600.0])
        .with_position([80.0, 50.0])
        .with_title("OLauncher Flash");
    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "OLauncher Flash",
        options,
        Box::new(move |cc| {
            let mut app = App::with_options(
                cc,
                args.dir.clone(),
                args.tab,
                args.settings_tab,
                args.play,
                args.accounts,
                args.new_profile,
                args.mod_search.clone(),
                args.crash_demo,
            )
            .map_err(|error| {
                Box::new(std::io::Error::other(format!("{error:#}")))
                    as Box<dyn std::error::Error + Send + Sync>
            })?;
            if let Some(slug) = args.mod_details.clone() {
                app.open_mod_details_slug(
                    &cc.egui_ctx,
                    okruga_core::modrinth::SearchHit {
                        slug,
                        ..Default::default()
                    },
                );
            }
            Ok(Box::new(app))
        }),
    )
}

/// Начальные настройки для размера окна до запуска eframe. Должны учитывать
/// и `-d`, и портативный/обычный корень (иначе размер окна не запоминался).
fn load_initial_settings(dir: Option<PathBuf>) -> Settings {
    Paths::discover(dir)
        .ok()
        .map(|paths| Settings::load(&paths.settings_file()))
        .unwrap_or_default()
}

struct Args {
    dir: Option<PathBuf>,
    tab: Tab,
    settings_tab: SettingsTab,
    play: bool,
    accounts: bool,
    new_profile: bool,
    mod_search: Option<String>,
    mod_details: Option<String>,
    crash_demo: bool,
}

impl Args {
    fn parse() -> Self {
        let mut args = Self {
            dir: None,
            tab: Tab::Profiles,
            settings_tab: SettingsTab::General,
            play: false,
            accounts: false,
            new_profile: false,
            mod_search: None,
            mod_details: None,
            crash_demo: false,
        };
        let mut iterator = std::env::args().skip(1);
        let mut settings_tab_set = false;
        while let Some(argument) = iterator.next() {
            match argument.as_str() {
                "-d" | "--dir" => args.dir = iterator.next().map(PathBuf::from),
                "--play" => args.play = true,
                "--accounts" => args.accounts = true,
                "--new-profile" => args.new_profile = true,
                "--mod-search" => args.mod_search = Some(iterator.next().unwrap_or_default()),
                "--mod-details" => args.mod_details = Some(iterator.next().unwrap_or_default()),
                "--crash-demo" => args.crash_demo = true,
                "--settings-tab" => {
                    args.settings_tab = match iterator.next().as_deref() {
                        Some("appearance") => SettingsTab::Appearance,
                        Some("paths") => SettingsTab::Paths,
                        Some("accounts") => SettingsTab::Accounts,
                        Some("logs") => SettingsTab::Logs,
                        _ => SettingsTab::General,
                    };
                    settings_tab_set = true;
                }
                "--tab" => {
                    args.tab = match iterator.next().as_deref() {
                        Some("home") | Some("versions") => Tab::Home,
                        Some("profiles") => Tab::Profiles,
                        Some("mods") => Tab::Mods,
                        Some("builds") | Some("json") => Tab::Builds,
                        Some("settings") | Some("logs") => Tab::Settings,
                        _ => Tab::Home,
                    }
                }
                other => {
                    if let Some(value) = other.strip_prefix("--dir=") {
                        args.dir = Some(PathBuf::from(value));
                    } else if let Some(value) = other.strip_prefix("--tab=") {
                        args.tab = match value {
                            "profiles" => Tab::Profiles,
                            "mods" => Tab::Mods,
                            "builds" | "json" => Tab::Builds,
                            "settings" | "logs" => Tab::Settings,
                            _ => Tab::Home,
                        };
                    }
                }
            }
        }
        if settings_tab_set {
            args.tab = Tab::Settings;
        }
        args
    }
}

fn load_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../assets/okruga.png"))
        .ok()?
        .to_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_lock_is_rejected() {
        let path = std::env::temp_dir().join(format!("okruga-test-{}.lock", std::process::id()));
        let first = lock_file(&path)
            .expect("lock file")
            .expect("первый экземпляр должен получить блокировку");
        assert!(lock_file(&path).expect("вторая попытка").is_none());
        drop(first);
        let again = lock_file(&path)
            .expect("после release")
            .expect("блокировка должна освобождаться");
        drop(again);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn initial_settings_load_saved_window_size() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-main-settings-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = Settings {
            window_width: 1440,
            window_height: 900,
            ..Settings::default()
        };
        settings.save(&dir.join("settings.json")).unwrap();
        let loaded = load_initial_settings(Some(dir.clone()));
        assert_eq!(loaded.window_width, 1440);
        assert_eq!(loaded.window_height, 900);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
