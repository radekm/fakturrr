# Fakturrr!

Desktopová aplikace pro vystavování faktur. Je určená pro jednoho uživatele, běží na Linuxu, Windows i macOS.

Stav a plán vývoje jsou v [PLAN.md](PLAN.md), pravidla pro vývoj v [AGENTS.md](AGENTS.md).

## Struktura

- `shared` – datové typy, validace, výpočet DPH, české formátování, číslo faktury.
- `backend` – práce s daty bez uživatelského rozhraní: databáze SQLite, PDF faktur přes Typst, QR Platba, ARES, logování. Písmo Fira Sans je v `backend/assets/fonts` (licence SIL Open Font License, `OFL.txt`).
- `app` – uživatelské rozhraní v egui (eframe), spustitelný soubor `fakturrr`.

## Požadavky

- Rust (stable).
- Na Linuxu běžné grafické prostředí (X11 nebo Wayland). Dialog pro uložení PDF používá xdg-desktop-portal, který bývá součástí desktopového prostředí.

## Spuštění

```sh
cargo run --release
```

Aplikace ukládá do adresáře, ze kterého je spuštěná, databázi `fakturrr.sqlite` a logy do složky `logs/`. Databázi stačí zálohovat zkopírováním souboru `fakturrr.sqlite` při zavřené aplikaci. Za běhu jsou vedle něj ještě soubory `fakturrr.sqlite-wal` a `fakturrr.sqlite-shm` s posledními změnami, při řádném zavření aplikace se zapíšou do hlavního souboru a zmizí. Pokud po pádu aplikace zůstanou, patří k databázi a kopírují se s ní.

## Vývoj

Testy (včetně testů uživatelského rozhraní, běží bez okna):

```sh
cargo test
```

Snímky obrazovky jednotlivých stránek pro kontrolu vzhledu:

```sh
FAKTURRR_SCREENSHOTS=/tmp/snimky cargo test -p app screenshots -- --ignored
```

GitHub Actions (`.github/workflows/ci.yml`) při každém pushi na `main` a u pull requestů spouští `cargo fmt` a `cargo clippy` a na Linuxu, Windows a macOS testy (sestaví i aplikaci).

## Licence

Zdrojový kód je pod licencí zlib, viz [LICENSE](LICENSE).

Písmo Fira Sans v `backend/assets/fonts` má vlastní licenci SIL Open Font License 1.1 ([OFL.txt](backend/assets/fonts/OFL.txt)).
