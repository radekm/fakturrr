//! Testy uživatelského rozhraní přes `egui_kittest`: aplikace běží bez okna
//! nad databází v paměti a ovládá se přes strom přístupnosti (podle popisků).

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use backend::{ares::AresClient, db};
use eframe::egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use time::UtcOffset;

use crate::{FakturrrApp, Services, app::Route, pdf::Desktop};

/// Falešný dialog pro uložení a otevírání souborů.
#[derive(Default)]
pub struct FakeDesktop {
    /// Co „vybere“ uživatel v dialogu, `None` = zrušení.
    pub save_to: Mutex<Option<PathBuf>>,
    /// Navržené názvy souborů v dialozích.
    pub suggested: Mutex<Vec<String>>,
    /// Otevřené soubory.
    pub opened: Mutex<Vec<PathBuf>>,
}

impl Desktop for FakeDesktop {
    fn choose_pdf_path(&self, file_name: &str) -> Option<PathBuf> {
        self.suggested.lock().unwrap().push(file_name.to_owned());
        self.save_to.lock().unwrap().clone()
    }

    fn open(&self, path: &Path) -> std::io::Result<()> {
        self.opened.lock().unwrap().push(path.to_owned());
        Ok(())
    }
}

/// Nová prázdná dočasná složka pro test.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fakturrr-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Aplikace nad prázdnou databází v paměti. ARES je na adrese, kde nic
/// neposlouchá, testy ho nevolají.
pub struct TestApp {
    pub harness: Harness<'static, FakturrrApp>,
    pub services: Services,
    pub desktop: Arc<FakeDesktop>,
    // Runtime musí žít stejně dlouho jako aplikace.
    _runtime: tokio::runtime::Runtime,
}

impl TestApp {
    pub fn new(route: Route) -> Self {
        Self::with_ares(route, "http://127.0.0.1:9/rest")
    }

