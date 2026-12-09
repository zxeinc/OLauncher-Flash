//! Сборка аргументов Java и запуск Minecraft.

use crate::libraries::{self, LibraryFile};
use crate::meta::{argument_values, Env, Version};
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Child;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct LaunchAccount {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub user_type: String,
    pub xuid: Option<String>,
    pub client_id: Option<String>,
}

impl LaunchAccount {
    pub fn offline(name: &str) -> Self {
        Self {
            name: name.to_string(),
            uuid: crate::hashes::offline_uuid(name),
            access_token: "0".to_string(),
            user_type: "legacy".to_string(),
            xuid: None,
            client_id: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LaunchRequest {
    pub java: PathBuf,
    pub game_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub libraries_dir: PathBuf,
    pub natives_dir: PathBuf,
    pub client_jar: PathBuf,
    pub version: Version,
    pub version_name: String,
    pub memory_mb: u32,
    pub width: u32,
    pub height: u32,
    /// `host` или `host:port`. `None` — обычное меню игры.
    pub server: Option<String>,
    pub extra_jvm: Vec<String>,
    pub extra_game: Vec<String>,
    pub demo: bool,
    pub account: LaunchAccount,
}

#[derive(Clone, Debug)]
pub struct PreparedCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

pub struct GameProcess {
    pub child: Child,
    pub log_path: PathBuf,
}

/// Убирает первый экран Accessibility и предупреждение мультиплеера, иначе
/// Quick Play не доходит до подключения к серверу.
pub fn ensure_launch_options(game_dir: &Path) -> Result<()> {
    let path = game_dir.join("options.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let defaults = [
        ("onboardAccessibility", "false"),
        ("skipMultiplayerWarning", "true"),
    ];
    for (key, value) in defaults {
        let prefix = format!("{key}:");
        let replacement = format!("{key}:{value}");
        if let Some(line) = lines
            .iter_mut()
            .find(|line| line.trim_start().starts_with(&prefix))
        {
            *line = replacement;
        } else {
            lines.push(replacement);
        }
    }
    let result = format!("{}\n", lines.join("\n"));
    std::fs::write(&path, result)
        .with_context(|| format!("не удалось записать {}", path.display()))?;
    Ok(())
}

/// Готовит команду запуска: распаковывает нативы, собирает classpath,
/// подставляет значения в аргументы Mojang.
pub fn prepare(
    request: &LaunchRequest,
    libraries: &[LibraryFile],
    logging_file: Option<&Path>,
) -> Result<PreparedCommand> {
    let mut env = Env::current();
    let mut vanilla_jvm: Vec<String> = request
        .version
        .arguments
        .jvm
        .iter()
        .flat_map(|argument| argument_values(argument, &env))
        .collect();
    if vanilla_jvm.is_empty() {
        vanilla_jvm = vec![
            "-Djava.library.path=${natives_directory}".to_string(),
            "-cp".to_string(),
            "${classpath}".to_string(),
        ];
    }

    // В новых версиях Minecraft нативы распаковываются в подкаталог `java`:
    // версия сама просит `-Djava.library.path=${natives_directory}/java`.
    let natives_dir = if vanilla_jvm
        .iter()
        .any(|argument| argument.contains("${natives_directory}/java"))
    {
        request.natives_dir.join("java")
    } else {
        request.natives_dir.clone()
    };
    let extracted = libraries::extract_natives(libraries, &natives_dir)?;
    log::debug!("распаковано нативных файлов: {extracted}");

    let classpath = libraries::classpath(libraries, &request.client_jar);
    let mut values = HashMap::new();
    values.insert("auth_player_name", request.account.name.clone());
    values.insert("version_name", request.version_name.clone());
    values.insert(
        "game_directory",
        request.game_dir.to_string_lossy().to_string(),
    );
    values.insert(
        "assets_root",
        request.assets_dir.to_string_lossy().to_string(),
    );
    values.insert(
        "assets_index_name",
        request.version.asset_name().to_string(),
    );
    values.insert("auth_uuid", request.account.uuid.clone());
    values.insert("auth_access_token", request.account.access_token.clone());
    values.insert(
        "auth_session",
        format!("token:{}", request.account.access_token),
    );
    values.insert("user_type", request.account.user_type.clone());
    values.insert(
        "version_type",
        if request.version.kind.is_empty() {
            "release".to_string()
        } else {
            request.version.kind.clone()
        },
    );
    values.insert(
        "natives_directory",
        request.natives_dir.to_string_lossy().to_string(),
    );
    values.insert("launcher_name", "okruga".to_string());
    values.insert("launcher_version", env!("CARGO_PKG_VERSION").to_string());
    values.insert("classpath", classpath);
    values.insert(
        "classpath_separator",
        if cfg!(windows) { ";" } else { ":" }.to_string(),
    );
    values.insert(
        "library_directory",
        request.libraries_dir.to_string_lossy().to_string(),
    );
    values.insert("resolution_width", request.width.to_string());
    values.insert("resolution_height", request.height.to_string());
    values.insert("user_properties", "{}".to_string());
    values.insert(
        "clientid",
        request.account.client_id.clone().unwrap_or_default(),
    );
    values.insert(
        "auth_xuid",
        request.account.xuid.clone().unwrap_or_default(),
    );
    values.insert(
        "demo",
        if request.demo { "true" } else { "false" }.to_string(),
    );
    values.insert(
        "game_assets",
        request
            .assets_dir
            .join("virtual/legacy")
            .to_string_lossy()
            .to_string(),
    );
    if let Some(path) = logging_file {
        values.insert("path", path.to_string_lossy().to_string());
    }

    let quick_play_address = request.server.as_ref().map(|server| {
        let (host, port) = split_server(server);
        if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        }
    });
    let modern_quick_play = request.version.arguments.game.iter().any(|argument| {
        let values = match argument {
            crate::meta::model::Argument::Plain(value) => vec![value.clone()],
            crate::meta::model::Argument::Conditional { value, .. } => value.to_vec(),
        };
        values.iter().any(|value| value == "--quickPlayMultiplayer")
    });
    if modern_quick_play {
        if let Some(address) = &quick_play_address {
            env.features
                .insert("is_quick_play_multiplayer".to_string(), true);
            env.features
                .insert("has_quick_plays_support".to_string(), true);
            values.insert("quickPlayMultiplayer", address.clone());
            let path = request.game_dir.join("logs").join("quickplay.json");
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            values.insert("quickPlayPath", path.to_string_lossy().to_string());
        }
    }

    let mut jvm: Vec<String> = vec![
        format!("-Xmx{}M", request.memory_mb.clamp(512, 65536)),
        format!("-Xms{}M", request.memory_mb.clamp(512, 1024)),
    ];
    jvm.extend(vanilla_jvm);
    if let (Some(logging), Some(file)) = (&request.version.logging, logging_file) {
        if let Some(client) = &logging.client {
            jvm.push(client.argument.replace("${path}", &file.to_string_lossy()));
        }
    }
    jvm.extend(request.extra_jvm.iter().cloned());

    let mut game: Vec<String> = if !request.version.arguments.game.is_empty() {
        request
            .version
            .arguments
            .game
            .iter()
            .flat_map(|argument| argument_values(argument, &env))
            .collect()
    } else if let Some(legacy) = &request.version.legacy_arguments {
        legacy.split_whitespace().map(str::to_string).collect()
    } else {
        Vec::new()
    };
    game.extend(request.extra_game.iter().cloned());

    if !modern_quick_play {
        if let Some(server) = &request.server {
            if !game.iter().any(|argument| argument == "--server") {
                let (host, port) = split_server(server);
                game.push("--server".to_string());
                game.push(host);
                game.push("--port".to_string());
                game.push(port.to_string());
            }
        }
    }

    if request.version.main_class.is_empty() {
        bail!("в метаданных версии нет mainClass");
    }

    let jvm: Vec<String> = jvm
        .iter()
        .map(|argument| substitute(argument, &values))
        .collect();
    let game: Vec<String> = game
        .iter()
        .map(|argument| substitute(argument, &values))
        .collect();

    let mut args = jvm;
    args.push(request.version.main_class.clone());
    args.extend(game);

    Ok(PreparedCommand {
        program: request.java.clone(),
        args,
        cwd: request.game_dir.clone(),
    })
}

fn substitute(argument: &str, values: &HashMap<&str, String>) -> String {
    let mut result = argument.to_string();
    for (key, value) in values {
        let placeholder = format!("${{{key}}}");
        if result.contains(&placeholder) {
            result = result.replace(&placeholder, value);
        }
    }
    result
}

fn split_server(address: &str) -> (String, u16) {
    if let Some(rest) = address.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|value| value.parse().ok())
                .unwrap_or(25565);
            return (host.to_string(), port);
        }
    }
    match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => {
            (host.to_string(), port.parse().unwrap_or(25565))
        }
        _ => (address.to_string(), 25565),
    }
}

