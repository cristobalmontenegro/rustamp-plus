//! RustAMP application entry.
//!
//! Release builds use the Windows GUI subsystem so double-clicking the exe
//! does not open a console. The localhost dev API is opt-in (`--dev-api`).

// No black console window when double-clicking the release exe.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod debug_log;
#[cfg(target_os = "linux")]
mod desktop;
mod dev_client;
mod dev_server;
mod dev_test;

use std::sync::Arc;

use anyhow::Context;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use rustamp_audio::AudioEngine;
use rustamp_core::config::AppConfig;
use rustamp_core::dev::{is_dev_api_enabled, is_dev_mode, DevRequest, DEV_API_PORT};
use rustamp_core::player::PlayerStateMachine;
use rustamp_plugin_host::PluginHost;
use rustamp_skin::create_theme_from_config;
use rustamp_ui::{run, UiAction};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::event_loop::EventLoopProxy;

const MENU_PLAY: &str = "rustamp_play";
const MENU_PAUSE: &str = "rustamp_pause";
const MENU_STOP: &str = "rustamp_stop";
const MENU_OPEN: &str = "rustamp_open";
const MENU_OPEN_FOLDER: &str = "rustamp_open_folder";
const MENU_OPEN_URL: &str = "rustamp_open_url";
const MENU_QUIT: &str = "rustamp_quit";

struct ExternalControls {
    _tray: Option<TrayIcon>,
    _hotkeys: Option<GlobalHotKeyManager>,
    #[cfg(target_os = "macos")]
    _media: Option<souvlaki::MediaControls>,
}

/// Teclas multimedia del sistema (Play/Pausa, Siguiente, Anterior, Stop).
/// Linux: MPRIS por D-Bus (GNOME/KDE envían ahí las teclas y muestran el
/// reproductor en sus controles). El objeto vive en un hilo propio que
/// además publica título y estado cada medio segundo.
#[cfg(target_os = "linux")]
fn spawn_mpris(proxy: EventLoopProxy<UiAction>, state: Arc<PlayerStateMachine>) {
    use rustamp_core::events::PlaybackState;
    use souvlaki::{MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
    let spawned = std::thread::Builder::new().name("mpris".into()).spawn(move || {
        // Nombre único por proceso (lo permite MPRIS): con dos RustAMP+
        // abiertos, "rustamp" a secas ya estaba ocupado y el hilo de
        // souvlaki entraba en pánico (NameTaken).
        let name: &'static str = Box::leak(format!("rustamp.instance{}", std::process::id()).into_boxed_str());
        let config = PlatformConfig {
            dbus_name: name,
            display_name: "RustAMP",
            hwnd: None,
        };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!(target: "rustamp_app", ?err, "MPRIS no disponible");
                return;
            }
        };
        if let Err(err) = controls.attach(move |event| {
            if let Some(action) = media_event_action(event) {
                let _ = proxy.send_event(action);
            }
        }) {
            tracing::warn!(target: "rustamp_app", ?err, "MPRIS: no se pudo registrar");
            return;
        }
        let mut last: Option<(PlaybackState, String)> = None;
        loop {
            let playback = *state.playback_state.read();
            let title = state
                .current_location
                .read()
                .as_ref()
                .and_then(|loc| loc.as_path().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()))
                .unwrap_or_default();
            if last.as_ref() != Some(&(playback, title.clone())) {
                let _ = controls.set_metadata(MediaMetadata {
                    title: (!title.is_empty()).then_some(title.as_str()),
                    ..Default::default()
                });
                let _ = controls.set_playback(match playback {
                    PlaybackState::Playing => MediaPlayback::Playing { progress: None },
                    PlaybackState::Paused => MediaPlayback::Paused { progress: None },
                    PlaybackState::Stopped => MediaPlayback::Stopped,
                });
                last = Some((playback, title));
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(target: "rustamp_app", %err, "MPRIS: no se pudo crear el hilo");
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn media_event_action(event: souvlaki::MediaControlEvent) -> Option<UiAction> {
    use souvlaki::MediaControlEvent as E;
    match event {
        E::Play => Some(UiAction::HotkeyPlay),
        E::Pause => Some(UiAction::HotkeyPause),
        E::Toggle => Some(UiAction::HotkeyPlayPause),
        E::Next => Some(UiAction::HotkeyNext),
        E::Previous => Some(UiAction::HotkeyPrevious),
        E::Stop => Some(UiAction::HotkeyStop),
        _ => None,
    }
}

fn load_plugins(host: &mut PluginHost) {
    let plugins_dir = AppConfig::config_dir().join("Plugins");
    if !plugins_dir.exists() {
        return;
    }
    let ext = if cfg!(windows) {
        "dll"
    } else if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    };
    if let Ok(entries) = std::fs::read_dir(&plugins_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some(ext) {
                let _ = host.load_dsp(&path);
            }
        }
    }
}

fn load_tray_icon() -> anyhow::Result<Icon> {
    let (rgba, w, h) = rustamp_skin::app_icon_rgba().map_err(anyhow::Error::msg)?;
    Icon::from_rgba(rgba, w, h).context("tray icon from rgba")
}

fn setup_tray() -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    menu.append(&MenuItem::with_id(MENU_PLAY, "Play", true, None))?;
    menu.append(&MenuItem::with_id(MENU_PAUSE, "Pause", true, None))?;
    menu.append(&MenuItem::with_id(MENU_STOP, "Stop", true, None))?;
    menu.append(&MenuItem::with_id(MENU_OPEN, "Open Files...", true, None))?;
    menu.append(&MenuItem::with_id(
        MENU_OPEN_FOLDER,
        "Open Folder...",
        true,
        None,
    ))?;
    menu.append(&MenuItem::with_id(MENU_OPEN_URL, "Open URL...", true, None))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&MenuItem::with_id(MENU_QUIT, "Quit", true, None))?;

    let icon = load_tray_icon().context("load tray icon")?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("RustAMP")
        .with_icon(icon)
        .build()?;
    Ok(tray)
}

