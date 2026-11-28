//! Uložení faktury jako PDF: vysázení na pozadí, systémový dialog pro
//! uložení, zápis souboru a otevření ve výchozím prohlížeči PDF.
//!
//! Dialog a otevírání souborů jsou za traitem [`Desktop`], aby je testy
//! mohly nahradit.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use backend::{AppResult, pdf::InvoicePdf};
use eframe::egui::{self, Ui};

use crate::{
    messages::error_message,
    services::{Pending, Services},
    widgets,
};

/// Služby operačního systému: výběr souboru a jeho otevření.
pub trait Desktop: Send + Sync {
    /// Zeptá se uživatele, kam uložit PDF. `None`, když dialog zrušil.
    fn choose_pdf_path(&self, file_name: &str) -> Option<PathBuf>;
    /// Otevře soubor ve výchozím programu.
    fn open(&self, path: &Path) -> std::io::Result<()>;
}

/// Skutečný systémový dialog (`rfd`) a otevírání souborů (`open`).
pub struct SystemDesktop;

impl Desktop for SystemDesktop {
    fn choose_pdf_path(&self, file_name: &str) -> Option<PathBuf> {
        // Dialog je modální, okno aplikace na něj počká.
        rfd::FileDialog::new()
            .set_title("Uložit fakturu jako PDF")
            .set_file_name(file_name)
            .add_filter("PDF", &["pdf"])
            .save_file()
    }

    fn open(&self, path: &Path) -> std::io::Result<()> {
        open::that_detached(path)
    }
}

/// Doplní příponu `.pdf`, když ji uživatel v dialogu nenapsal. Jiná
/// „přípona“ je nejspíš tečka v názvu („faktura 26.10“, „Novák s.r.o“),
/// proto se `.pdf` připojí za celý název, nic se nenahrazuje.
fn with_pdf_extension(path: PathBuf) -> PathBuf {
    let is_pdf = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if is_pdf {
        path
    } else {
        let mut path = path.into_os_string();
        path.push(".pdf");
        PathBuf::from(path)
    }
}

/// Uložené PDF.
struct Saved {
    path: PathBuf,
    /// Podařilo se ho otevřít v prohlížeči PDF?
    opened: bool,
    /// Některé znaky písmo nemá, v PDF jsou jako prázdné čtverečky.
    missing_chars: bool,
}

/// Upozornění u uloženého PDF, ve kterém chybí některé znaky. Samotné znaky
/// se neukazují, rozhraní je nejspíš neumí zobrazit taky.
const MISSING_CHARS_WARNING: &str = "Některé znaky v textech faktury (např. čínské písmo nebo \
    emoji) písmo faktury nemá, v PDF jsou místo nich prázdné čtverečky. Zkontrolujte texty \
    faktury a odběratele.";

enum State {
    Idle,
    Rendering(Pending<InvoicePdf>),
    /// Aplikace doplnila k názvu z dialogu příponu `.pdf` a takový soubor už
    /// existuje. Systémový dialog se na něj neptal (viděl název bez přípony),
    /// proto se ptá aplikace.
    ConfirmOverwrite {
        pdf: InvoicePdf,
        path: PathBuf,
    },
    Writing(Pending<Saved>),
    Done {
        message: String,
        missing_chars: bool,
    },
    Failed(String),
}

/// Probíhající nebo poslední uložení PDF na stránce.
pub struct PdfExport {
    state: State,
}

impl Default for PdfExport {
    fn default() -> Self {
        Self { state: State::Idle }
    }
}

impl PdfExport {
    /// Vytváří se nebo ukládá PDF? Další uložení zatím nejde spustit.
    pub fn is_busy(&self) -> bool {
        matches!(
            self.state,
            State::Rendering(_) | State::ConfirmOverwrite { .. } | State::Writing(_)
        )
    }

    /// Začne vysázením faktury, dialog se ukáže, až bude PDF hotové.
    pub fn start(&mut self, ctx: &egui::Context, services: &Services, invoice_id: i64) {
        let db = services.db.clone();
        self.state = State::Rendering(services.spawn(ctx, async move {
            backend::pdf::invoice_pdf(&db, invoice_id).await
        }));
    }

