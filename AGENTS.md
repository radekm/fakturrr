# Pravidla pro práci na projektu

Fakturrr! je desktopová aplikace pro vystavování faktur. Co se má implementovat, popisuje `PLAN.md`.

## Jazyk

- Komunikace s uživatelem česky.
- Dokumentace česky (`README.md`, `PLAN.md`, tento soubor a další).
- Komentáře ve zdrojovém kódu česky.
- Chybové hlášky programu a logování anglicky.
- Texty uživatelského rozhraní česky. Uživatel nikdy nevidí anglický text:
  - chyby z `backend` (`AppError`) převádí aplikace na vlastní české hlášky (`app::messages::error_message`),
  - chyby polí formuláře jsou strukturované (`ValidationErrors`) a aplikace k nim má české texty (`app::messages::field_error`),
  - anglické hlášky a technické detaily jdou jen do logu.

## Technologie

- Vše v Rustu.
- Uživatelské rozhraní: egui (eframe) v crate `app`, spustitelný soubor `fakturrr`.
- Data a logika bez UI: crate `backend` (databáze, operace nad daty, PDF, QR Platba, ARES, logování). Neví nic o egui.
- Datové typy, validace, výpočty, české formátování a číslování: crate `shared` (bez databáze, bez UI).
- Operace nad daty jsou asynchronní a běží na runtime tokio mimo vlákno UI (`app::services::Services::spawn`). Vlákno UI nikdy nečeká na databázi, ARES ani sázení PDF. Jedinou výjimkou je modální systémový dialog pro uložení souboru.
- Databáze SQLite přes sqlx. Dotazy se píší jako `sqlx::query` / `sqlx::query_as` (bez maker `query!`, která potřebují databázi při kompilaci).
- Nové crates přidávat jen po dohodě s uživatelem. Verze patří do `[workspace.dependencies]`.

## Peníze a čísla

- Částky, množství a sazby DPH jsou `rust_decimal::Decimal`, nikdy `f64`.
- V databázi se `Decimal` ukládá jako text.
- Zaokrouhlení na haléře přes `shared::calc::round_money`.

## Logování

- Používat `tracing` se strukturovanými poli: `tracing::info!(invoice_id, number = %number, "Invoice created")`, ne `format!` do zprávy.
- Chyby se nelogují ručně. Funkce v `backend` vrací `AppError` a ta se zaloguje jednou (`AppError::log`). V aplikaci to dělá `Services::spawn`, když úloha skončí chybou.
- Interní chyby se uživateli neukazují v detailu, jen česká hláška s odkazem na log. Detail jde do logu.

## Databáze

- Schéma se mění jen novou migrací v `backend/migrations`. Existující migrace se neupravují.
- Operace, které musí být konzistentní (přidělení čísla faktury a vložení faktury, uložení faktury s položkami), běží v jedné transakci.

## Kvalita

- Před dokončením práce musí projít:
  - `cargo fmt --all`
  - `cargo clippy --workspace --all-targets` bez varování
  - `cargo test`
- Logika (výpočty, validace, číslování, převody) má mít unit testy.
- Po dokončení části z `PLAN.md` ji tam odškrtnout. Pokud se během práce změní rozhodnutí, upravit `PLAN.md`.

## Testy a ověření

- Operace nad daty se testují v `backend` přímým voláním funkcí: `backend/src/test_util.rs` má `test_db()` (databáze v paměti) a pomůcky pro vložení dat přímo do databáze (`insert_series`, `insert_invoice`).
- ARES se v testech nevolá. Testy v `backend` i v aplikaci spouští falešný ARES na náhodném portu (`backend::fake_ares`, pro aplikaci přes funkci crate `test-support`).
- Aplikace se testuje přes `egui_kittest` v `app/src/tests.rs`:
  - `TestApp` spustí aplikaci bez okna nad databází v paměti a s falešným dialogem pro soubory (`FakeDesktop`),
  - `fill`, `click_button` a `click_first_button` ovládají formuláře podle popisků, `settle` počká na úlohy na pozadí,
  - `seed` a `create_invoice` připraví data přímo přes `backend`,
  - testovat i chybové cesty a že uživatel nikde nevidí angličtinu.
- Vzhled ověřit podle snímků, ne jen testy: `FAKTURRR_SCREENSHOTS=/tmp/snimky cargo test -p app screenshots -- --ignored` uloží PNG jednotlivých stránek. Potřebuje GPU nebo Mesa, v cloudu funguje. Nové stránky a stavy přidat do testu `screenshots`.
- Skutečné okno jde v cloudu spustit ve virtuálním displeji, v dočasné složce (databáze a logy vznikají v pracovním adresáři): `Xvfb :98 -screen 0 1280x900x24 &`, pak `DISPLAY=:98 target/debug/fakturrr`, snímek `DISPLAY=:98 import -window root okno.png`, ukončení `kill $(pgrep -x fakturrr)`.
- Systémový dialog pro uložení (`rfd`) se v cloudu otevřít nedá (chybí xdg-desktop-portal), ověřuje ho uživatel na svém počítači.
- V cloudovém prostředí je ARES (`ares.gov.cz`) blokovaný, skutečné volání skončí hláškou, že ARES neodpovídá.
