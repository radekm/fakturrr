//! Fakturrr! – spuštění desktopové aplikace.
//!
//! Databáze `fakturrr.sqlite` a logy (`logs/`) jsou v pracovním adresáři.

// Release na Windows je okenní aplikace: bez toho by se vedle okna otevřela
// i konzole. Log na konzoli pak nikam nejde, zůstává log ve složce `logs`.
// Ladicí sestavení konzoli má.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use app::{FakturrrApp, Services, pdf::SystemDesktop};
use backend::{ares, db, logging};
use eframe::egui;
use time::UtcOffset;

fn main() -> eframe::Result {
    // Posun místního času jde na Unixu zjistit jen v jednovláknovém programu,
    // proto hned na začátku, než vzniknou další vlákna.
    let local_offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);

    // Bez logu do souboru aplikace poběží dál, chyba jde aspoň na konzoli.
    let _guard = match logging::setup_logger() {
        Ok(guard) => Some(guard),
        Err(err) => {
            eprintln!("Unable to setup logger: {err:#}");
            None
        }
    };
    logging::setup_panic_hook();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Fakturrr! starting");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Unable to start tokio runtime");

    // Chyba při spuštění: detail do logu a česká hláška pro uživatele.
    let started = runtime.block_on(async {
        let db = db::connect().await.map_err(|err| {
            let message = format!("Nepodařilo se otevřít databázi {}.", db::DATABASE_FILE);
            (err, message)
        })?;
        tracing::info!(file = db::DATABASE_FILE, "Database ready");
        let ares = ares::AresClient::new(ares::ARES_URL).map_err(|err| {
            let message = "Nepodařilo se připravit spojení s registrem ARES.".to_owned();
            (err, message)
        })?;
        Ok((db, ares))
    });
    // Kopie poolu, aby šla databáze na konci zavřít (viz níže).
    let mut database = None;
    let app = match started {
        Ok((db, ares)) => FakturrrApp::new(Services::new(
            database.insert(db).clone(),
            ares,
            Arc::new(SystemDesktop),
            runtime.handle().clone(),
            local_offset,
        )),
        Err((err, message)) => {
            tracing::error!(error = format!("{err:#}"), "Startup failed");
            FakturrrApp::failed(format!("{message} Podrobnosti jsou v logu ve složce logs."))
        }
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Fakturrr!")
            .with_inner_size([1100.0, 800.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    let result = eframe::run_native("Fakturrr!", options, Box::new(|_cc| Ok(Box::new(app))));

    // Bez řádného zavření zůstanou poslední změny jen v souboru
    // fakturrr.sqlite-wal a samotný fakturrr.sqlite by nebyl úplná záloha.
    // Zavření zapíše WAL do hlavního souboru a smaže ho.
    if let Some(db) = database {
        runtime.block_on(db.close());
        tracing::info!("Database closed");
    }
    tracing::info!("Fakturrr! closed");
    result
}