/// Teclas multimedia en Windows (RegisterHotKey acepta VK_MEDIA_*). En
/// Linux/macOS las gestiona el sistema (MPRIS / Now Playing).
#[cfg(target_os = "windows")]
fn register_media_keys(manager: &GlobalHotKeyManager) -> Vec<(u32, UiAction)> {
    let mut ids = Vec::new();
    for (code, action) in [
        (Code::MediaPlayPause, UiAction::HotkeyPlayPause),
        (Code::MediaStop, UiAction::HotkeyStop),
        (Code::MediaTrackNext, UiAction::HotkeyNext),
        (Code::MediaTrackPrevious, UiAction::HotkeyPrevious),
    ] {
        let key = HotKey::new(None, code);
        if manager.register(key).is_ok() {
            ids.push((key.id(), action));
        }
    }
    ids
}

fn setup_hotkeys() -> anyhow::Result<(GlobalHotKeyManager, u32, u32, u32)> {
    let manager = GlobalHotKeyManager::new()?;
    let play = HotKey::new(Some(Modifiers::ALT), Code::KeyX);
    let pause = HotKey::new(Some(Modifiers::ALT), Code::KeyC);
    let stop = HotKey::new(Some(Modifiers::ALT), Code::KeyV);
    let play_id = play.id();
    let pause_id = pause.id();
    let stop_id = stop.id();
    manager.register(play)?;
    manager.register(pause)?;
    manager.register(stop)?;
    Ok((manager, play_id, pause_id, stop_id))
}

