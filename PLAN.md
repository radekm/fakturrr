# Fakturrr! – plán

Webová aplikace pro vystavování faktur. Jeden uživatel, bez přihlašování, běží lokálně.

Tento soubor popisuje, co se má implementovat, a průběžně se v něm odškrtává hotová práce.

## Stav

- [x] 0. Kostra workspace (shared, server, client), logování, konfigurace, databáze a migrace
- [x] 1. Moje údaje
- [x] 2. Odběratelé a import z ARES
- [x] 3. Číselné řady
- [x] 4. Faktury a přehled faktur
- [x] 5. Export do PDF s QR platbou
- [ ] 6. Doladění vzhledu a ověření QR platby v bankovní aplikaci

## Architektura

- Cargo workspace se třemi crates:
  - `shared` – datové typy JSON API, výpočet součtů a DPH, číslo faktury a VS. Kompiluje se pro server i pro WASM.
  - `server` – Axum, SQLite přes sqlx, generování PDF (Typst) a QR kódu, volání ARES.
  - `client` – Leptos (CSR), sestavení přes Trunk do `client/dist`.
- Leptos se na serveru nepoužívá (žádné server functions). Klient a server komunikují přes JSON API pod `/api`.
- Server servíruje zkompilovaný klient ze složky `wwwroot`. Neznámé cesty mimo `/api` vrací `index.html`, aby fungovalo routování v klientovi.
- Částky, množství a sazby: `rust_decimal`, v JSON jako řetězec (`"1234.50"`), nikdy `f64`.
- Data v JSON jako `RRRR-MM-DD`.

## Konfigurace

`Config.json` v pracovním adresáři serveru:

```json
{
  "server": {
    "address": "localhost:5000",
    "wwwroot": "client/dist"
  }
}
```

Databáze má pevný název `fakturrr.sqlite` v pracovním adresáři serveru a v konfiguraci není.

## Logování

- `tracing`, strukturované logování: hodnoty jako pole, ne skládané do textu.
- Konzole: čitelný formát. Soubor: JSON v `logs/`, denní rotace, max. 20 souborů, úroveň INFO.
- Panic hook loguje panic přes tracing včetně místa vzniku.
- HTTP požadavky loguje `TraceLayer` z tower-http na úrovni INFO.
- Chyby handlerů se logují jednou, při převodu `AppError` na HTTP odpověď.
- Po načtení konfigurace se loguje jen „Config loaded“.

## Datový model

Schéma je v `server/migrations`.

- `supplier` – jediný řádek (id = 1) s údaji dodavatele.
- `customers` – odběratelé.
- `number_series` – číselné řady: rok (unikátní), „začít od“.
- `invoices` – faktura: odkaz na číselnou řadu, pořadové číslo (unikátní dvojice řada + pořadí), odkaz na odběratele, data, měna, snímek údajů dodavatele a odběratele.
- `invoice_items` – položky faktury s pořadím, mažou se kaskádou s fakturou.
- Desetinná čísla a data se ukládají jako text.

Úprava schématu pro číselné řady: migrace `0001_init.sql` už existuje a podle `AGENTS.md` se nemění. Přibude migrace `0002_number_series.sql`, která založí `number_series` a znovu vytvoří `invoices` a `invoice_items` s odkazem na řadu místo sloupce `year`. Tabulky faktur jsou zatím prázdné (nic do nich nezapisuje), takže je jde smazat a vytvořit znovu bez převodu dat.

## 1. Moje údaje

Pole: jméno, ulice, město, PSČ, IČO, DIČ (nepovinné), plátce DPH (ano/ne), číslo bankovního účtu, údaj o zápisu v rejstříku.

- Údaj o zápisu má výchozí text „Fyzická osoba zapsaná v živnostenském rejstříku“ a jde upravit.
- Číslo účtu se zadává v českém tvaru `předčíslí-číslo/kód banky` (předčíslí nepovinné).
- Validace na serveru:
  - IČO: 8 číslic, kontrolní součet modulo 11.
  - Číslo účtu: předčíslí max. 6 číslic, číslo 2–10 číslic, kód banky 4 číslice, kontrolní součet modulo 11 pro předčíslí i číslo.
  - Povinná pole nesmí být prázdná.
