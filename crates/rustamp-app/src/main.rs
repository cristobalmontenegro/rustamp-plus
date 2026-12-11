//! RustAMP application entry.
//!
//! Release builds use the Windows GUI subsystem so double-clicking the exe
//! does not open a console. The localhost dev API is opt-in (`--dev-api`).

// No black console window when double-clicking the release exe.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod debug_log;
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

fn attach_tray_and_hotkeys(proxy: EventLoopProxy<UiAction>) -> anyhow::Result<ExternalControls> {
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
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state != HotKeyState::Pressed {
                    return;
                }
                let action = if event.id == play_id {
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
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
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
    if let Err(err) = run_app() {
        tracing::error!(target: "rustamp_app", error = %err, "fatal application error");
        eprintln!("RustAMP error: {err:#}");
        std::process::exit(1);
    }
}

fn print_usage() {
    println!(
        "\
RustAMP — a nostalgic media player

Usage:
  rustamp.exe              Start the player (no console, no API)
  rustamp.exe --dev-api    Start with localhost command API (port {DEV_API_PORT})
  rustamp.exe --dev-cmd …  Send a command to a running --dev-api instance
  rustamp.exe --dev-test   Run the automated API smoke test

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
    run(state, audio, theme, dev_rx, attach_tray_and_hotkeys);
    tracing::info!(target: "rustamp_app", "UI event loop exited");
    Ok(())
}