    /// Posune uložení dál podle hotových úloh. Volá se v každém snímku.
    pub fn update(&mut self, ctx: &egui::Context, services: &Services) {
        match &mut self.state {
            State::Rendering(pending) => {
                let Some(result) = pending.poll() else {
                    return;
                };
                self.state = match result {
                    Err(err) => State::Failed(format!(
                        "PDF se nepodařilo vytvořit. {}",
                        error_message(&err)
                    )),
                    Ok(pdf) => match services.desktop.choose_pdf_path(&pdf.file_name) {
                        // Uživatel dialog zavřel, nic se neděje.
                        None => State::Idle,
                        Some(chosen) => {
                            let path = with_pdf_extension(chosen.clone());
                            // Přepsání souboru, který uživatel v dialogu vybral, už
                            // dialog potvrdil. Jiný soubor (s doplněnou příponou) ne.
                            if path != chosen && path.exists() {
                                State::ConfirmOverwrite { pdf, path }
                            } else {
                                write(ctx, services, path, pdf)
                            }
                        }
                    },
                };
            }
            State::ConfirmOverwrite { path, .. } => {
                let file = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let question = format!("Soubor {file} už existuje. Chcete ho přepsat?");
                let Some(overwrite) =
                    widgets::confirm_dialog(ctx, "pdf_overwrite", &question, "Přepsat")
                else {
                    return;
                };
                let State::ConfirmOverwrite { pdf, path } =
                    std::mem::replace(&mut self.state, State::Idle)
                else {
                    unreachable!("state checked above");
                };
                if overwrite {
                    self.state = write(ctx, services, path, pdf);
                }
            }
            State::Writing(pending) => {
                let Some(result) = pending.poll() else {
                    return;
                };
                self.state = match result {
                    Ok(Saved {
                        path,
                        opened,
                        missing_chars,
                    }) => State::Done {
                        message: if opened {
                            format!("PDF je uložené v {}.", path.display())
                        } else {
                            format!(
                                "PDF je uložené v {}. Otevřít ho se nepodařilo, najdete ho \
                                 v té složce.",
                                path.display()
                            )
                        },
                        missing_chars,
                    },
                    Err(_) => State::Failed(
                        "PDF se nepodařilo uložit. Zkontrolujte, zda do vybrané složky jde \
                         zapisovat. Podrobnosti jsou v logu ve složce logs."
                            .to_owned(),
                    ),
                };
            }
            State::Idle | State::Done { .. } | State::Failed(_) => {}
        }
    }

    /// Stav ukládání pro uživatele.
    pub fn status_ui(&self, ui: &mut Ui) {
        match &self.state {
            State::Idle => {}
            State::Rendering(_) | State::ConfirmOverwrite { .. } => {
                widgets::muted(ui, "Připravuji PDF…")
            }
            State::Writing(_) => widgets::muted(ui, "Ukládám PDF…"),
            State::Done {
                message,
                missing_chars,
            } => {
                widgets::status_ok(ui, message.as_str());
                if *missing_chars {
                    widgets::warning(ui, MISSING_CHARS_WARNING);
                }
            }
            State::Failed(message) => widgets::status_error(ui, message.as_str()),
        }
    }
}

/// Spustí zápis PDF na pozadí.
fn write(ctx: &egui::Context, services: &Services, path: PathBuf, pdf: InvoicePdf) -> State {
    let desktop = services.desktop.clone();
    State::Writing(services.spawn(ctx, async move {
        let opened = write_and_open(desktop.as_ref(), &path, pdf.bytes)?;
        Ok(Saved {
            path,
            opened,
            missing_chars: pdf.missing_chars,
        })
    }))
}

/// Zapíše PDF a zkusí ho otevřít. Nepovedené otevření není chyba uložení,
/// vrací, jestli se otevřít povedlo.
fn write_and_open(desktop: &dyn Desktop, path: &Path, bytes: Vec<u8>) -> AppResult<bool> {
    std::fs::write(path, bytes)
        .with_context(|| format!("Failed to write PDF to {}", path.display()))?;
    tracing::info!(path = %path.display(), "Invoice PDF saved");

    let opened = match desktop.open(path) {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "Failed to open saved PDF");
            false
        }
    };
    Ok(opened)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_pdf_extension_unless_present() {
        let cases = [
            ("faktura", "faktura.pdf"),
            ("faktura.pdf", "faktura.pdf"),
            ("faktura.PDF", "faktura.PDF"),
            ("faktura 26.10", "faktura 26.10.pdf"),
            ("Novák s.r.o", "Novák s.r.o.pdf"),
            ("faktura.txt", "faktura.txt.pdf"),
        ];
        for (chosen, expected) in cases {
            let dir = Path::new("/tmp/slozka.v1");
            assert_eq!(
                with_pdf_extension(dir.join(chosen)),
                dir.join(expected),
                "{chosen}"
            );
        }
    }
}