- IBAN se počítá z čísla účtu: `CZkk` + kód banky + předčíslí (6 číslic) + číslo (10 číslic), kontrolní číslice podle ISO 7064 (mod 97). Vlastní kód, bez dalších crates.
- Validace a převod jsou v `shared` (`validation`, `bank`), používá je server i klient.
  - Před validací se vstup vyčistí (`Supplier::normalized`): oříznou se mezery, z IČO a čísla účtu se odstraní mezery uvnitř, prázdné DIČ je `None`, číslo účtu se uloží v kanonickém tvaru bez úvodních nul (`19-2000145399/0800`).
  - Chyby jsou strukturované (pole + druh chyby). Server vrací `400` s `ErrorResponse`: anglická hláška se všemi chybami oddělenými středníkem (pro logy a vývojáře) a pole `fields` se strukturovanými chybami. Klient ukazuje u polí vlastní české texty, ať chybu zachytí sám, nebo ji vrátí server.

API:

- `GET /api/supplier` – údaje dodavatele, nebo `404`, pokud ještě nejsou vyplněné.
- `PUT /api/supplier` – uložení údajů.

Klient: stránka „Moje údaje“ s formulářem. Dokud údaje nejsou vyplněné, nejde vystavit fakturu a aplikace na to upozorní.

- Formulář validuje před odesláním, chyby ukazuje u polí a po prvním pokusu o uložení je přepočítává při psaní.
- Pod číslem účtu se průběžně zobrazuje IBAN, jakmile je číslo platné.
- Upozornění na nevyplněné údaje je zatím na stránce Moje údaje, ve formuláři faktury přibude ve fázi 4.

## 2. Odběratelé

Pole: název, ulice, město, PSČ, IČO, DIČ (nepovinné).

- Seznam, přidání, úprava, smazání.
- Smazání odběratele neovlivní jeho faktury (mají snímek údajů, odkaz se nastaví na NULL).
- Import z ARES: po zadání IČO tlačítko „Načíst z ARES“, které vyplní název, adresu a DIČ. Uživatel údaje může před uložením upravit.
- ARES volá server přes `reqwest` (REST API ARES, endpoint pro ekonomické subjekty podle IČO; přesnou adresu a tvar odpovědi ověřit při implementaci). Chyby ARES (nenalezeno, nedostupné) se vrací klientovi jako srozumitelná hláška.
- Validace (`CustomerData::normalized` a `validate` v `shared`): stejné čištění vstupu jako u dodavatele, název, ulice, město, PSČ a IČO jsou povinné, IČO musí projít kontrolou modulo 11. Duplicitní IČO se nehlídá.
- Pole formulářů označuje společný výčet `shared::Field` (dodavatel i odběratel).
- Seznam je seřazený podle názvu (`COLLATE NOCASE`, tedy bez české abecedy pro písmena s diakritikou).

ARES (`server/src/ares.rs`):

- `GET https://ares.gov.cz/ekonomicke-subjekty-v-be/rest/ekonomicke-subjekty/{ico}`, bez klíče, timeout 10 s.
- Z odpovědi se bere `obchodniJmeno`, `dic` a `sidlo`. Všechna pole jsou nepovinná a čísla (PSČ, čísla domů) se přijímají jako číslo i řetězec.
- Ulice: název ulice (nebo části obce, když obec nemá ulice) + číslo popisné/orientační s písmenem, např. „Jankovcova 1522/53“. Číslo evidenční jako „č. ev. 5“.
- Město: název obce, v Praze název obvodu („Praha 7“). PSČ ve tvaru „170 00“.
- Adresa bez rozpadu na části (např. zahraniční): celý text do ulice, město doplní uživatel.
- Před voláním ARES server ověří IČO (`400` s chybou pole). Nenalezeno → `404`, ARES nedostupný nebo nečekaná odpověď → `502` (detail jen v logu).
- Testy volají falešný ARES spuštěný v testu na náhodném portu.

API:

