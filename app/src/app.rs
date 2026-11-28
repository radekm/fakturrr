//! Hlavní okno: hlavička s navigací a obsah vybrané stránky.

use eframe::egui::{self, RichText, Ui};

use crate::{Services, pages, theme, widgets};

/// Stránky aplikace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Invoices,
    NewInvoice,
    EditInvoice(i64),
    Customers,
    NewCustomer,
    EditCustomer(i64),
    NumberSeries,
    Supplier,
}

impl Route {
    const NAVIGATION: [Route; 5] = [
        Route::Invoices,
        Route::NewInvoice,
        Route::Customers,
        Route::NumberSeries,
        Route::Supplier,
    ];

    fn title(self) -> &'static str {
        match self {
            Route::Invoices | Route::EditInvoice(_) => "Faktury",
            Route::NewInvoice => "Nová faktura",
            Route::Customers | Route::NewCustomer | Route::EditCustomer(_) => "Odběratelé",
            Route::NumberSeries => "Číselné řady",
            Route::Supplier => "Moje údaje",
        }
    }

    /// Položka navigace, která se u stránky zvýrazní.
    fn nav_item(self) -> Route {
        match self {
            Route::NewCustomer | Route::EditCustomer(_) => Route::Customers,
            Route::EditInvoice(_) => Route::Invoices,
            other => other,
        }
    }
}

enum Page {
    Supplier(Box<pages::SupplierPage>),
    Invoices(Box<pages::InvoicesPage>),
    InvoiceEdit(Box<pages::InvoiceEditPage>),
    Customers(Box<pages::CustomersPage>),
    CustomerEdit(Box<pages::CustomerEditPage>),
    NumberSeries(Box<pages::NumberSeriesPage>),
}

impl Page {
    /// Má stránka rozepsaný formulář, který by se odchodem ztratil?
    fn has_unsaved_changes(&self) -> bool {
        match self {
            Page::Supplier(page) => page.has_unsaved_changes(),
            Page::InvoiceEdit(page) => page.has_unsaved_changes(),
            Page::CustomerEdit(page) => page.has_unsaved_changes(),
            Page::NumberSeries(page) => page.has_unsaved_changes(),
            Page::Invoices(_) | Page::Customers(_) => false,
        }
    }

    /// Ukládá stránka formulář? Do konce ukládání nejde odejít ani zavřít
    /// okno, jinak by se uložilo i to, co uživatel při odchodu „zahodil“.
    fn is_saving(&self) -> bool {
        match self {
            Page::Supplier(page) => page.is_saving(),
            Page::InvoiceEdit(page) => page.is_saving(),
            Page::CustomerEdit(page) => page.is_saving(),
            Page::NumberSeries(page) => page.is_saving(),
            Page::Invoices(_) | Page::Customers(_) => false,
        }
    }
}

/// Kam chce uživatel odejít od neuložených změn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leave {
    To(Route),
    /// Zavření okna.
    Close,
}

pub struct FakturrrApp {
    state: State,
    theme_ready: bool,
    /// Odchod, který čeká na potvrzení „zahodit neuložené změny“.
    pending_leave: Option<Leave>,
    /// Uživatel zahodil změny a okno se má zavřít bez dalšího dotazu.
    close_confirmed: bool,
    /// Uživatel zavřel okno během ukládání, zavře se po jeho skončení.
    close_after_save: bool,
}

enum State {
    Running {
        services: Services,
        route: Route,
        /// Stránka se vytvoří až v prvním snímku, potřebuje `egui::Context`.
        page: Option<Page>,
    },
    /// Databázi se nepodařilo otevřít, aplikace ukáže jen hlášku.
    Failed(String),
}

impl FakturrrApp {
    pub fn new(services: Services) -> Self {
        Self::with_route(services, Route::Invoices)
    }

    pub fn with_route(services: Services, route: Route) -> Self {
        Self {
            state: State::Running {
                services,
                route,
                page: None,
            },
            theme_ready: false,
            pending_leave: None,
            close_confirmed: false,
            close_after_save: false,
        }
    }

    /// Aplikace, které se nepodařilo spustit. `message` je česky pro uživatele.
    pub fn failed(message: String) -> Self {
        Self {
            state: State::Failed(message),
            theme_ready: false,
            pending_leave: None,
            close_confirmed: false,
            close_after_save: false,
        }
    }

    /// Ukládá otevřená stránka formulář?
    pub fn is_saving(&self) -> bool {
        match &self.state {
            State::Running {
                page: Some(page), ..
            } => page.is_saving(),
            _ => false,
        }
    }

    /// Má otevřená stránka neuložené změny?
    pub fn has_unsaved_changes(&self) -> bool {
        match &self.state {
            State::Running {
                page: Some(page), ..
            } => page.has_unsaved_changes(),
            _ => false,
        }
    }

    /// Odchod ze stránky na pokyn uživatele: s neuloženými změnami se
    /// nejdřív zeptá, jestli je zahodit. Během ukládání se neodchází.
    fn request_navigation(&mut self, to: Route) {
        if self.is_saving() {
            return;
        }
        if self.has_unsaved_changes() {
            self.pending_leave = Some(Leave::To(to));
        } else {
            self.navigate(to);
        }
    }

    /// Přejde na stránku (a načte ji znovu, i když už je otevřená).
    /// Neptá se na neuložené změny, viz [`Self::request_navigation`].
    pub fn navigate(&mut self, to: Route) {
        if let State::Running { route, page, .. } = &mut self.state {
            *route = to;
            *page = None;
        }
    }