    pub fn with_ares(route: Route, ares_url: &str) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let db = runtime.block_on(db::connect_to("sqlite::memory:")).unwrap();
        let desktop = Arc::new(FakeDesktop::default());
        let services = Services::new(
            db,
            AresClient::new(ares_url).unwrap(),
            desktop.clone(),
            runtime.handle().clone(),
            UtcOffset::UTC,
        );
        let app = FakturrrApp::with_route(services.clone(), route);
        let harness = Harness::builder()
            .with_size([1100.0, 1400.0])
            .with_max_steps(20)
            .build_ui_state(|ui, app: &mut FakturrrApp| app.show(ui), app);
        let mut test = Self {
            harness,
            services,
            desktop,
            _runtime: runtime,
        };
        test.settle();
        test
    }

    /// Spustí v runtime asynchronní kód (příprava dat přímo přes `backend`).
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self._runtime.block_on(future)
    }

    /// Nechá aplikaci běžet, dokud nedoběhnou všechny úlohy na pozadí.
    pub fn settle(&mut self) {
        let started = Instant::now();
        loop {
            self.harness.run();
            if !self.services.is_busy() {
                // Ještě jeden průchod, aby si stránka vyzvedla poslední výsledek.
                self.harness.run();
                if !self.services.is_busy() {
                    return;
                }
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "background tasks did not finish"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Klikne na tlačítko navigace nebo formuláře podle role a popisku.
    pub fn click_button(&mut self, label: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .click();
        self.settle();
    }

    /// Klikne na první tlačítko s daným popiskem (např. stejné tlačítko
    /// v navigaci i v záhlaví stránky).
    pub fn click_first_button(&mut self, label: &str) {
        self.harness
            .get_all_by_role_and_label(Role::Button, label)
            .next()
            .unwrap()
            .click();
        self.settle();
    }

    /// Přepíše obsah textového pole s daným popiskem.
    pub fn fill(&mut self, label: &str, text: &str) {
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .set_text_value_accesskit(text);
        self.settle();
    }

    /// Obsah textového pole s daným popiskem.
    pub fn value(&self, label: &str) -> String {
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .value()
            .unwrap_or_default()
    }

    /// Je prvek s danou rolí a popiskem neaktivní?
    pub fn is_disabled(&self, role: Role, label: &str) -> bool {
        use egui_kittest::kittest::NodeT;
        self.harness
            .get_by_role_and_label(role, label)
            .accesskit_node()
            .is_disabled()
    }

    /// Je někde v okně text (přesně, nebo jako součást popisku)?
    pub fn has_text(&self, text: &str) -> bool {
        self.harness
            .query_all_by_label_contains(text)
            .next()
            .is_some()
    }

    /// Kolikrát je v okně text (přesně).
    pub fn count_text(&self, text: &str) -> usize {
        self.harness.query_all_by_label(text).count()
    }

    /// Uloží snímek okna, pokud je nastavená proměnná `FAKTURRR_SCREENSHOTS`
    /// (složka pro snímky). Jen pro ruční kontrolu vzhledu, viz `screenshots`.
    pub fn screenshot(&mut self, name: &str) {
        let Ok(dir) = std::env::var("FAKTURRR_SCREENSHOTS") else {
            return;
        };
        std::fs::create_dir_all(&dir).expect("creating screenshot directory failed");
        let image = self.harness.render().expect("rendering failed");
        image
            .save(std::path::Path::new(&dir).join(format!("{name}.png")))
            .expect("saving screenshot failed");
    }
}

/// Snímky stránek pro kontrolu vzhledu. Potřebuje GPU nebo softwarové
/// vykreslování (Mesa), proto neběží v běžném `cargo test`:
///
/// `FAKTURRR_SCREENSHOTS=/tmp/snimky cargo test -p app screenshots -- --ignored`
#[test]
#[ignore]
fn screenshots() {
    let mut app = TestApp::new(Route::Supplier);
    app.screenshot("moje-udaje-prazdne");
    app.click_button("Uložit");
    app.screenshot("moje-udaje-chyby");
    app.harness
        .get_by_role_and_label(Role::CheckBox, "Jsem plátce DPH")
        .click();
    app.settle();
    app.fill("DIČ", "8001011234");
    app.screenshot("moje-udaje-dic");
    app.fill("DIČ", "CZ8001011234");
    app.fill("Jméno a příjmení", "Jan Novák");
    app.fill("Ulice a číslo", "Dlouhá 1");
    app.fill("Město", "Praha");
    app.fill("PSČ", "110 00");
    app.fill("IČO", "27082440");
    app.fill("Číslo účtu", "19-2000145399/0800");
    app.click_button("Uložit");
    app.screenshot("moje-udaje-ulozene");

    let mut app = TestApp::with_ares(Route::NewCustomer, &backend::fake_ares::spawn());
    app.fill("IČO (nepovinné)", "27082440");
    app.click_button("Načíst z ARES");
    app.screenshot("odberatel-ares");
    app.click_button("Uložit");
    app.click_button("Přidat odběratele");
    app.fill("IČO (nepovinné)", "00006947");
    app.fill("Název nebo jméno", "Ministerstvo financí");
    app.fill("Ulice a číslo", "Letenská 525/15");
    app.fill("Město", "Praha 1");
    app.fill("PSČ", "118 00");
    app.click_button("Uložit");
    app.screenshot("odberatele");
    app.harness
        .get_all_by_role_and_label(Role::Button, "Smazat")
        .next()
        .unwrap()
        .click();
    app.settle();
    app.screenshot("odberatele-smazat");

    // Dotaz do ARES, který neodpoví: formulář je zamčený.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/rest", silent.local_addr().unwrap());
    let mut app = TestApp::with_ares(Route::NewCustomer, &url);
    app.fill("IČO (nepovinné)", "27082440");
    app.harness
        .get_by_role_and_label(Role::Button, "Načíst z ARES")
        .click();
    app.harness.run();
    app.screenshot("odberatel-ares-nacitani");

    let mut app = TestApp::new(Route::NumberSeries);
    let (series_id, customer_id) = seed(&app, 2026);
    create_invoice(&app, series_id, customer_id);
    app.harness.state_mut().navigate(Route::NumberSeries);
    app.settle();
    app.click_button("Založit řadu");
    app.fill("Rok", "2027");
    app.fill("Začít od", "15");
    app.screenshot("ciselne-rady");
    app.click_button("Upravit");
    app.screenshot("ciselne-rady-prepnuti");

    let mut app = TestApp::new(Route::Invoices);
    let (s2026, customer_id) = seed(&app, 2026);
    create_invoice(&app, s2026, customer_id);
    create_invoice(&app, s2026, customer_id);
    app.harness.state_mut().navigate(Route::Invoices);
    app.settle();
    app.screenshot("faktury");
    // Odkaz pod myší je podtržený.
    app.harness
        .get_all_by_role_and_label(Role::Button, "Upravit")
        .next()
        .unwrap()
        .hover();
    app.settle();
    app.screenshot("faktury-odkaz-pod-mysi");
    app.harness
        .get_all_by_role_and_label(Role::Button, "Smazat")
        .next()
        .unwrap()
        .hover();
    app.settle();
    app.screenshot("faktury-smazat-pod-mysi");
    app.harness
        .get_by_role_and_label(Role::Button, "Číselné řady")
        .hover();
    app.settle();
    app.screenshot("navigace-pod-mysi");
    app.click_first_button("Nová faktura");
    app.click_button("Vystavit fakturu");
    app.harness
        .get_by_role_and_label(Role::ComboBox, "Odběratel")
        .click();
    app.settle();
    app.harness
        .get_by_label("Alza.cz a.s. (IČO 27082440)")
        .click();
    app.settle();
    app.fill("Popis, položka 1", "Programování – úprava e-shopu");
    app.fill("Počet, položka 1", "12,5");
    app.fill("MJ, položka 1", "hod");
    app.fill("Cena za MJ, položka 1", "1200");
    app.click_button("Přidat položku");
    app.fill("Popis, položka 2", "Kniha");
    app.fill("MJ, položka 2", "ks");
    app.fill("Cena za MJ, položka 2", "0,3333");
    app.fill("Sazba DPH, položka 2", "12");
    app.click_button("Přidat položku");
    app.screenshot("faktura-nova");
    app.harness
        .get_by_role_and_label(Role::Button, "Datum vystavení")
        .click();
    app.settle();
    app.screenshot("faktura-kalendar");

    // Úprava faktury s datem vystavení před rokem řady a odchod s neuloženými změnami.
    let mut app = TestApp::new(Route::Invoices);
    let (s2027, customer_id) = seed(&app, 2027);
    let invoice = create_invoice(&app, s2027, customer_id);
    app.harness
        .state_mut()
        .navigate(Route::EditInvoice(invoice.id));
    app.settle();
    app.fill("Počet, položka 1", "12");
    app.click_button("Číselné řady");
    app.screenshot("faktura-uprava-neulozene");

    // PDF s doplněnou příponou, soubor už existuje.
    let mut app = TestApp::new(Route::Invoices);
    let (s2026, customer_id) = seed(&app, 2026);
    let invoice = create_invoice(&app, s2026, customer_id);
    app.harness.state_mut().navigate(Route::Invoices);
    app.settle();
    let dir = temp_dir("screenshot-pdf");
    std::fs::write(dir.join("faktura.pdf"), b"stary").unwrap();
    *app.desktop.save_to.lock().unwrap() = Some(dir.join("faktura"));
    app.click_button("PDF");
    app.screenshot("pdf-prepsat");

    // PDF se znaky, které písmo faktury nemá.
    app.click_button("Zrušit");
    let mut items = invoice.items.clone();
    items[0].description = "Čaj 中文 🍵".into();
    let input = shared::InvoiceInput {
        series_id: None,
        customer_id: None,
        issue_date: invoice.issue_date,
        taxable_date: invoice.taxable_date,
        due_date: invoice.due_date,
        currency: invoice.currency,
        items,
    };
    app.block_on(backend::invoices::update(
        &app.services.db,
        invoice.id,
        input,
    ))
    .unwrap();
    *app.desktop.save_to.lock().unwrap() = Some(dir.join("faktura-cinsky.pdf"));
    app.click_button("PDF");
    app.screenshot("pdf-chybejici-znaky");
}

mod supplier {
    use super::*;

    pub(super) fn fill_valid(app: &mut TestApp) {
        app.fill("Jméno a příjmení", "Jan Novák");
        app.fill("Ulice a číslo", "Dlouhá 1");
        app.fill("Město", "Praha");
        app.fill("PSČ", "110 00");
        app.fill("IČO", "270 82 440");
        app.fill("Číslo účtu", "000019-2000145399/0800");
    }

    #[test]
    fn empty_form_shows_notice_and_errors_after_submit() {
        let mut app = TestApp::new(Route::Supplier);
        assert!(app.has_text("Údaje ještě nejsou vyplněné"));
        // Před prvním pokusem o uložení se chyby neukazují.
        assert_eq!(app.count_text("Toto pole je povinné."), 0);
        assert_eq!(
            app.value("Údaj o zápisu v rejstříku"),
            shared::DEFAULT_REGISTRY_NOTE
        );

        app.click_button("Uložit");
        assert!(app.has_text("Formulář obsahuje chyby"));
        // Jméno, ulice, město, PSČ, IČO a číslo účtu.
        assert_eq!(app.count_text("Toto pole je povinné."), 6);

        // Po prvním pokusu se chyby přepočítávají při psaní.
        app.fill("IČO", "12345678");
        assert_eq!(app.count_text("Toto pole je povinné."), 5);
        assert!(app.has_text("IČO nemá platnou kontrolní číslici"));

        let saved = app.block_on(backend::supplier::load(&app.services.db));
        assert_eq!(saved.unwrap(), None);
    }

    #[test]
    fn saves_normalized_data_and_shows_iban() {
        let mut app = TestApp::new(Route::Supplier);
        fill_valid(&mut app);
        assert!(app.has_text("IBAN: CZ65 0800 0000 1920 0014 5399"));
        app.harness
            .get_by_role_and_label(Role::CheckBox, "Jsem plátce DPH")
            .click();
        app.settle();

        // Plátce DPH musí mít DIČ v českém tvaru.
        app.click_button("Uložit");
        assert!(app.has_text("Toto pole je povinné."));
        assert!(!app.has_text("Údaje jsou uložené."));
        app.fill("DIČ", "8001011234");
        assert!(app.has_text("DIČ musí mít tvar CZ a 8 až 10 číslic, např. CZ12345678."));

        app.fill("DIČ", "cz 8001011234");
        app.click_button("Uložit");
        assert!(app.has_text("Údaje jsou uložené."));
        assert!(!app.has_text("Údaje ještě nejsou vyplněné"));
        // Formulář ukazuje vyčištěné hodnoty.
        assert_eq!(app.value("IČO"), "27082440");
        assert_eq!(app.value("DIČ"), "CZ8001011234");
        assert_eq!(app.value("Číslo účtu"), "19-2000145399/0800");

        let saved = app
            .block_on(backend::supplier::load(&app.services.db))
            .unwrap()
            .unwrap();
        assert_eq!(saved.name, "Jan Novák");
        assert!(saved.vat_payer);
        assert_eq!(saved.dic.as_deref(), Some("CZ8001011234"));

        // Po návratu na stránku se uložené údaje načtou.
        app.harness.state_mut().navigate(Route::Supplier);
        app.settle();
        assert_eq!(app.value("Jméno a příjmení"), "Jan Novák");
    }

    #[test]
    fn navigation_switches_pages() {
        let mut app = TestApp::new(Route::Invoices);
        assert!(app.has_text("Zatím tu nejsou žádné faktury."));
        app.click_button("Moje údaje");
        assert!(app.has_text("Údaje ještě nejsou vyplněné"));
        app.click_button("Odběratelé");
        assert!(app.has_text("Zatím tu nejsou žádní odběratelé"));
        app.click_button("Číselné řady");
        assert!(app.has_text("Zatím není založená žádná řada"));
        app.click_first_button("Nová faktura");
        assert!(app.has_text("Zatím nemáte žádného odběratele."));
        app.click_button("Faktury");
        assert!(app.has_text("Zatím tu nejsou žádné faktury."));
    }
}

mod customers {
    use super::*;
    use shared::CustomerData;

    fn ministry() -> CustomerData {
        CustomerData {
            name: "Ministerstvo financí".into(),
            street: "Letenská 525/15".into(),
            city: "Praha 1".into(),
            postal_code: "118 00".into(),
            ico: Some("00006947".into()),
            dic: None,
        }
    }

    fn list(app: &TestApp) -> Vec<shared::Customer> {
        app.block_on(backend::customers::list(&app.services.db))
            .unwrap()
    }

    #[test]
    fn adds_edits_and_deletes_customer() {
        let mut app = TestApp::new(Route::Customers);
        assert!(app.has_text("Zatím tu nejsou žádní odběratelé"));

        app.click_button("Přidat odběratele");
        assert!(app.has_text("Nový odběratel"));
        app.click_button("Uložit");
        assert!(app.has_text("Formulář obsahuje chyby"));
        // Název, ulice, město a PSČ (IČO je nepovinné).
        assert_eq!(app.count_text("Toto pole je povinné."), 4);

        app.fill("Název nebo jméno", " Ministerstvo financí ");
        app.fill("Ulice a číslo", "Letenská 525/15");
        app.fill("Město", "Praha 1");
        app.fill("PSČ", "118 00");
        app.fill("IČO (nepovinné)", "000 069 47");
        app.click_button("Uložit");

        // Po uložení zpět na seznamu.
        assert!(app.has_text("Letenská 525/15, 118 00 Praha 1"));
        assert_eq!(list(&app).len(), 1);
        assert_eq!(list(&app)[0].data, ministry());

        // Úprava přes název v seznamu.
        app.click_button("Ministerstvo financí");
        assert!(app.has_text("Úprava odběratele"));
        assert_eq!(app.value("IČO (nepovinné)"), "00006947");
        app.fill("Ulice a číslo", "Letenská 15");
        app.click_button("Uložit");
        assert!(app.has_text("Letenská 15, 118 00 Praha 1"));

        // Smazání: nejdřív zrušené, pak potvrzené.
        app.click_button("Smazat");
        assert!(app.has_text("Opravdu smazat odběratele „Ministerstvo financí“?"));
        app.click_button("Zrušit");
        assert!(!app.has_text("Opravdu smazat"));
        assert_eq!(list(&app).len(), 1);

        app.click_button("Smazat");
        app.harness
            .get_all_by_role_and_label(Role::Button, "Smazat")
            .last()
            .unwrap()
            .click();
        app.settle();
        assert!(app.has_text("Zatím tu nejsou žádní odběratelé"));
        assert!(list(&app).is_empty());
    }

    #[test]
    fn missing_customer_shows_notice() {
        let mut app = TestApp::new(Route::EditCustomer(42));
        assert!(app.has_text("Odběratel neexistuje"));
        app.click_button("Zpět na seznam odběratelů");
        assert!(app.has_text("Zatím tu nejsou žádní odběratelé"));
    }

    #[test]
    fn loads_data_from_ares() {
        let mut app = TestApp::with_ares(Route::NewCustomer, &backend::fake_ares::spawn());

        // Neplatné IČO se ověří bez dotazu do ARES.
        app.click_button("Načíst z ARES");
        assert!(app.has_text("Toto pole je povinné."));
        app.fill("IČO (nepovinné)", "27082441");
        app.click_button("Načíst z ARES");
        assert!(app.has_text("IČO nemá platnou kontrolní číslici"));

        app.fill("IČO (nepovinné)", "270 82 440");
        app.click_button("Načíst z ARES");
        assert!(app.has_text("Údaje jsou načtené z ARES"));
        assert_eq!(app.value("Název nebo jméno"), "Alza.cz a.s.");
        assert_eq!(app.value("Ulice a číslo"), "Jankovcova 1522/53");
        assert_eq!(app.value("Město"), "Praha 7");
        assert_eq!(app.value("PSČ"), "170 00");
        assert_eq!(app.value("DIČ (nepovinné)"), "CZ27082440");

        // Nenalezeno a chyba ARES jsou česky.
        app.fill("IČO (nepovinné)", "00000001");
        app.click_button("Načíst z ARES");
        assert!(app.has_text("Subjekt s tímto IČO v ARES není."));
        app.fill("IČO (nepovinné)", "00006947");
        app.click_button("Načíst z ARES");
        assert!(app.has_text("ARES teď neodpovídá."));
        // Formulář zůstal s údaji Alzy.
        assert_eq!(app.value("Název nebo jméno"), "Alza.cz a.s.");
    }

    #[test]
    fn customer_without_ico_can_be_saved() {
        let mut app = TestApp::new(Route::NewCustomer);
        app.fill("Název nebo jméno", "Müller GmbH");
        app.fill("Ulice a číslo", "Hauptstraße 1");
        app.fill("Město", "Berlin");
        app.fill("PSČ", "10115");
        app.fill("DIČ (nepovinné)", "DE123456789");
        app.click_button("Uložit");
        assert!(app.has_text("Hauptstraße 1, 10115 Berlin"));
        assert_eq!(list(&app)[0].data.ico, None);
    }

    #[test]
    fn form_is_locked_while_ares_loads() {
        // Server, který spojení přijme a nikdy neodpoví: dotaz do ARES visí.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/rest", silent.local_addr().unwrap());
        let mut app = TestApp::with_ares(Route::NewCustomer, &url);
        app.fill("IČO (nepovinné)", "27082440");
        app.harness
            .get_by_role_and_label(Role::Button, "Načíst z ARES")
            .click();
        app.harness.run();

        assert!(app.has_text("Načítám údaje z ARES"));
        for field in [
            "IČO (nepovinné)",
            "Název nebo jméno",
            "Ulice a číslo",
            "Město",
            "PSČ",
            "DIČ (nepovinné)",
        ] {
            assert!(app.is_disabled(Role::TextInput, field), "{field}");
        }
        assert!(app.is_disabled(Role::Button, "Načítám…"));
        assert!(app.is_disabled(Role::Button, "Uložit"));
    }

    #[test]
    fn unreachable_ares_is_reported() {
        let mut app = TestApp::new(Route::NewCustomer);
        app.fill("IČO (nepovinné)", "27082440");
        app.click_button("Načíst z ARES");
        assert!(app.has_text("ARES teď neodpovídá."));
    }
}

/// Vyplněné Moje údaje, odběratel Alza a řada pro rok `year` (přes `backend`).
/// Vrací id řady a odběratele.
pub fn seed(app: &TestApp, year: i32) -> (i64, i64) {
    let db = &app.services.db;
    app.block_on(async {
        backend::supplier::save(
            db,
            shared::Supplier {
                name: "Jan Novák".into(),
                street: "Dlouhá 1".into(),
                city: "Praha".into(),
                postal_code: "110 00".into(),
                ico: "27082440".into(),
                dic: Some("CZ8001011234".into()),
                vat_payer: true,
                bank_account: "19-2000145399/0800".into(),
                registry_note: shared::DEFAULT_REGISTRY_NOTE.into(),
            },
        )
        .await
        .unwrap();
        let customer = backend::customers::create(
            db,
            shared::CustomerData {
                name: "Alza.cz a.s.".into(),
                street: "Jankovcova 1522/53".into(),
                city: "Praha 7".into(),
                postal_code: "170 00".into(),
                ico: Some("27082440".into()),
                dic: Some("CZ27082440".into()),
            },
        )
        .await
        .unwrap();
        let series = backend::number_series::create(
            db,
            shared::NumberSeriesInput {
                year,
                start_from: 1,
            },
        )
        .await
        .unwrap();
        (series.id, customer.id)
    })
}

/// Vytvoří fakturu s jednou položkou přes `backend`.
pub fn create_invoice(app: &TestApp, series_id: i64, customer_id: i64) -> shared::Invoice {
    use rust_decimal::Decimal;
    use time::macros::date;
    app.block_on(backend::invoices::create(
        &app.services.db,
        shared::InvoiceInput {
            series_id: Some(series_id),
            customer_id: Some(customer_id),
            issue_date: date!(2026 - 10 - 23),
            taxable_date: Some(date!(2026 - 10 - 23)),
            due_date: date!(2026 - 11 - 06),
            currency: shared::Currency::CZK,
            items: vec![shared::InvoiceItem {
                quantity: Decimal::from(10),
                unit: "hod".into(),
                description: "Programování".into(),
                unit_price: Decimal::from(1000),
                vat_rate: Some(Decimal::from(21)),
            }],
        },
    ))
    .unwrap()
}

mod number_series {
    use super::*;

    #[test]
    fn creates_edits_and_deletes_series() {
        let mut app = TestApp::new(Route::NumberSeries);
        assert!(app.has_text("Zatím není založená žádná řada"));

        app.click_button("Založit řadu");
        assert!(app.has_text("Nová řada"));
        assert_eq!(app.value("Začít od"), "1");
        app.fill("Rok", "2026");
        app.fill("Začít od", "15");
        assert!(app.has_text("Další faktura dostane číslo 26-015."));
        app.click_button("Uložit");
        assert_eq!(app.count_text("26-015"), 1);
        assert!(!app.has_text("Nová řada"));

        // Nová řada předvyplní nejbližší volný rok, obsazený rok je chyba pole.
        app.click_button("Založit řadu");
        app.fill("Rok", "2026");
        app.click_button("Uložit");
        assert!(app.has_text("Řada pro tento rok už existuje."));
        app.fill("Rok", "dvacet");
        assert!(app.has_text("Zadejte celé číslo."));
        app.click_button("Zrušit");

        // Úprava „začít od“.
        app.click_button("Upravit");
        assert!(app.has_text("Řada 2026"));
        app.fill("Začít od", "20");
        app.click_button("Uložit");
        assert_eq!(app.count_text("26-020"), 1);

        // Smazání řady bez faktur.
        app.click_button("Smazat");
        assert!(app.has_text("Opravdu smazat číselnou řadu pro rok 2026?"));
        app.harness
            .get_all_by_role_and_label(Role::Button, "Smazat")
            .last()
            .unwrap()
            .click();
        app.settle();
        assert!(app.has_text("Zatím není založená žádná řada"));
    }

    #[test]
    fn series_with_invoices_is_locked() {
        let mut app = TestApp::new(Route::NumberSeries);
        let (series_id, customer_id) = seed(&app, 2026);
        create_invoice(&app, series_id, customer_id);
        app.harness.state_mut().navigate(Route::NumberSeries);
        app.settle();
        assert_eq!(app.count_text("26-002"), 1);

        // Smazat nejde, rok je zamčený.
        assert!(app.is_disabled(Role::Button, "Smazat"));
        app.click_button("Upravit");
        assert!(app.has_text("Rok nejde změnit, řada už obsahuje faktury."));
        app.fill("Začít od", "1");
        assert!(app.has_text("Další faktura dostane číslo 26-002."));
    }
}

mod invoices {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    /// Vybere položku v rozbalovacím seznamu s daným popiskem.
    fn select(app: &mut TestApp, combo: &str, option: &str) {
        app.harness
            .get_by_role_and_label(Role::ComboBox, combo)
            .click();
        app.settle();
        app.harness.get_by_label(option).click();
        app.settle();
    }

    #[test]
    fn new_invoice_needs_supplier_series_and_customer() {
        let mut app = TestApp::new(Route::NewInvoice);
        assert!(app.has_text("vyplňte prosím své fakturační údaje"));
        assert!(app.has_text("Není založená žádná číselná řada"));
        assert!(app.has_text("Zatím nemáte žádného odběratele."));
        app.click_button("Založit číselnou řadu");
        assert!(app.has_text("Zatím není založená žádná řada"));
    }

    #[test]
    fn editing_invoice_warns_about_earlier_issue_year_but_saves() {
        let mut app = TestApp::new(Route::Invoices);
        let (series_id, customer_id) = seed(&app, 2027);
        let mut invoice = create_invoice(&app, series_id, customer_id);
        assert_eq!(invoice.issue_date.year(), 2026);
        app.harness
            .state_mut()
            .navigate(Route::EditInvoice(invoice.id));
        app.settle();
        assert!(app.has_text("Datum vystavení je v roce 2026, ale řada je pro rok 2027."));
        app.click_button("Uložit");
        assert!(app.has_text("Číselná řada"));

        // Lednová faktura v řadě minulého roku je v pořádku.
        let series_2025 = app
            .block_on(backend::number_series::create(
                &app.services.db,
                shared::NumberSeriesInput {
                    year: 2025,
                    start_from: 1,
                },
            ))
            .unwrap()
            .id;
        invoice = create_invoice(&app, series_2025, customer_id);
        app.harness
            .state_mut()
            .navigate(Route::EditInvoice(invoice.id));
        app.settle();
        assert!(!app.has_text("Nejde o omyl?"));
    }

    #[test]
    fn item_errors_are_listed_under_the_item() {
        let mut app = TestApp::new(Route::Invoices);
        seed(&app, 2026);
        app.harness.state_mut().navigate(Route::NewInvoice);
        app.settle();
        app.fill("Počet, položka 1", "1,23456");
        app.click_button("Vystavit fakturu");
        assert!(app.has_text(
            "Popis: Toto pole je povinné.  Počet: Zadejte nejvýše 4 desetinná místa.  \
             MJ: Toto pole je povinné.  Cena za MJ: Toto pole je povinné."
        ));
    }

    #[test]
    fn incomplete_supplier_blocks_new_invoice() {
        let mut app = TestApp::new(Route::Invoices);
        seed(&app, 2026);
        // Plátce bez DIČ, uložený dřív, než se DIČ kontrolovalo.
        app.block_on(sqlx::query("UPDATE supplier SET dic = NULL").execute(&app.services.db))
            .unwrap();
        app.harness.state_mut().navigate(Route::NewInvoice);
        app.settle();
        assert!(app.has_text("Moje údaje nejsou úplné"));
        assert!(!app.has_text("Vystavit fakturu"));
        app.click_button("Opravit Moje údaje");
        app.click_button("Uložit");
        assert!(app.has_text("Toto pole je povinné."));
    }

    #[test]
    fn creates_invoice_with_items_and_totals() {
        let mut app = TestApp::new(Route::Invoices);
        seed(&app, 2026);
        app.harness.state_mut().navigate(Route::Invoices);
        app.settle();
        assert!(app.has_text("Zatím tu nejsou žádné faktury."));

        app.click_first_button("Nová faktura");
        assert!(app.has_text("Faktura bude mít číslo 26-001."));
        let today = app.services.today();
        assert_eq!(
            app.harness
                .get_by_role_and_label(Role::Button, "Datum vystavení")
                .value()
                .as_deref(),
            Some(shared::format::date(today).as_str())
        );
        let due = today + time::Duration::days(14);
        assert!(app.has_text(&format!("Splatnost {}", shared::format::date(due))));

        // Bez odběratele a popisu položky.
        app.click_button("Vystavit fakturu");
        assert!(app.has_text("Formulář obsahuje chyby"));
        // Odběratel u pole, popis, MJ a cena v řádku pod položkou.
        assert_eq!(app.count_text("Toto pole je povinné."), 1);
        assert!(app.has_text(
            "Popis: Toto pole je povinné.  MJ: Toto pole je povinné.  \
             Cena za MJ: Toto pole je povinné."
        ));

        select(&mut app, "Odběratel", "Alza.cz a.s. (IČO 27082440)");
        app.fill("Popis, položka 1", "Programování");
        app.fill("Počet, položka 1", "10");
        app.fill("MJ, položka 1", "hod");
        app.fill("Cena za MJ, položka 1", "1 000,50");
        assert_eq!(app.count_text("Toto pole je povinné."), 0);
        assert!(!app.has_text("Formulář obsahuje chyby"));
        // Živé součty: 10 × 1000,50 = 10 005,00, DPH 21 % = 2 101,05.
        assert!(app.has_text("12\u{a0}106,05\u{a0}Kč"));
        assert!(app.has_text("2\u{a0}101,05\u{a0}Kč"));

        // Další položka převezme MJ a sazbu, posun nahoru.
        app.click_button("Přidat položku");
        assert_eq!(app.value("MJ, položka 2"), "hod");
        assert_eq!(app.value("Sazba DPH, položka 2"), "21");
        app.fill("Popis, položka 2", "Sleva");
        app.fill("Cena za MJ, položka 2", "-500");
        app.click_button("Posunout nahoru, položka 2");
        assert_eq!(app.value("Popis, položka 1"), "Sleva");
        assert_eq!(app.value("Popis, položka 2"), "Programování");
        // (10 005 − 500) × 1,21 = 11 501,05
        assert!(app.has_text("11\u{a0}501,05\u{a0}Kč"));

        app.click_button("Vystavit fakturu");
        assert!(app.has_text("26-001"));
        assert!(app.has_text("11\u{a0}501,05\u{a0}Kč"));

        let invoices = app
            .block_on(backend::invoices::list(&app.services.db, None))
            .unwrap();
        assert_eq!(invoices.len(), 1);
        let invoice = app
            .block_on(backend::invoices::get(&app.services.db, invoices[0].id))
            .unwrap();
        assert_eq!(invoice.issue_date, today);
        assert_eq!(invoice.taxable_date, Some(today));
        assert_eq!(invoice.due_date, due);
        let descriptions: Vec<_> = invoice
            .items
            .iter()
            .map(|i| i.description.as_str())
            .collect();
        assert_eq!(descriptions, ["Sleva", "Programování"]);
        assert_eq!(invoice.items[1].unit_price, d("1000.50"));
    }

    #[test]
    fn edits_invoice() {
        let mut app = TestApp::new(Route::Invoices);
        let (series_id, customer_id) = seed(&app, 2026);
        let invoice = create_invoice(&app, series_id, customer_id);
        app.harness.state_mut().navigate(Route::Invoices);
        app.settle();

        app.click_button("26-001");
        assert!(app.has_text("Faktura 26-001"));
        assert!(app.has_text("Variabilní symbol 26001."));
        assert_eq!(app.value("Popis, položka 1"), "Programování");
        assert!(app.has_text("Faktura je vystavená jako plátce DPH."));

        app.harness
            .get_by_role_and_label(Role::RadioButton, "30 dní")
            .click();
        app.settle();
        app.fill("Počet, položka 1", "2,5");
        app.click_button("Uložit");
        assert!(app.has_text("26-001"));

        let updated = app
            .block_on(backend::invoices::get(&app.services.db, invoice.id))
            .unwrap();
        assert_eq!(
            updated.due_date,
            invoice.issue_date + time::Duration::days(30)
        );
        assert_eq!(updated.items[0].quantity, d("2.5"));
        assert_eq!(updated.number, invoice.number);
    }

    #[test]
    fn deleted_customer_stays_on_invoice() {
        let mut app = TestApp::new(Route::Invoices);
        let (series_id, customer_id) = seed(&app, 2026);
        let invoice = create_invoice(&app, series_id, customer_id);
        app.block_on(backend::customers::delete(&app.services.db, customer_id))
            .unwrap();
        app.harness
            .state_mut()
            .navigate(Route::EditInvoice(invoice.id));
        app.settle();
        assert_eq!(
            app.harness
                .get_by_role_and_label(Role::ComboBox, "Odběratel")
                .value()
                .as_deref(),
            Some("Alza.cz a.s. (smazán z adresáře)")
        );
        app.click_button("Uložit");
        assert!(app.has_text("26-001"));
    }

    #[test]
    fn only_last_invoice_can_be_deleted_and_filter_works() {
        let mut app = TestApp::new(Route::Invoices);
        let (s2026, customer_id) = seed(&app, 2026);
        let s2025 = app
            .block_on(backend::number_series::create(
                &app.services.db,
                shared::NumberSeriesInput {
                    year: 2025,
                    start_from: 1,
                },
            ))
            .unwrap()
            .id;
        create_invoice(&app, s2026, customer_id);
        create_invoice(&app, s2026, customer_id);
        create_invoice(&app, s2025, customer_id);
        app.harness.state_mut().navigate(Route::Invoices);
        app.settle();

        // Řádky: 26-002, 26-001, 25-001. Smazat jde 26-002 a 25-001.
        let disabled: Vec<bool> = {
            use egui_kittest::kittest::NodeT;
            app.harness
                .get_all_by_role_and_label(Role::Button, "Smazat")
                .map(|node| node.accesskit_node().is_disabled())
                .collect()
        };
        assert_eq!(disabled, [false, true, false]);

        app.harness
            .get_all_by_role_and_label(Role::Button, "Smazat")
            .next()
            .unwrap()
            .click();
        app.settle();
        assert!(app.has_text("Opravdu smazat fakturu 26-002?"));
        app.harness
            .get_all_by_role_and_label(Role::Button, "Smazat")
            .last()
            .unwrap()
            .click();
        app.settle();
        assert!(!app.has_text("26-002"));
        let disabled: Vec<bool> = {
            use egui_kittest::kittest::NodeT;
            app.harness
                .get_all_by_role_and_label(Role::Button, "Smazat")
                .map(|node| node.accesskit_node().is_disabled())
                .collect()
        };
        assert_eq!(disabled, [false, false]);

        select(&mut app, "Číselná řada", "Řada 2025");
        assert!(app.has_text("25-001"));
        assert!(!app.has_text("26-001"));
    }

    #[test]
    fn non_payer_form_has_no_vat() {
        let mut app = TestApp::new(Route::NewInvoice);
        seed(&app, 2026);
        let mut supplier = app
            .block_on(backend::supplier::load(&app.services.db))
            .unwrap()
            .unwrap();
        supplier.vat_payer = false;
        supplier.dic = None;
        app.block_on(backend::supplier::save(&app.services.db, supplier))
            .unwrap();
        app.harness.state_mut().navigate(Route::NewInvoice);
        app.settle();

        assert!(app.has_text("Nejste plátce DPH, faktura bude bez DPH."));
        assert!(!app.has_text("Datum zdanitelného plnění"));
        assert!(!app.has_text("DPH %"));
        assert!(app.has_text("Faktura je bez DPH (neplátce DPH)."));

        select(&mut app, "Odběratel", "Alza.cz a.s. (IČO 27082440)");
        app.fill("Popis, položka 1", "Konzultace");
        app.fill("MJ, položka 1", "ks");
        app.fill("Cena za MJ, položka 1", "1500");
        app.click_button("Vystavit fakturu");
        let invoices = app
            .block_on(backend::invoices::list(&app.services.db, None))
            .unwrap();
        assert_eq!(invoices[0].total_with_vat, d("1500"));
    }
}

mod pdf {
    use super::*;

    /// Přehled s jednou fakturou 26-001.
    fn app_with_invoice() -> (TestApp, shared::Invoice) {
        let mut app = TestApp::new(Route::Invoices);
        let (series_id, customer_id) = seed(&app, 2026);
        let invoice = create_invoice(&app, series_id, customer_id);
        app.harness.state_mut().navigate(Route::Invoices);
        app.settle();
        (app, invoice)
    }

    #[test]
    fn saves_and_opens_pdf_from_list() {
        let (mut app, _) = app_with_invoice();
        let dir = temp_dir("list");
        // Bez přípony, doplní se `.pdf`.
        *app.desktop.save_to.lock().unwrap() = Some(dir.join("faktura"));

        app.click_button("PDF");
        let path = dir.join("faktura.pdf");
        assert_eq!(
            *app.desktop.suggested.lock().unwrap(),
            ["jannovak-26-001.pdf"]
        );
        assert!(app.has_text("PDF je uložené v"));
        assert!(std::fs::read(&path).unwrap().starts_with(b"%PDF-"));
        assert_eq!(*app.desktop.opened.lock().unwrap(), [path]);
    }

    #[test]
    fn asks_before_overwriting_file_with_added_extension() {
        let (mut app, _) = app_with_invoice();
        let dir = temp_dir("overwrite");
        let path = dir.join("faktura.pdf");
        std::fs::write(&path, b"stary soubor").unwrap();
        // Dialog potvrdil jen „faktura“, „faktura.pdf“ by se přepsal bez ptaní.
        *app.desktop.save_to.lock().unwrap() = Some(dir.join("faktura"));

        app.click_button("PDF");
        assert!(app.has_text("Soubor faktura.pdf už existuje. Chcete ho přepsat?"));
        app.click_button("Zrušit");
        assert!(!app.has_text("už existuje"));
        assert!(!app.has_text("Připravuji PDF"));
        assert_eq!(std::fs::read(&path).unwrap(), b"stary soubor");
        assert!(app.desktop.opened.lock().unwrap().is_empty());

        app.click_button("PDF");
        app.click_button("Přepsat");
        assert!(app.has_text("PDF je uložené v"));
        assert!(std::fs::read(&path).unwrap().starts_with(b"%PDF-"));

        // Tečka v názvu není přípona: „faktura 26.10“ se uloží jako
        // „faktura 26.10.pdf“ a na existující soubor se aplikace taky zeptá.
        let dotted = dir.join("faktura 26.10.pdf");
        std::fs::write(&dotted, b"stary soubor").unwrap();
        *app.desktop.save_to.lock().unwrap() = Some(dir.join("faktura 26.10"));
        app.click_button("PDF");
        assert!(app.has_text("Soubor faktura 26.10.pdf už existuje. Chcete ho přepsat?"));
        app.click_button("Přepsat");
        assert!(app.has_text("PDF je uložené v"));
        assert!(std::fs::read(&dotted).unwrap().starts_with(b"%PDF-"));
        assert!(!dir.join("faktura 26.10").exists());

        // Soubor vybraný v dialogu i s příponou přepíše bez dalšího dotazu
        // (přepsání potvrdil systémový dialog).
        std::fs::write(&path, b"stary soubor").unwrap();
        *app.desktop.save_to.lock().unwrap() = Some(path.clone());
        app.click_button("PDF");
        assert!(!app.has_text("už existuje"));
        assert!(std::fs::read(&path).unwrap().starts_with(b"%PDF-"));
    }

    #[test]
    fn warns_about_characters_missing_in_pdf_font() {
        let (mut app, invoice) = app_with_invoice();
        let dir = temp_dir("missing-chars");
        *app.desktop.save_to.lock().unwrap() = Some(dir.join("faktura.pdf"));

        // Běžná faktura upozornění nemá.
        app.click_button("PDF");
        assert!(app.has_text("PDF je uložené v"));
        assert!(!app.has_text("písmo faktury nemá"));

        // Popis s čínským písmem a emoji (přehled popisy neukazuje, testy UI by
        // na znaku chybějícím i v písmech rozhraní spadly).
        let mut input = shared::InvoiceInput {
            series_id: None,
            customer_id: None,
            issue_date: invoice.issue_date,
            taxable_date: invoice.taxable_date,
            due_date: invoice.due_date,
            currency: invoice.currency,
            items: invoice.items.clone(),
        };
        input.items[0].description = "Čaj 中文 🍵".into();
        app.block_on(backend::invoices::update(
            &app.services.db,
            invoice.id,
            input,
        ))
        .unwrap();
        app.click_button("PDF");
        assert!(app.has_text("PDF je uložené v"));
        assert!(app.has_text("písmo faktury nemá, v PDF jsou místo nich prázdné čtverečky"));
        assert!(dir.join("faktura.pdf").exists());
    }

    #[test]
    fn cancelled_dialog_does_nothing() {
        let (mut app, _) = app_with_invoice();
        app.click_button("PDF");
        assert_eq!(app.desktop.suggested.lock().unwrap().len(), 1);
        assert!(app.desktop.opened.lock().unwrap().is_empty());
        assert!(!app.has_text("PDF je uložené"));
        assert!(!app.has_text("Připravuji PDF"));
    }

    #[test]
    fn write_error_is_reported_in_czech() {
        let (mut app, _) = app_with_invoice();
        let dir = temp_dir("missing");
        *app.desktop.save_to.lock().unwrap() =
            Some(dir.join("neexistujici-slozka").join("faktura.pdf"));
        app.click_button("PDF");
        assert!(app.has_text("PDF se nepodařilo uložit."));
        assert!(app.desktop.opened.lock().unwrap().is_empty());
    }

    #[test]
    fn saves_pdf_from_invoice_form() {
        let (mut app, invoice) = app_with_invoice();
        let dir = temp_dir("form");
        *app.desktop.save_to.lock().unwrap() = Some(dir.join("f.pdf"));
        app.harness
            .state_mut()
            .navigate(Route::EditInvoice(invoice.id));
        app.settle();
        app.click_button("Uložit PDF");
        assert!(app.has_text("PDF je uložené v"));
        assert!(dir.join("f.pdf").exists());
    }

    #[test]
    fn new_invoice_has_no_pdf_button() {
        let mut app = TestApp::new(Route::NewInvoice);
        seed(&app, 2026);
        app.harness.state_mut().navigate(Route::NewInvoice);
        app.settle();
        assert!(app.has_text("Vystavit fakturu"));
        assert!(!app.has_text("Uložit PDF"));
    }
}

mod unsaved_changes {
    use super::*;
    use eframe::egui::{ViewportCommand, ViewportEvent, ViewportId};

    const QUESTION: &str = "Máte neuložené změny.";

    /// Uživatel zavírá okno (křížek v titulku).
    fn request_close(app: &mut TestApp) {
        app.harness
            .input_mut()
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        app.harness.step();
    }

    /// Příkazy pro okno z posledního snímku.
    fn commands(app: &TestApp) -> Vec<ViewportCommand> {
        app.harness.output().viewport_output[&ViewportId::ROOT]
            .commands
            .clone()
    }

    #[test]
    fn leaving_changed_invoice_form_asks_first() {
        let mut app = TestApp::new(Route::Invoices);
        seed(&app, 2026);
        app.harness.state_mut().navigate(Route::NewInvoice);
        app.settle();

        // Nezměněný formulář (i s předvyplněnou řadou) jde opustit bez dotazu.
        app.click_button("Odběratelé");
        assert!(!app.has_text(QUESTION));
        assert!(app.has_text("Přidat odběratele"));

        app.click_button("Nová faktura");
        app.fill("Popis, položka 1", "Programování");
        app.click_button("Odběratelé");
        assert!(app.has_text(QUESTION));
        app.click_button("Zrušit");
        assert!(!app.has_text(QUESTION));
        assert_eq!(app.value("Popis, položka 1"), "Programování");

        // Odkaz na stránce se ptá taky.
        app.click_button("Zpět na přehled");
        assert!(app.has_text(QUESTION));
        app.click_button("Zahodit změny");
        assert!(!app.has_text(QUESTION));
        assert!(app.has_text("Zatím tu nejsou žádné faktury."));
    }

    #[test]
    fn saved_form_leaves_without_asking() {
        let mut app = TestApp::new(Route::Invoices);
        let (series_id, customer_id) = seed(&app, 2026);
        create_invoice(&app, series_id, customer_id);
        app.harness.state_mut().navigate(Route::Invoices);
        app.settle();

        app.click_button("26-001");
        app.fill("Počet, položka 1", "2");
        app.click_button("Uložit");
        assert!(!app.has_text(QUESTION));
        assert!(app.has_text("Číselná řada"));

        // Uložené Moje údaje: po uložení odchod bez dotazu, po úpravě s dotazem.
        app.harness.state_mut().navigate(Route::Supplier);
        app.settle();
        app.click_button("Faktury");
        assert!(!app.has_text(QUESTION));
        app.click_button("Moje údaje");
        app.fill("Město", "Brno");
        app.click_button("Uložit");
        assert!(app.has_text("Údaje jsou uložené."));
        app.click_button("Faktury");
        assert!(!app.has_text(QUESTION));
    }

    #[test]
    fn changed_customer_and_series_forms_ask_first() {
        let mut app = TestApp::new(Route::NewCustomer);
        app.fill("Název nebo jméno", "Ministerstvo");
        app.click_button("Zpět na seznam");
        assert!(app.has_text(QUESTION));
        app.click_button("Zahodit změny");
        assert!(app.has_text("Přidat odběratele"));

        app.harness.state_mut().navigate(Route::NumberSeries);
        app.settle();
        app.click_first_button("Založit řadu");
        // Otevřený, ale nezměněný formulář řady.
        app.click_button("Faktury");
        assert!(!app.has_text(QUESTION));
        app.click_button("Číselné řady");
        app.click_first_button("Založit řadu");
        app.fill("Začít od", "15");
        app.click_button("Faktury");
        assert!(app.has_text(QUESTION));
        app.click_button("Zahodit změny");
        assert!(app.has_text("Zatím tu nejsou žádné faktury."));
    }

    #[test]
    fn switching_series_form_asks_first() {
        let mut app = TestApp::new(Route::NumberSeries);
        app.block_on(backend::number_series::create(
            &app.services.db,
            shared::NumberSeriesInput {
                year: 2026,
                start_from: 1,
            },
        ))
        .unwrap();
        app.harness.state_mut().navigate(Route::NumberSeries);
        app.settle();

        app.click_first_button("Založit řadu");
        app.fill("Začít od", "15");
        // Úprava jiné řady se nejdřív zeptá.
        app.click_button("Upravit");
        assert!(app.has_text("Rozepsaná řada má neuložené změny."));
        // „Zrušit“ je i ve formuláři řady, dialog je poslední.
        app.harness
            .get_all_by_role_and_label(Role::Button, "Zrušit")
            .last()
            .unwrap()
            .click();
        app.settle();
        assert!(app.has_text("Nová řada"));
        assert_eq!(app.value("Začít od"), "15");

        app.click_button("Upravit");
        app.click_button("Zahodit změny");
        assert!(app.has_text("Řada 2026"));
        assert_eq!(app.value("Začít od"), "1");

        // Nezměněný formulář se přepne bez ptaní.
        app.click_first_button("Založit řadu");
        assert!(!app.has_text("Rozepsaná řada"));
        assert!(app.has_text("Nová řada"));
    }

    /// Vyplněné Moje údaje, zatím neuložené.
    fn fill_supplier(app: &mut TestApp) {
        app.fill("Jméno a příjmení", "Jan Novák");
        app.fill("Ulice a číslo", "Dlouhá 1");
        app.fill("Město", "Praha");
        app.fill("PSČ", "110 00");
        app.fill("IČO", "27082440");
        app.fill("Číslo účtu", "19-2000145399/0800");
    }

    #[test]
    fn leaving_is_blocked_while_saving() {
        let mut app = TestApp::new(Route::Supplier);
        fill_supplier(&mut app);

        // Zámek databáze z jiného spojení: ukládání počká, než ho test pustí.
        let mut lock = app.block_on(app.services.db.acquire()).unwrap();
        app.block_on(sqlx::query("BEGIN IMMEDIATE").execute(&mut *lock))
            .unwrap();
        app.harness
            .get_by_role_and_label(Role::Button, "Uložit")
            .click();
        app.harness.run();
        assert!(app.has_text("Ukládám…"));

        // Navigace je neaktivní a zavření okna se odloží.
        assert!(app.is_disabled(Role::Button, "Faktury"));
        request_close(&mut app);
        assert!(commands(&app).contains(&ViewportCommand::CancelClose));
        assert!(!app.has_text(QUESTION));
        assert!(app.has_text("Ukládám…"));

        // Po uložení se okno zavře samo, změny jsou uložené.
        // Spojení se vrací do poolu, musí se pustit uvnitř runtime.
        app.block_on(async move {
            sqlx::query("COMMIT").execute(&mut *lock).await.unwrap();
            drop(lock);
        });
        let started = Instant::now();
        while !commands(&app).contains(&ViewportCommand::Close) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "window did not close"
            );
            app.harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        let saved = app
            .block_on(backend::supplier::load(&app.services.db))
            .unwrap()
            .unwrap();
        assert_eq!(saved.name, "Jan Novák");
    }

    #[test]
    fn two_dialogs_at_once_are_independent() {
        let mut app = TestApp::new(Route::Invoices);
        let (series_id, customer_id) = seed(&app, 2026);
        let invoice = create_invoice(&app, series_id, customer_id);
        let dir = temp_dir("two-dialogs");
        std::fs::write(dir.join("f.pdf"), b"stary soubor").unwrap();
        *app.desktop.save_to.lock().unwrap() = Some(dir.join("f"));
        app.harness
            .state_mut()
            .navigate(Route::EditInvoice(invoice.id));
        app.settle();

        // Dotaz na přepsání PDF a k tomu zavření okna s neuloženými změnami.
        app.fill("Počet, položka 1", "2");
        app.click_button("Uložit PDF");
        assert!(app.has_text("Soubor f.pdf už existuje."));
        request_close(&mut app);
        app.settle();
        assert!(app.has_text(QUESTION));
        assert!(app.has_text("Soubor f.pdf už existuje."));

        // Odpověď v horním dialogu (zavření okna) nezavře ten spodní.
        app.harness
            .get_all_by_role_and_label(Role::Button, "Zrušit")
            .last()
            .unwrap()
            .click();
        app.settle();
        assert!(!app.has_text(QUESTION));
        assert!(app.has_text("Soubor f.pdf už existuje."));
        app.click_button("Přepsat");
        assert!(app.has_text("PDF je uložené v"));
        assert_eq!(app.value("Počet, položka 1"), "2");
    }

    #[test]
    fn closing_window_with_changes_asks_first() {
        let mut app = TestApp::new(Route::Supplier);

        // Bez změn se okno zavře.
        request_close(&mut app);
        assert!(!commands(&app).contains(&ViewportCommand::CancelClose));
        app.settle();
        assert!(!app.has_text(QUESTION));

        app.fill("Jméno a příjmení", "Jan Novák");
        request_close(&mut app);
        assert!(commands(&app).contains(&ViewportCommand::CancelClose));
        app.settle();
        assert!(app.has_text(QUESTION));

        // Zrušení dialogu okno nechá otevřené.
        app.click_button("Zrušit");
        assert!(!app.has_text(QUESTION));
        assert_eq!(app.value("Jméno a příjmení"), "Jan Novák");

        request_close(&mut app);
        app.settle();
        app.harness
            .get_by_role_and_label(Role::Button, "Zahodit změny")
            .click();
        app.harness.step();
        assert!(commands(&app).contains(&ViewportCommand::Close));
    }
}

mod stale_messages {
    use super::*;

    #[test]
    fn saved_message_disappears_after_edit() {
        let mut app = TestApp::new(Route::Supplier);
        supplier::fill_valid(&mut app);
        app.click_button("Uložit");
        assert!(app.has_text("Údaje jsou uložené."));
        app.fill("Město", "Brno");
        assert!(!app.has_text("Údaje jsou uložené."));
    }

    #[test]
    fn failed_save_message_disappears_after_edit() {
        let mut app = TestApp::new(Route::Supplier);
        app.click_button("Uložit");
        assert!(app.has_text("Formulář obsahuje chyby"));
        app.fill("Jméno a příjmení", "Jan Novák");
        assert!(!app.has_text("Formulář obsahuje chyby"));
        // Chyby polí po prvním pokusu o uložení zůstávají a přepočítávají se.
        assert!(app.has_text("Toto pole je povinné."));
    }

    #[test]
    fn ares_errors_disappear_after_editing_ico() {
        let mut app = TestApp::with_ares(Route::NewCustomer, &backend::fake_ares::spawn());
        app.fill("IČO (nepovinné)", "123");
        app.click_button("Načíst z ARES");
        assert!(app.has_text("IČO musí mít právě 8 číslic."));
        app.fill("IČO (nepovinné)", "1234567");
        assert!(!app.has_text("IČO musí mít právě 8 číslic."));

        app.fill("IČO (nepovinné)", "12345679");
        app.click_button("Načíst z ARES");
        assert!(app.has_text("Subjekt s tímto IČO v ARES není."));
        app.fill("IČO (nepovinné)", "27082440");
        assert!(!app.has_text("Subjekt s tímto IČO v ARES není."));
    }
}
