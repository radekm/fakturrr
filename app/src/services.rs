//! Přístup k datům z uživatelského rozhraní.
//!
//! Operace nad daty jsou asynchronní (sqlx, ARES, sázení PDF) a běží na
//! runtime tokio mimo vlákno UI. Stránka si úlohu spustí přes
//! [`Services::spawn`] a v každém snímku se podívá, jestli je výsledek
//! hotový ([`Pending::poll`]). Po dokončení úloha požádá o překreslení.

use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use anyhow::anyhow;
use backend::{AppError, AppResult, ares::AresClient};
use eframe::egui;
use sqlx::SqlitePool;
use time::{Date, OffsetDateTime, UtcOffset};
use tokio::{runtime::Handle, sync::oneshot};

use crate::pdf::Desktop;

#[derive(Clone)]
pub struct Services {
    pub db: SqlitePool,
    pub ares: AresClient,
    /// Dialog pro uložení a otevírání souborů (v testech falešné).
    pub desktop: Arc<dyn Desktop>,
    runtime: Handle,
    /// Posun místního času proti UTC, zjištěný při startu (později to na
    /// Unixu ve vícevláknovém programu nejde).
    local_offset: UtcOffset,
    /// Počet rozběhnutých úloh. Testy podle něj čekají, až vše doběhne.
    running: Arc<AtomicUsize>,
}

impl Services {
    pub fn new(
        db: SqlitePool,
        ares: AresClient,
        desktop: Arc<dyn Desktop>,
        runtime: Handle,
        local_offset: UtcOffset,
    ) -> Self {
        Self {
            db,
            ares,
            desktop,
            runtime,
            local_offset,
            running: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Spustí úlohu na pozadí. Chybu zaloguje jednou, když úloha skončí.
    pub fn spawn<T, F>(&self, ctx: &egui::Context, task: F) -> Pending<T>
    where
        T: Send + 'static,
        F: Future<Output = AppResult<T>> + Send + 'static,
    {
        let (sender, receiver) = oneshot::channel();
        let ctx = ctx.clone();
        let guard = RunningGuard::new(self.running.clone());
        self.runtime.spawn(async move {
            let result = task.await;
            if let Err(err) = &result {
                err.log();
            }
            // Příjemce mezitím mohl zaniknout (uživatel odešel ze stránky).
            let _ = sender.send(result);
            drop(guard);
            ctx.request_repaint();
        });
        Pending { receiver }
    }

    /// Běží nějaká úloha?
    pub fn is_busy(&self) -> bool {
        self.running.load(Ordering::SeqCst) > 0
    }

    /// Dnešní datum podle místního času.
    pub fn today(&self) -> Date {
        OffsetDateTime::now_utc()
            .to_offset(self.local_offset)
            .date()
    }
}

/// Sníží počet běžících úloh i tehdy, když úloha zpanikaří.
struct RunningGuard(Arc<AtomicUsize>);

impl RunningGuard {
    fn new(running: Arc<AtomicUsize>) -> Self {
        running.fetch_add(1, Ordering::SeqCst);
        Self(running)
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Výsledek úlohy, která ještě nemusí být hotová.
pub struct Pending<T> {
    receiver: oneshot::Receiver<AppResult<T>>,
}

impl<T> Pending<T> {
    /// Výsledek, pokud už je hotový. Vrací ho jen jednou.
    pub fn poll(&mut self) -> Option<AppResult<T>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(oneshot::error::TryRecvError::Empty) => None,
            Err(oneshot::error::TryRecvError::Closed) => {
                // Úloha skončila bez výsledku (panika, zastavený runtime).
                let err = AppError::Internal(anyhow!("Background task ended without a result"));
                err.log();
                Some(Err(err))
            }
        }
    }
}