- `GET /api/customers`
- `POST /api/customers`
- `GET /api/customers/{id}`
- `PUT /api/customers/{id}`
- `DELETE /api/customers/{id}`
- `GET /api/ares/{ico}` – údaje z ARES ve tvaru `CustomerData`, nic neukládá.

`POST` vrací `201` s uloženým odběratelem, `DELETE` vrací `204`. Neexistující odběratel → `404`.

Klient:

- `/odberatele` – tabulka (název, IČO, DIČ, adresa, upravit, smazat). Smazání se potvrzuje dialogem.
- `/odberatele/novy` a `/odberatele/{id}` – formulář. IČO je nahoře s tlačítkem „Načíst z ARES“, které přepíše název, adresu a DIČ. Po uložení se vrací na seznam.

## 3. Číselné řady

Faktury se číslují v číselných řadách. Každá řada patří k jednomu roku a uživatel ji zakládá ručně v nastavení. Díky tomu jde v lednu vystavit fakturu ještě v řadě minulého roku (typicky za prosinec).

Pole řady: rok, „začít od“ (výchozí 1).

- Pro každý rok smí existovat nejvýše jedna řada.
- Rok musí být 2000–2099, aby prefix čísla faktury vyšel na dvě číslice.
- Další číslo v řadě se neukládá, ale počítá: vyšší z hodnot „nejvyšší použité pořadí + 1“ a „začít od“. Nemůže se tak rozejít se skutečnými fakturami.
- „Začít od“ jde změnit kdykoli. Snížení nic nerozbije (další číslo bude stále aspoň nejvyšší použité + 1), zvýšení záměrně vynechá čísla. Hodí se hlavně při přechodu z jiného programu (např. „začít od“ 15 → další faktura `26-015`).
- Řadu bez faktur jde smazat nebo jí změnit rok. Řadu s fakturami ne (server vrací `409`).
- „Začít od“ je 1–99 999 999, aby variabilní symbol (`rr` + pořadí) měl nejvýše 10 číslic.
- Rok mimo rozsah i obsazený rok jsou chyby pole (`400`, `FieldErrorKind::YearOutOfRange` a `YearTaken`), aby je klient ukázal u pole.
- Výpočet dalšího čísla a validace jsou v `shared::series` (`next_seq`, `NumberSeriesInput::validate` a `from_form`), použije je i formulář faktury.
- Kontrola a změna řady běží v jedné transakci. Databáze navíc smazání řady s fakturami odmítne sama (`ON DELETE RESTRICT`).

API:

- `GET /api/number-series` – seznam řad (nejnovější rok nahoře), každá s počtem faktur, nejvyšším použitým pořadím (`last_seq`) a dalším číslem, které se přidělí (`next_number`).
- `POST /api/number-series` – založení řady (rok, „začít od“).
- `PUT /api/number-series/{id}` – změna „začít od“, případně roku (jen u řady bez faktur).
- `DELETE /api/number-series/{id}` – jen u řady bez faktur.

Klient: stránka „Číselné řady“ v navigaci. Tabulka řad (rok, „začít od“, počet faktur, další číslo, např. „další: 26-015“) a tlačítko „Založit řadu“ s formulářem pro rok a „začít od“.

- Formulář se otevírá nad tabulkou, pro založení i úpravu. U nové řady se předvyplní letošní rok, a když už řada existuje, nejbližší volný další.
- Při psaní ukazuje, jaké číslo dostane další faktura (u řady s fakturami podle `last_seq`).
- U řady s fakturami je rok zamčený a tlačítko Smazat neaktivní.

## 4. Faktury

Pole: číselná řada, odběratel, datum vystavení, datum zdanitelného plnění (DUZP), datum splatnosti, měna.

- Splatnost: volba 14 dní / 30 dní / jiné datum. Ukládá se výsledné datum.
- Položky: počet, MJ (volný text, např. hod, ks, kg), popis, cena za MJ, sazba DPH v %.
- Pořadí položek jde měnit, položky jde přidávat a odebírat.
- Faktura musí mít alespoň jednu položku. Počet a cena mohou být desetinné, cena může být i záporná (sleva).

### Validace (`shared::invoice`)