    /// Vykreslí celé okno.
    pub fn show(&mut self, ui: &mut Ui) {
        if !self.theme_ready {
            theme::setup(ui.ctx());
            self.theme_ready = true;
        }

        let mut navigate_to = None;
        let saving = self.is_saving();
        egui::Panel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(theme::SURFACE)
                    .inner_margin(egui::Margin::symmetric(24, 12))
                    .stroke(egui::Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Fakturrr!")
                            .family(theme::bold())
                            .size(20.0)
                            .color(theme::ACCENT),
                    );
                    ui.add_space(24.0);
                    ui.spacing_mut().item_spacing.x = 16.0;
                    if let State::Running { route, .. } = &self.state {
                        for item in Route::NAVIGATION {
                            let current = route.nav_item() == item;
                            let (text, color) = if current {
                                (
                                    RichText::new(item.title()).family(theme::semibold()),
                                    theme::TEXT,
                                )
                            } else {
                                (RichText::new(item.title()), theme::MUTED)
                            };
                            // Během ukládání je navigace neaktivní.
                            if widgets::link(ui, text, color, !saving).clicked() {
                                navigate_to = Some(item);
                            }
                        }
                    }
                });
            });
        if let Some(route) = navigate_to {
            self.request_navigation(route);
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        // Obsah má omezenou šířku a je uprostřed jako na webu,
                        // po stranách aspoň 24 bodů.
                        let available = ui.available_width();
                        let width = (available - 48.0).clamp(0.0, 912.0);
                        let margin = (available - width) / 2.0;
                        ui.horizontal(|ui| {
                            ui.add_space(margin);
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.add_space(24.0);
                                self.page_ui(ui);
                                ui.add_space(24.0);
                            });
                        });
                    });
            });

        self.leave_ui(ui.ctx());
    }

    /// Zavření okna s neuloženými změnami a potvrzovací dialog pro odchod.
    fn leave_ui(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if close_requested && !self.close_confirmed {
            if self.is_saving() {
                // Okno počká na konec ukládání, pak se zavře (nebo zeptá,
                // když ukládání selhalo a změny zůstaly neuložené).
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_after_save = true;
            } else if self.has_unsaved_changes() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending_leave = Some(Leave::Close);
            }
        }
        if self.close_after_save && !self.is_saving() {
            self.close_after_save = false;
            if self.has_unsaved_changes() {
                self.pending_leave = Some(Leave::Close);
            } else {
                self.close_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }

        let Some(leave) = self.pending_leave else {
            return;
        };
        let answer = widgets::confirm_dialog(
            ctx,
            "leave",
            "Máte neuložené změny. Opravdu odejít a změny zahodit?",
            "Zahodit změny",
        );
        match answer {
            Some(true) => {
                self.pending_leave = None;
                match leave {
                    Leave::To(route) => {
                        self.navigate(route);
                        ctx.request_repaint();
                    }
                    Leave::Close => {
                        self.close_confirmed = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            Some(false) => self.pending_leave = None,
            None => {}
        }
    }

    fn page_ui(&mut self, ui: &mut Ui) {
        let (services, route, page) = match &mut self.state {
            State::Failed(message) => {
                ui.heading("Aplikaci se nepodařilo spustit");
                ui.add_space(8.0);
                widgets::error_notice(ui, message.as_str());
                return;
            }
            State::Running {
                services,
                route,
                page,
            } => (services, route, page),
        };

        let ctx = ui.ctx().clone();
        let page = page.get_or_insert_with(|| match *route {
            Route::Supplier => Page::Supplier(Box::new(pages::SupplierPage::new(services, &ctx))),
            Route::Customers => {
                Page::Customers(Box::new(pages::CustomersPage::new(services, &ctx)))
            }
            Route::NewCustomer => {
                Page::CustomerEdit(Box::new(pages::CustomerEditPage::new(services, &ctx, None)))
            }
            Route::EditCustomer(id) => Page::CustomerEdit(Box::new(pages::CustomerEditPage::new(
                services,
                &ctx,
                Some(id),
            ))),
            Route::NumberSeries => {
                Page::NumberSeries(Box::new(pages::NumberSeriesPage::new(services, &ctx)))
            }
            Route::Invoices => Page::Invoices(Box::new(pages::InvoicesPage::new(services, &ctx))),
            Route::NewInvoice => {
                Page::InvoiceEdit(Box::new(pages::InvoiceEditPage::new(services, &ctx, None)))
            }
            Route::EditInvoice(id) => Page::InvoiceEdit(Box::new(pages::InvoiceEditPage::new(
                services,
                &ctx,
                Some(id),
            ))),
        });
        let navigate = match page {
            Page::Supplier(page) => {
                page.ui(ui, services);
                None
            }
            Page::Invoices(page) => page.ui(ui, services),
            Page::InvoiceEdit(page) => page.ui(ui, services),
            Page::Customers(page) => page.ui(ui, services),
            Page::NumberSeries(page) => {
                page.ui(ui, services);
                None
            }
            Page::CustomerEdit(page) => page.ui(ui, services),
        };
        if let Some(route) = navigate {
            // Po uložení stránka neuložené změny nehlásí, odejde se rovnou.
            self.request_navigation(route);
            ui.ctx().request_repaint();
        }
    }
}

impl eframe::App for FakturrrApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}