fn attach_tray_and_hotkeys(
    proxy: EventLoopProxy<UiAction>,
    state: Arc<PlayerStateMachine>,
) -> anyhow::Result<ExternalControls> {
    #[cfg(target_os = "linux")]
    spawn_mpris(proxy.clone(), state);
    #[cfg(not(target_os = "linux"))]
    let _ = state;
    #[cfg(target_os = "macos")]
    let media = {
        let config = souvlaki::PlatformConfig {
            dbus_name: "rustamp",
            display_name: "RustAMP",
            hwnd: None,
        };
        match souvlaki::MediaControls::new(config) {
            Ok(mut controls) => {
                let media_proxy = proxy.clone();
                let _ = controls.attach(move |event| {
                    if let Some(action) = media_event_action(event) {
                        let _ = media_proxy.send_event(action);
                    }
                });
                Some(controls)
            }
            Err(_) => None,
        }
    };
    // On Linux the tray/menus go through GTK, which must be initialized first
    // (muda/tray-icon never call `gtk::init` themselves).
    #[cfg(target_os = "linux")]
    let gtk_ready = match gtk::init() {
        Ok(()) => true,
        Err(err) => {
            tracing::error!(
                target: "rustamp_app",
                error = %err,
                "GTK init failed; continuing without tray icon"
            );
            false
        }
    };
    #[cfg(not(target_os = "linux"))]
    let gtk_ready = true;

    let tray = if gtk_ready {
        match setup_tray() {
            Ok(tray) => Some(tray),
            Err(err) => {
                tracing::error!(
                    target: "rustamp_app",
                    error = %err,
                    "tray icon setup failed; continuing without tray"
                );
                None
            }
        }
    } else {
        None
    };

    if tray.is_some() {
        let menu_proxy = proxy.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let action = match event.id().0.as_str() {
                MENU_PLAY => Some(UiAction::HotkeyPlay),
                MENU_PAUSE => Some(UiAction::HotkeyPause),
                MENU_STOP => Some(UiAction::HotkeyStop),
                MENU_OPEN => Some(UiAction::OpenFiles),
                MENU_OPEN_FOLDER => Some(UiAction::OpenFolder),
                MENU_OPEN_URL => Some(UiAction::OpenUrlDialog),
                MENU_QUIT => Some(UiAction::Quit),
                _ => None,
            };
            if let Some(action) = action {
                let _ = menu_proxy.send_event(action);
            }
        }));
    }

    let hotkeys = match setup_hotkeys() {
        Ok((manager, play_id, pause_id, stop_id)) => {
            let hotkey_proxy = proxy;
            #[cfg(target_os = "windows")]
            let media_ids = register_media_keys(&manager);
            #[cfg(not(target_os = "windows"))]
            let media_ids: Vec<(u32, UiAction)> = Vec::new();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state != HotKeyState::Pressed {
                    return;
                }
                let media = media_ids
                    .iter()
                    .find(|(id, _)| *id == event.id)
                    .map(|(_, action)| action.clone());
                let action = if media.is_some() {
                    media
                } else if event.id == play_id {
                    Some(UiAction::HotkeyPlay)
                } else if event.id == pause_id {
                    Some(UiAction::HotkeyPause)
                } else if event.id == stop_id {
                    Some(UiAction::HotkeyStop)
                } else {
                    None
                };
                if let Some(action) = action {
                    let _ = hotkey_proxy.send_event(action);
                }
            }));
            Some(manager)
        }
        Err(err) => {
            tracing::error!(
                target: "rustamp_app",
                error = %err,
                "global hotkeys unavailable; continuing without them"
            );
            None
        }
    };

    Ok(ExternalControls {
        _tray: tray,
        _hotkeys: hotkeys,
        #[cfg(target_os = "macos")]
        _media: media,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `rustamp tools …`: las herramientas de biblioteca (antes el ejecutable
    // aparte rustamp-tools) viven ahora en el mismo programa.
    if args.get(1).is_some_and(|a| a == "tools") {
        attach_or_alloc_console();
        rustamp_tools::init_tls();
        let cli_args = std::iter::once("rustamp tools".to_string()).chain(args[2..].iter().cloned());
        if let Err(err) = rustamp_tools::run_cli_from(cli_args) {
            eprintln!("Error: {err:#}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--licenses") {
        use std::io::Write;
        let _ = std::io::stdout().write_all(rustamp_ui::licenses::full_text().as_bytes());
        return;
    }
    #[cfg(target_os = "linux")]
    if args.iter().any(|a| a == "--install-desktop" || a == "--uninstall-desktop") {
        let result = if args.iter().any(|a| a == "--uninstall-desktop") {
            desktop::uninstall().map(|_| "Quitado el acceso directo de RustAMP+".to_string())
        } else {
            desktop::install(true).map(|p| format!("Instalado: {} (y los iconos)", p.display()))
        };
        match result {
            Ok(msg) => println!("{msg}"),
            Err(err) => {
                eprintln!("Error: {err:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    let wants_cli = args
        .iter()
        .any(|a| a == "--dev-cmd" || a == "--dev-test" || a == "--help" || a == "-h");
    let wants_dev_api = args.iter().any(|a| a == "--dev-api" || a == "--dev");

    // Release GUI builds have no console by default; attach one for CLI / API sessions.
    if wants_cli || wants_dev_api {
        attach_or_alloc_console();
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        return;
    }
    if args.len() >= 2 && args[1] == "--dev-cmd" {
        if let Err(err) = dev_client::run_cli(&args[2..]) {
            eprintln!("RustAMP dev-cmd error: {err:#}");
            std::process::exit(1);
        }
        return;
    }
    if args.len() >= 2 && args[1] == "--dev-test" {
        let spawn = args.iter().any(|a| a == "--spawn");
        if let Err(err) = dev_test::run_full_test(spawn) {
            eprintln!("RustAMP dev-test FAILED: {err:#}");
            std::process::exit(1);
        }
        return;
    }

    debug_log::init();
    // Linux: la primera vez, acceso directo + icono para que el dock no
    // muestre una rueda dentada (no se hace en modo desarrollo).
    #[cfg(target_os = "linux")]
    if !is_dev_mode() && desktop::desktop_file().is_some_and(|p| !p.exists()) {
        if let Err(err) = desktop::install(false) {
            tracing::warn!(target: "rustamp_app", error = %err, "no se pudo instalar el .desktop");
        }
    }
    if let Err(err) = run_app() {
        tracing::error!(target: "rustamp_app", error = %err, "fatal application error");
        eprintln!("RustAMP error: {err:#}");
        std::process::exit(1);
    }
}

fn print_usage() {
    println!(
        "\
RustAMP+ — music player with library tools

Usage:
  rustamp.exe              Start the player (no console, no API)
  rustamp.exe --dev-api    Start with localhost command API (port {DEV_API_PORT})
  rustamp.exe --dev-cmd …  Send a command to a running --dev-api instance
  rustamp.exe --dev-test   Run the automated API smoke test
  rustamp tools [cmd]      Library tools (rename, organize, complete,
                           dedupe, download, config, deps…); `rustamp tools --help`
  rustamp --licenses       License of RustAMP+ and of everything it includes
  rustamp --install-desktop    (Linux) Menu entry + icon for this user
  rustamp --uninstall-desktop  (Linux) Remove them

Env:
  RUSTAMP_DEV=1            Same as --dev-api
  RUST_LOG=…               Tracing filter
"
    );
}

/// On Windows GUI-subsystem builds, attach the parent terminal (or allocate a
/// console) so CLI / --dev-api logging is visible.
fn attach_or_alloc_console() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn AttachConsole(dw_process_id: u32) -> i32;
            fn AllocConsole() -> i32;
        }
        const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
        unsafe {
            if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
                let _ = AllocConsole();
            }
        }
    }
}

fn run_app() -> anyhow::Result<()> {
    if is_dev_mode() && std::env::var("RUST_BACKTRACE").is_err() {
        // SAFETY: set once at startup before other threads.
        unsafe { std::env::set_var("RUST_BACKTRACE", "1") };
    }

    let api_on = is_dev_api_enabled();
    tracing::info!(
        target: "rustamp_app",
        dev_mode = is_dev_mode(),
        dev_api = api_on,
        dev_api_port = DEV_API_PORT,
        "initializing application state"
    );
    let state = Arc::new(PlayerStateMachine::new());
    let mut plugin_host = PluginHost::new();
    load_plugins(&mut plugin_host);

    let audio = AudioEngine::start_with_plugins(Arc::clone(&state), plugin_host);
    let theme_id = state.config.read().theme.clone();
    let theme = create_theme_from_config(&theme_id);
    tracing::info!(target: "rustamp_app", theme = %theme_id, "loaded UI theme");

    let dev_rx = if api_on {
        let (tx, rx) = std::sync::mpsc::channel::<DevRequest>();
        let _dev_server = dev_server::spawn(tx);
        tracing::info!(
            target: "rustamp_app",
            port = DEV_API_PORT,
            "dev API enabled — use --dev-cmd against this process"
        );
        Some(rx)
    } else {
        None
    };

    tracing::info!(target: "rustamp_app", "entering UI event loop");
    let media_state = Arc::clone(&state);
    run(state, audio, theme, dev_rx, move |proxy| {
        attach_tray_and_hotkeys(proxy, media_state)
    });
    tracing::info!(target: "rustamp_app", "UI event loop exited");
    Ok(())
}