- Popis, MJ, počet a cena za MJ jsou povinné. Počet nesmí být nula.
- Počet a cena: nejvýše 4 desetinná místa, v absolutní hodnotě nejvýše 999 999 999 (součty tak nepřetečou).
- Sazba DPH (jen plátce): volné číslo 0–100, nejvýše 2 desetinná místa, u nové položky předvyplněná 21. Další položka převezme MJ a sazbu z předchozí.
- Čísla se zadávají s desetinnou čárkou i tečkou, mezery se ignorují.
- Splatnost nesmí být dřív než datum vystavení (chyba pole, ne jen upozornění).
- U neplátce je pole DUZP skryté a ukládá se prázdné. Server sazby a DUZP neplátce zahodí, i kdyby je klient poslal.
- Server ověřuje hotový vstup (`InvoiceInput::normalized` a `validate`), klient převádí textová pole (`InvoiceInput::from_form`). Obě cesty používají stejné kontroly polí a dávají chyby ve stejném pořadí.
- Chyby polí položek označuje `Field::Item { index, field }` (index od 0), v JSON `{"item": {"index": 0, "field": "quantity"}}`.
- Neexistující řada nebo odběratel je chyba pole (`FieldErrorKind::NotFound`). Nevyplněné Moje údaje při vytvoření → `409`.

### Číslo faktury a VS

- Tvar `rr-xxx`: `rr` = poslední dvojčíslí roku číselné řady, `xxx` = pořadové číslo v řadě (min. 3 číslice).
- Variabilní symbol = `rrxxx`.
- Číselnou řadu uživatel vybírá u nové faktury. Předvyplní se řada pro rok data vystavení, pokud existuje, jinak nejnovější řada.
- Číslo přiděluje server při vytvoření faktury jako další číslo ve vybrané řadě (viz Číselné řady), v jedné transakci s vložením faktury. Zapisující transakce začínají `BEGIN IMMEDIATE`, aby dvě souběžná vytvoření nedostala stejné číslo. Když by další číslo přesáhlo 99 999 999, server vrací `409`.
- Řada se v klientovi předvyplní podle data vystavení a mění se s ním, dokud ji uživatel nevybere ručně.
- Po vytvoření se řada ani číslo faktury už nemění. Uživatel číslo nemůže zadat ani upravit.
- Pokud neexistuje žádná číselná řada, fakturu nejde vytvořit. Klient upozorní a nabídne odkaz na stránku „Číselné řady“.
- Datum vystavení nemusí být ve stejném roce jako řada (lednová faktura v řadě minulého roku je v pořádku).
- Pokud je datum vystavení v dřívějším roce, než je rok řady (např. řada `27`, datum v roce 2026), klient zobrazí upozornění, že jde nejspíš o omyl. Uložení to neblokuje.

### Mazání

- Smazat lze jen poslední fakturu v její číselné řadě (nejvyšší pořadové číslo). Její číslo se tím uvolní pro další fakturu.
- Pokus o smazání jiné faktury vrací `409`. V přehledu je u ostatních faktur mazání neaktivní s vysvětlením.
- Mazání vyžaduje potvrzení v klientovi.

### Snímek údajů

- K faktuře se ukládá kopie údajů dodavatele (včetně čísla účtu, plátcovství DPH a údaje o zápisu) a odběratele.
- Pozdější změna v Moje údaje nebo u odběratele se na existující faktury neprojeví.
- Snímek dodavatele se pořídí při vytvoření faktury a při úpravě se nemění.
- Snímek odběratele se pořídí při vytvoření faktury a při úpravě jen tehdy, když se změní vybraný odběratel.
- Při úpravě znamená `customer_id: null` „odběratel beze změny“. Hodí se u faktury, jejíž odběratel byl z adresáře smazán: formulář ho ukáže jako „(smazán z adresáře)“ a snímek zůstane.

### Plátce / neplátce DPH

Rozhoduje snímek dodavatele na faktuře.

- Plátce: u položek sazba DPH (povinná), DUZP povinné, na faktuře rekapitulace DPH po sazbách (základ, sazba, daň).
- Neplátce: bez sazeb DPH a rekapitulace, DUZP se nevyžaduje, na faktuře text „Nejsem plátce DPH.“

