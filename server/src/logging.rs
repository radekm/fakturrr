//! Nastavení logování: čitelný výstup do konzole a JSON do souborů v `logs/`.

use std::{fs, panic};

use tracing_appender::{non_blocking, non_blocking::WorkerGuard, rolling};
use tracing_subscriber::{filter::LevelFilter, prelude::*};

/// Nastaví logger. Vrácený guard musí žít až do konce programu,
/// jinak se nezapíšou poslední záznamy do souboru.
pub fn setup_logger() -> anyhow::Result<WorkerGuard> {
    fs::create_dir_all("logs")?;

    let file_appender = rolling::Builder::new()
        .rotation(rolling::Rotation::DAILY)
        .filename_prefix("app")
        .filename_suffix("log")
        .max_log_files(20)
        .build("logs")?;

    let (file_writer, guard) = non_blocking(file_appender);

    tracing_subscriber::registry()
        .with(LevelFilter::INFO)
        .with(tracing_subscriber::fmt::layer().with_target(true))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(file_writer)
                .with_ansi(false),
        )
        .init();

    Ok(guard)
}

/// Panic chceme zalogovat přes logger, včetně místa, kde vznikl.
pub fn setup_panic_hook() {
    panic::set_hook(Box::new(|panic_info| {
        let location = panic_info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_string());

        if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
            tracing::error!(%location, payload = %s, "App panicked");
        } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
            tracing::error!(%location, payload = %s, "App panicked");
        } else {
            tracing::error!(%location, "App panicked for unknown reason (this shouldn't happen)");
        }
    }));
}
