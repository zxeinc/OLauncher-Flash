#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod theme;
mod views;

use app::{App, SettingsTab, Tab};
use eframe::egui;
use okruga_core::{Paths, Settings};
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    // Один экземпляр лаунчера: порт как локальный мьютекс.
    let _single_instance = match std::net::TcpListener::bind(("127.0.0.1", 38271)) {
        Ok(listener) => listener,
        Err(_) => {
            let _ = rfd::MessageDialog::new()
                .set_title("Округа")
                .set_description("Лаунчер уже запущен. Закройте его или используйте открытое окно.")
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
    };
    let args = Args::parse();
    let settings = args
        .dir
        .clone()
        .and_then(|root| Paths::discover(Some(root)).ok())
        .map(|paths| Settings::load(&paths.settings_file()))
        .unwrap_or_default();

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([
            settings.window_width.max(980) as f32,
            settings.window_height.max(600) as f32,
        ])
        .with_min_inner_size([980.0, 600.0])
        .with_position([80.0, 50.0])
        .with_title("Округа");
    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Округа",
        options,
        Box::new(move |cc| {
            let app = App::with_options(
                cc,
                args.dir.clone(),
                args.tab,
                args.settings_tab,
                args.play,
                args.play_pack,
                args.accounts,
                args.new_profile,
                args.mod_search.clone(),
                args.crash_demo,
            )
            .map_err(|error| {
                Box::new(std::io::Error::other(format!("{error:#}")))
                    as Box<dyn std::error::Error + Send + Sync>
            })?;
            Ok(Box::new(app))
        }),
    )
}

struct Args {
    dir: Option<PathBuf>,
    tab: Tab,
    settings_tab: SettingsTab,
    play: bool,
    play_pack: bool,
    accounts: bool,
    new_profile: bool,
    mod_search: Option<String>,

    crash_demo: bool,
}
impl Args {
    fn parse() -> Self {
        let mut args = Self {
            dir: None,
            tab: Tab::Home,
            settings_tab: SettingsTab::General,
            play: false,
            play_pack: false,
            accounts: false,
            new_profile: false,
            mod_search: None,

            crash_demo: false,
        };
        let mut iterator = std::env::args().skip(1);
        while let Some(argument) = iterator.next() {
            match argument.as_str() {
                "-d" | "--dir" => args.dir = iterator.next().map(PathBuf::from),
                "--play" => args.play = true,
                "--play-pack" => args.play_pack = true,
                "--accounts" => args.accounts = true,
                "--new-profile" => args.new_profile = true,
                "--mod-search" => args.mod_search = Some(iterator.next().unwrap_or_default()),
                "--crash-demo" => args.crash_demo = true,
                "--settings-tab" => {
                    args.settings_tab = match iterator.next().as_deref() {
                        Some("paths") => SettingsTab::Paths,
                        Some("accounts") => SettingsTab::Accounts,
                        Some("logs") => SettingsTab::Logs,
                        _ => SettingsTab::General,
                    }
                }
                "--tab" => {
                    args.tab = match iterator.next().as_deref() {
                        Some("profiles") => Tab::Profiles,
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
                            "settings" | "logs" => Tab::Settings,
                            _ => Tab::Home,
                        };
                    }
                }
            }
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