### Výpočty (`shared::calc`, hotovo)

- Základ položky = počet × cena za MJ, zaokrouhleno na haléře (polovina od nuly).
- Pro každou sazbu: součet základů, daň = součet × sazba / 100, zaokrouhleno na haléře.
- Celkem bez DPH = součet základů, celkem s DPH = základy + daně.
- Částka k úhradě na haléře, bez zaokrouhlení na celé koruny.
- Stejný výpočet používá klient pro živé zobrazení součtů i server pro PDF a přehled.

### Měna

Zatím jen CZK. Měna se ukládá ke každé faktuře, aby šlo později přidat EUR bez změny databáze.

### API

- `GET /api/invoices?series=<id>` – přehled (`InvoiceSummary`), nejnovější nahoře (rok řady a pořadí sestupně). Bez parametru všechny.
- `POST /api/invoices` – vytvoření (`InvoiceInput` včetně `series_id`), vrací `201` a `Invoice` s přiděleným číslem.
- `GET /api/invoices/{id}`
- `PUT /api/invoices/{id}` – úprava. `series_id` se ignoruje, řada se po vytvoření nemění.
- `DELETE /api/invoices/{id}` – vrací `204`, u jiné než poslední faktury v řadě `409`.

Neexistující faktura → `404`.

### Klient

- Přehled faktur: číslo, odběratel, datum vystavení, splatnost, částka s DPH, akce (upravit, PDF, smazat). Filtr podle číselné řady.
- Formulář faktury: výběr číselné řady (jen u nové faktury, u existující se zobrazí číslo), výběr odběratele, data, položky, živé součty a rekapitulace DPH.
- U nové faktury se vedle výběru řady zobrazuje číslo, které faktura dostane (např. „bude mít číslo 26-015“).
- Nová faktura má předvyplněné datum vystavení a DUZP na dnešek (podle místního času prohlížeče) a splatnost 14 dní.
- Dokud chybí Moje údaje, číselná řada nebo odběratel, formulář nové faktury se neukáže a místo něj jsou upozornění s odkazy.
- Částky a data se zobrazují česky (`shared::format`): `12 345,50 Kč`, `23. 10. 2026`.
- Po uložení se klient vrací na přehled. Odkaz na PDF je v přehledu zatím neaktivní, přibude ve fázi 5.

## 5. Export do PDF

- `GET /api/invoices/{id}/pdf` vrací PDF s hlavičkou `Content-Disposition: attachment; filename="…"`. Neexistující faktura → `404`.
- Klient na něj dává obyčejný odkaz s atributem `download` a `rel="external"` (router Leptosu ho pak nezachytí): v přehledu „PDF“, ve formuláři existující faktury „Stáhnout PDF“ (stáhne uloženou verzi).
  - Při chybě serveru prohlížeč stahování zruší a stránka zůstane, uživatel uvidí jen hlášku prohlížeče o nepovedeném stažení. Kdyby bylo potřeba české vysvětlení, šlo by stahovat přes `fetch` a `Blob` (web-sys je v seznamu crates).
- Generování (`server/src/pdf.rs`):
  - Šablona `server/templates/invoice.typ`, vkládá se do binárky přes `include_str!`.
  - `typst-as-lib` vrací jen vysázený dokument, PDF z něj dělá `typst-pdf`.
  - Data se připraví v Rustu včetně českého formátování (`shared::format`) a šabloně se předají jako soubor `data.json`, QR kód jako `qr.svg` (statický resolver typst-as-lib). Šablona nic nepočítá a uživatelský text se nikdy nevyhodnotí jako značkování Typstu.
  - Sázení běží v `spawn_blocking`. Varování Typstu (např. chybějící znak v písmu) se logují, testy hlídají, že žádná nejsou.
  - Písmo Fira Sans (Regular, SemiBold, Bold, licence OFL) je v `server/assets/fonts` a vkládá se přes `include_bytes!`. Má tabulkové číslice, šablona je zapíná (`number-width: "tabular"`).
