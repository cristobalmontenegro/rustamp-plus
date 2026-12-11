use std::backtrace::Backtrace;
use std::panic;

use tracing_subscriber::prelude::*;
use tracing_subscriber::{fmt, EnvFilter};

/// Install panic hook (full backtrace) and tracing subscriber.
pub fn init() {
    install_panic_hook();
    init_tracing();
    log_startup_banner();
}

fn install_panic_hook() {
    panic::set_hook(Box::new(|info| {
        eprintln!("\n========== RUSTAMP PANIC ==========");
        if let Some(s) = info.payload().downcast_ref::<&str>() {
            eprintln!("message: {s}");
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            eprintln!("message: {s}");
        }
        if let Some(loc) = info.location() {
            eprintln!("location: {}:{}:{}", loc.file(), loc.line(), loc.column());
        }
        eprintln!("\nBacktrace:\n{}", Backtrace::force_capture());
        eprintln!("===================================\n");
    }));
}

fn init_tracing() {
    let default_filter = if rustamp_core::is_dev_mode() {
        "rustamp=trace,rustamp_app=trace,rustamp_ui=trace,rustamp_skin=trace,rustamp_audio=debug,warn"
    } else {
        "rustamp=info,warn"
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter));

    tracing_subscriber::registry()
        .with(
            fmt::layer()
                .with_target(true)
                .with_file(true)
                .with_line_number(true)
                .with_thread_ids(true)
                .with_ansi(true)
                .with_writer(std::io::stderr),
        )
        .with(filter)
        .init();
}

fn log_startup_banner() {
    tracing::info!(
        target: "rustamp_app",
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        dev_mode = rustamp_core::is_dev_mode(),
        "RustAMP starting"
    );
    tracing::debug!(
        target: "rustamp_app",
        exe = ?std::env::current_exe(),
        cwd = ?std::env::current_dir(),
        args = ?std::env::args().collect::<Vec<_>>(),
        "process environment"
    );
    if std::env::var("RUST_BACKTRACE").is_err() {
        tracing::info!(
            target: "rustamp_app",
            "RUST_BACKTRACE not set; panic hook still captures backtrace via Backtrace::force_capture()"
        );
    }
}
