# Pravidla pro práci na projektu

Fakturrr! je webová aplikace pro vystavování faktur. Co se má implementovat, popisuje `PLAN.md`.

## Jazyk

- Komunikace s uživatelem česky.
- Dokumentace česky (`README.md`, `PLAN.md`, tento soubor a další).
- Komentáře ve zdrojovém kódu česky.
- Chybové hlášky programu a logování anglicky.
- Texty uživatelského rozhraní česky. Klient uživateli nikdy neukazuje anglické texty:
  - chyby ze serveru převádí na vlastní české hlášky (`client::api::ApiError`),
  - chyby polí formuláře přichází strukturovaně (`ErrorResponse::fields`) a klient k nim má české texty,
  - anglické hlášky serveru a technické detaily jdou jen do konzole prohlížeče.

## Technologie

- Vše v Rustu.
- Frontend: Leptos (CSR) v crate `client`, sestavení přes Trunk.
- Backend: Axum v crate `server`. Leptos se na serveru nepoužívá, žádné server functions. Klient a server komunikují přes JSON API pod `/api`.
- Typy API a logika potřebná na obou stranách (výpočty, číslo faktury) patří do crate `shared`. Ten se musí dát zkompilovat pro WASM.
- Databáze SQLite přes sqlx. Dotazy se píší jako `sqlx::query` / `sqlx::query_as` (bez maker `query!`, která potřebují databázi při kompilaci).
- Nové crates přidávat jen po dohodě s uživatelem. Verze patří do `[workspace.dependencies]`.

## Peníze a čísla

- Částky, množství a sazby DPH jsou `rust_decimal::Decimal`, nikdy `f64`.
- V JSON se `Decimal` přenáší jako řetězec, v databázi se ukládá jako text.
- Zaokrouhlení na haléře přes `shared::calc::round_money`.

## Logování

- Používat `tracing` se strukturovanými poli: `tracing::info!(invoice_id, number = %number, "Invoice created")`, ne `format!` do zprávy.
- Chyby v handlerech se nelogují ručně. Vrací se `AppError` a ta se zaloguje jednou při převodu na HTTP odpověď.
- Interní chyby se klientovi neposílají v detailu, jen „Internal server error“. Detail jde do logu.

## Databáze

- Schéma se mění jen novou migrací v `server/migrations`. Existující migrace se neupravují.
- Operace, které musí být konzistentní (přidělení čísla faktury a vložení faktury, uložení faktury s položkami), běží v jedné transakci.

## Kvalita

- Před dokončením práce musí projít:
  - `cargo fmt --all`
  - `cargo clippy --workspace --all-targets` pro server a shared bez varování
  - `cargo clippy -p client --target wasm32-unknown-unknown` bez varování
  - `cargo test`
- Logika (výpočty, validace, číslování, převody) má mít unit testy.
- Po dokončení části z `PLAN.md` ji tam odškrtnout. Pokud se během práce změní rozhodnutí, upravit `PLAN.md`.

## Testy a ověření

- Testy API jdou přes celý router: `server/src/test_util.rs` má `test_app()` (databáze v paměti), `call()` pro požadavek a pomůcky pro vložení dat přímo do databáze (`insert_series`, `insert_invoice`).
- ARES se v testech nevolá. Testy v `server/src/ares.rs` spouští falešný ARES na náhodném portu (`test_app_with_ares`).
- `cargo clippy --workspace --all-targets` kompiluje i klienta pro hostitele. Když přibude nový druh chyby (`FieldErrorKind`), hned upozorní na chybějící český text v `client/src/form.rs`.
- Klienta po změnách ověřit v prohlížeči, ne jen překladem:
  - Sestavení: `rustup target add wasm32-unknown-unknown`, `cargo install trunk --locked` (trvá desítky minut) a `cd client && trunk build --release`. Trunk si při prvním sestavení stáhne `wasm-bindgen` a `wasm-opt` z GitHubu.
  - Server spouštět z dočasné složky s vlastním `Config.json`, kde `wwwroot` je absolutní cesta k `client/dist`. Databáze a logy tak nevzniknou v repozitáři.
  - Zastavení serveru: `kill $(pgrep -x server)`. Ne `pkill -f target/debug/server`, to ukončí i příkaz, který ho volá.
  - Headless prohlížeč: `pip install --break-system-packages playwright` a `python3 -m playwright install chromium`. Testovací skripty patří do dočasné složky, ne do repozitáře.
  - Kontrolovat i chybové cesty (validace, chyby serveru, nedostupný server) a že uživatel nikde nevidí angličtinu. Odpovědi serveru jde v Playwright podvrhnout přes `page.route`.
- V cloudovém prostředí je ARES (`ares.gov.cz`) blokovaný. Skutečné volání se tam vrátí jako `502`. Úspěšné načtení se v prohlížeči ověří podvržením odpovědi `/api/ares/{ico}`.