- Obsah faktury: dodavatel (včetně IČO, DIČ, údaje o zápisu), odběratel, číslo faktury, variabilní symbol, data, číslo účtu a IBAN, položky, rekapitulace DPH (u plátce), celkem k úhradě, QR kód.
  - Nadpis podle snímku dodavatele: plátce „Faktura – daňový doklad“, neplátce „Faktura“ a pod dodavatelem „Nejsem plátce DPH.“.
  - Cena za MJ se zobrazuje bez zaokrouhlení (`format::price`, např. `0,3333`), základy a součty na haléře.
  - Číslo stránky v patičce jen u vícestránkové faktury.
- QR Platba (SPAYD, `server/src/qr_payment.rs`), čitelná českými bankovními aplikacemi:
  `SPD*1.0*ACC:<IBAN>*AM:<částka>*CC:CZK*X-VS:<VS>*MSG:<zpráva>`
  - částka s tečkou a dvěma desetinnými místy,
  - zpráva „Faktura rr-xxx“, bez znaku `*`, nejvýše 60 znaků,
  - QR kód přes `qrcode2` jako SVG vložené do šablony, úroveň opravy chyb M, s klidovou zónou.
  - Když částka není kladná nebo přesahuje 9 999 999,99 (pole `AM` má nejvýše 10 znaků), nebo když nejde přečíst číslo účtu ve snímku, faktura vznikne bez QR kódu.
- Název souboru `jmenoprijmeni-rr-xxx.pdf`: jméno ze snímku dodavatele, bez diakritiky, bez mezer a dalších znaků mimo `a–z0–9`, malými písmeny (např. `jannovak-26-001.pdf`). Odstranění diakritiky vlastní tabulkou (čeština, slovenština a nejběžnější znaky sousedních jazyků). Když ze jména nic nezbude, použije se `faktura-rr-xxx.pdf`.

## 6. Doladění

- Vzhled stránek a PDF.
- Otestovat QR kód v několika bankovních aplikacích.
  - [x] Fio banka (23. 10. 2026, faktura plátce 26-015: účet, částka i VS se načetly správně)
  - [ ] další banky
- Kontrola faktury pro plátce i neplátce DPH.

## Crates

```toml
anyhow = "1.0.104"
time = { version = "0.3.55", default-features = false, features = ["formatting", "parsing", "macros", "serde", "wasm-bindgen"] }
serde = { version = "1.0.229", default-features = false, features = ["derive", "std"] }
serde_json = "1.0.151"
rust_decimal = { version = "1.43.0", default-features = false, features = ["std", "serde-with-str"] }
tokio = { version = "1.53.2", default-features = false, features = ["rt-multi-thread", "net", "macros", "time", "sync"] }
tracing = "0.1.44"
tracing-subscriber = { version = "0.3.23", features = ["json"] }
tracing-appender = "0.2.5"
axum = { version = "0.8.9", default-features = false, features = ["http1", "json", "tokio", "query", "tracing"] }
tower-http = { version = "0.7.1", features = ["fs", "trace"] }
reqwest = { version = "0.13.5", default-features = false, features = ["rustls", "json", "form"] }
sqlx = { version = "0.9.0", default-features = false, features = ["runtime-tokio", "sqlite", "macros", "migrate", "time", "rust_decimal"] }
typst-as-lib = "0.17.0"
typst-pdf = "0.15.1"
qrcode2 = { version = "0.18.0", default-features = false, features = ["std", "svg"] }
tower = { version = "0.5.3", default-features = false, features = ["util"] } # jen testy serveru
console_error_panic_hook = "0.1.7"
leptos = { version = "0.8.20", default-features = false, features = ["csr"] }
leptos_router = "0.8.17"
web-sys = { version = "0.3.103", default-features = true, features = ["HtmlOptionsCollection", "HtmlSelectElement", "BlobPropertyBag"] }
gloo-net = { version = "0.7.0", default-features = false, features = ["http", "json"] }
gloo-timers = { version = "0.4.0", default-features = false, features = ["futures"] }
```

Verze jsou v `[workspace.dependencies]` v kořenovém `Cargo.toml`. Jednotlivé crates je přebírají, až je skutečně používají.