/// Запускает Java, перенаправляя stdout/stderr в лог инстанса.
pub fn spawn(command: &PreparedCommand, log_path: &Path) -> Result<GameProcess> {
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if log_path.exists() {
        let backup = log_path.with_extension("log.1");
        let _ = std::fs::remove_file(&backup);
        let _ = std::fs::rename(log_path, &backup);
    }
    let _ = std::fs::write(log_path, b"");

    let mut process = tokio::process::Command::new(&command.program);
    process
        .args(&command.args)
        .current_dir(&command.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    process.creation_flags(CREATE_NO_WINDOW);

    let mut child = process
        .spawn()
        .with_context(|| format!("не удалось запустить {}", command.program.display()))?;
    if let Some(stdout) = child.stdout.take() {
        spawn_logger(stdout, log_path.to_path_buf());
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_logger(stderr, log_path.to_path_buf());
    }
    Ok(GameProcess {
        child,
        log_path: log_path.to_path_buf(),
    })
}

fn spawn_logger<R>(mut reader: R, path: PathBuf)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await
            .ok();
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if let Some(file) = &mut file {
                        let _ = file.write_all(&buffer[..count]).await;
                        let _ = file.flush().await;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_are_split() {
        assert_eq!(
            split_server("play.example.net"),
            ("play.example.net".into(), 25565)
        );
        assert_eq!(
            split_server("play.example.net:25566"),
            ("play.example.net".into(), 25566)
        );
        assert_eq!(split_server("[::1]:25565"), ("::1".into(), 25565));
    }

    #[test]
    fn launch_options_are_forced() {
        let dir = std::env::temp_dir().join(format!(
            "okruga-options-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("options.txt"),
            "onboardAccessibility:true\nskipMultiplayerWarning:false\nfoo:bar\n",
        )
        .unwrap();
        ensure_launch_options(&dir).unwrap();
        let text = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(text.contains("onboardAccessibility:false"));
        assert!(text.contains("skipMultiplayerWarning:true"));
        assert!(text.contains("foo:bar"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn placeholders_are_replaced() {
        let values = HashMap::from([("name", "Steve".to_string())]);
        assert_eq!(substitute("Hi ${name}", &values), "Hi Steve");
        assert_eq!(substitute("${unknown}", &values), "${unknown}");
    }
}
