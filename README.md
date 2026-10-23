# Fakturrr!

Webová aplikace pro vystavování faktur. Je určená pro jednoho uživatele a běží lokálně bez přihlašování.

Stav a plán vývoje jsou v [PLAN.md](PLAN.md), pravidla pro vývoj v [AGENTS.md](AGENTS.md).

## Struktura

- `shared` – typy API a logika sdílená serverem a klientem (výpočet DPH, číslo faktury).
- `server` – backend v Axum, databáze SQLite, PDF faktur přes Typst. Písmo Fira Sans je v `server/assets/fonts` (licence SIL Open Font License, `OFL.txt`).
- `client` – frontend v Leptos, kompiluje se do WebAssembly přes Trunk.

## Požadavky

- Rust (stable) s cílem pro WebAssembly:

  ```sh
  rustup target add wasm32-unknown-unknown
  ```

- Trunk:

  ```sh
  cargo install trunk --locked
  ```

## Spuštění

V kořenovém adresáři repozitáře:

```sh
(cd client && trunk build --release)
cargo run --release -p server
```

Aplikace pak běží na <http://localhost:5000>.

Server čte konfiguraci ze souboru `Config.json` v adresáři, ze kterého je spuštěný:

```json
{
  "server": {
    "address": "localhost:5000",
    "wwwroot": "client/dist"
  }
}
```

Do stejného adresáře ukládá databázi `fakturrr.sqlite` a logy do složky `logs/`. Databázi stačí zálohovat zkopírováním souboru (při vypnutém serveru).

## Vývoj

Ve dvou terminálech:

```sh
cargo run -p server
```

```sh
cd client && trunk serve
```

Klient pak běží na <http://localhost:8080> a při změně kódu se sám přestaví. Volání `/api` přeposílá na server.

Testy:

```sh
cargo test
```

GitHub Actions (`.github/workflows/ci.yml`) při každém pushi na `main` a u pull requestů spouští `cargo fmt` a `cargo clippy` a na Linuxu, Windows a macOS testy a sestavení klienta přes Trunk.

## Licence

Zdrojový kód je pod licencí zlib, viz [LICENSE](LICENSE).

Písmo Fira Sans v `server/assets/fonts` má vlastní licenci SIL Open Font License 1.1 ([OFL.txt](server/assets/fonts/OFL.txt)).
