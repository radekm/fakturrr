# Fakturrr! – plán

Desktopová aplikace pro vystavování faktur (egui). Jeden uživatel, bez přihlašování.

Soubor popisuje, jak se aplikace má chovat (pravidla platí, dokud je uživatel nezmění), a co ještě zbývá udělat. Hotová práce se odškrtává v části Stav, nová rozhodnutí se zapisují k příslušné části.

## Stav

- [x] Kostra workspace, logování, databáze a migrace
- [x] Moje údaje
- [x] Odběratelé a import z ARES
- [x] Číselné řady
- [x] Faktury a přehled faktur
- [x] Export do PDF s QR platbou
- [x] Desktopová aplikace v egui (nahradila webovou verzi, viz Historie)
- [x] Opravy po review a zjednodušení (28. 11. 2026)
- [x] Opravy po druhém review (28. 11. 2026)
- [ ] Doladění a ověření (viz Zbývá)

## Zbývá

- Otestovat QR kód v dalších bankovních aplikacích (Fio banka ověřena 23. 10. 2026: účet, částka i VS se načetly správně).
- Kontrola faktury pro plátce i neplátce DPH.
- Ověřit na počítači uživatele: dialog pro uložení PDF na Windows a Linuxu, dotaz na neuložené změny při zavření okna, PDF staré faktury z databáze webové verze, release na Windows bez okna konzole.

## Architektura

- Cargo workspace se třemi crates:
  - `shared` – datové typy, validace, výpočet součtů a DPH, české formátování, číslo faktury a VS. Bez databáze a bez UI.
  - `backend` – SQLite přes sqlx, operace nad daty (Moje údaje, odběratelé, číselné řady, faktury), PDF (Typst), QR Platba, ARES, logování. Bez UI. Název `core` nejde, koliduje se standardní knihovnou.
  - `app` – desktopová aplikace v egui (eframe), spustitelný soubor `fakturrr`.
- Funkce v `backend` ověří vstup, provedou operaci (případně v transakci) a vrací `AppError`: `NotFound`, `Validation` (chyby polí), `Conflict` (druh rozporu), `AresNotFound`, `AresUnavailable`, `Internal`. Hlášky jsou anglicky pro log, aplikace má ke každému druhu vlastní český text (`app::messages`).
- Operace nad daty běží na runtime tokio mimo vlákno UI (`Services::spawn`, `Pending::poll`), okno nezamrzá. Chybu úlohy zaloguje `spawn`, jednou. Výjimkou je modální systémový dialog pro uložení PDF.
- Částky, množství a sazby: `rust_decimal`, nikdy `f64`.
- Nové crates jen po dohodě s uživatelem, verze v `[workspace.dependencies]` v kořenovém `Cargo.toml`.

## Databáze a logy

- Aplikace nemá konfigurační soubor. Databáze `fakturrr.sqlite` a logy (`logs/`) jsou v pracovním adresáři, i když se aplikace spustí jinak než z terminálu (rozhodnutí uživatele).
- Režim WAL. Při zavření aplikace se databáze řádně zavře (`pool.close()` v `main`), soubory `-wal` a `-shm` se tím zapíšou do hlavního souboru a zmizí. Záloha je pak kopie samotného `fakturrr.sqlite` (README).
- Když se aplikaci nepodaří spustit, okno ukáže jen českou hlášku podle toho, co selhalo (databáze, nebo příprava spojení s ARES), detail je v logu.
- Release na Windows je okenní aplikace (`windows_subsystem = "windows"`), bez okna konzole. Log na konzoli tam nikam nejde, zůstává soubor v `logs/`. Ladicí sestavení konzoli má.
- Logování přes `tracing`, strukturovaná pole. Konzole čitelně, soubor JSON v `logs/`, denní rotace, nejvýše 20 souborů, úroveň INFO. Panic hook loguje panic včetně místa vzniku. Chyby operací se logují jednou (`AppError::log`).

## Datový model

Schéma je v `backend/migrations`, mění se jen novou migrací.

- `supplier` – jediný řádek (id = 1) s údaji dodavatele.
- `customers` – odběratelé.
- `number_series` – číselné řady: rok (unikátní), „začít od“.
- `invoices` – faktura: odkaz na řadu, pořadové číslo (unikátní dvojice řada + pořadí), odkaz na odběratele, data, měna, snímek údajů dodavatele a odběratele.
- `invoice_items` – položky s pořadím, mažou se kaskádou s fakturou.
- Desetinná čísla a data (`RRRR-MM-DD`) se ukládají jako text.
- Všechny zapisující transakce začínají `BEGIN IMMEDIATE` (`db::BEGIN_WRITE`), aby si zámek vzaly hned (dvě souběžná vytvoření faktury nedostanou stejné číslo). Moje údaje a odběratelé zapisují jedním příkazem bez transakce.

## Moje údaje

Pole: jméno, ulice, město, PSČ, IČO, DIČ, plátce DPH (ano/ne), číslo bankovního účtu, údaj o zápisu v rejstříku (výchozí text „Fyzická osoba zapsaná v živnostenském rejstříku“, jde upravit).

- Vyčištění vstupu (`Supplier::normalized`): oříznou se mezery, z IČO a DIČ se odstraní mezery uvnitř, DIČ velkými písmeny, prázdné DIČ je `None`, platné číslo účtu v kanonickém tvaru bez úvodních nul (`19-2000145399/0800`).
- Validace (`Supplier::validate`):
  - povinná pole nesmí být prázdná,
  - IČO: 8 číslic, kontrolní součet modulo 11,
  - DIČ: u plátce DPH povinné. Vyplněné DIČ (i u neplátce) musí mít tvar `CZ` + 8 až 10 číslic, kontrolní součet se neověřuje,
  - číslo účtu `předčíslí-číslo/kód banky`: předčíslí (nepovinné) nejvýše 6 číslic, číslo 2–10 číslic, kód banky 4 číslice, kontrolní součet modulo 11 pro předčíslí i číslo.
- IBAN se počítá z čísla účtu: `CZkk` + kód banky + předčíslí (6 číslic) + číslo (10 číslic), kontrolní číslice ISO 7064 (mod 97). Vlastní kód.
- Formulář: chyby polí až po prvním pokusu o uložení, pak se přepočítávají při psaní. Pod číslem účtu průběžně IBAN. Po uložení vyčištěné hodnoty. Popisek „(nepovinné)“ u DIČ jen u neplátce.
- Dokud údaje nejsou vyplněné (nebo neprojdou kontrolou, např. plátce bez DIČ uložený před zavedením kontroly), nejde vystavit fakturu: formulář nové faktury ukáže upozornění s odkazem, `backend` vrací `Conflict::SupplierMissing` / `SupplierIncomplete`.

## Odběratelé a ARES

Pole: název, ulice, město, PSČ, IČO (nepovinné), DIČ (nepovinné).

- Seznam (podle názvu, `COLLATE NOCASE`), přidání, úprava, smazání s potvrzením. Název i „Upravit“ otevře formulář.
- Vyčištění a validace jako u dodavatele: název a adresa povinné. IČO je nepovinné (zahraniční odběratel, soukromá osoba), vyplněné musí projít kontrolou modulo 11. Tvar DIČ se nekontroluje (zahraniční odběratelé). Duplicitní IČO se nehlídá.
- Chybějící IČO je v modelu `None`, v databázi prázdný text: sloupce `customers.ico` a `invoices.customer_ico` jsou z první migrace `NOT NULL` a přestavba tabulky faktur kvůli tomu nestojí za riziko (`customers::ico_to_db`, `ico_from_db`). Na faktuře se řádek IČO odběratele vynechá, ve výběru odběratele se místo IČO ukáže DIČ.
- Smazání odběratele neovlivní jeho faktury (snímek údajů, odkaz se nastaví na NULL).
- „Načíst z ARES“ vedle IČO přepíše název, adresu a DIČ. Uživatel je může před uložením upravit. IČO se nejdřív ověří v aplikaci (pro ARES je povinné). Během dotazu do ARES (až 10 s) a během ukládání jsou pole i „Uložit“ zamčená, aby výsledek nepřepsal, co uživatel mezitím napsal.
- ARES (`backend/src/ares.rs`): `GET https://ares.gov.cz/ekonomicke-subjekty-v-be/rest/ekonomicke-subjekty/{ico}`, bez klíče, timeout 10 s.
  - Z odpovědi `obchodniJmeno`, `dic` a `sidlo`. Všechna pole nepovinná, čísla (PSČ, čísla domů) jako číslo i řetězec.
  - Ulice: název ulice (nebo části obce, když obec nemá ulice) + číslo popisné/orientační s písmenem („Jankovcova 1522/53“), číslo evidenční jako „č. ev. 5“.
  - Město: název obce, v Praze obvod („Praha 7“). PSČ ve tvaru „170 00“.
  - Adresa bez rozpadu na části (např. zahraniční): celý text do ulice, město doplní uživatel.
  - Nenalezeno → `AresNotFound`, nedostupný nebo nečekaná odpověď → `AresUnavailable` (detail jen v logu).

## Číselné řady

Faktury se číslují v řadách, každá patří k jednomu roku a uživatel ji zakládá ručně. V lednu tak jde vystavit fakturu ještě v řadě minulého roku (za prosinec).

- Pole: rok (2000–2099, aby prefix čísla byl dvoumístný), „začít od“ (1–99 999 999, výchozí 1).
- Pro každý rok nejvýše jedna řada. Rok mimo rozsah a obsazený rok jsou chyby pole.
- Další číslo se neukládá, počítá se: vyšší z hodnot „nejvyšší použité pořadí + 1“ a „začít od“ (`shared::series::next_seq`). „Začít od“ jde změnit kdykoli (snížení nic nerozbije, zvýšení vynechá čísla, hodí se při přechodu z jiného programu).
- Řadu bez faktur jde smazat nebo jí změnit rok, řadu s fakturami ne (`Conflict`, databáze smazání odmítne i sama).
- Stránka: formulář nad tabulkou pro založení i úpravu, náhled dalšího čísla při psaní. Nová řada předvyplní letošní rok podle místního času, a když už existuje, nejbližší volný další. U řady s fakturami je rok zamčený a „Smazat“ neaktivní s vysvětlením.

## Faktury

Pole: číselná řada, odběratel, datum vystavení, DUZP, datum splatnosti, měna, položky (počet, MJ – volný text, popis, cena za MJ, sazba DPH v %).

### Validace (`shared::invoice`)

- Aplikace převádí formulář (`InvoiceInput::from_form`, čísla jako text, data z kalendáře), `backend` znovu ověřuje hotový vstup (`InvoiceInput::normalized` a `validate`). Obě cesty používají stejné kontroly a dávají chyby ve stejném pořadí.
- Faktura musí mít alespoň jednu položku. Popis, MJ, počet a cena za MJ jsou povinné, počet nesmí být nula, cena může být záporná (sleva).
- Počet a cena: nejvýše 4 desetinná místa, v absolutní hodnotě nejvýše 999 999 999.
- Sazba DPH (jen plátce): 0–100, nejvýše 2 desetinná místa, u nové položky 21. Další položka převezme MJ a sazbu z předchozí.
- Čísla s desetinnou čárkou i tečkou, mezery se ignorují. Víc než 28 desetinných míst se zaokrouhlí, „,5“ bez nuly se nepřijme (rozhodnuto nechat).
- Splatnost nesmí být dřív než datum vystavení (chyba pole).
- U neplátce je DUZP skryté a ukládá se prázdné, `backend` sazby a DUZP neplátce zahodí.
- Neexistující řada nebo odběratel je chyba pole (`NotFound`).

### Číslo faktury a VS

- Tvar `rr-xxx`: `rr` = poslední dvojčíslí roku řady, `xxx` = pořadí v řadě (min. 3 číslice). Variabilní symbol `rrxxx`.
- Číslo přiděluje `backend` při vytvoření jako další číslo ve vybrané řadě, v jedné transakci s vložením. Když by přesáhlo 99 999 999, `Conflict::SeriesFull`. Po vytvoření se řada ani číslo nemění.
- U nové faktury se řada předvyplní podle roku data vystavení (jinak nejnovější řada) a mění se s ním, dokud ji uživatel nevybere ručně. Vedle výběru je „Faktura bude mít číslo 26-015.“
- Datum vystavení v dřívějším roce, než je rok řady, ukáže upozornění (u nové i upravované faktury), uložení neblokuje. Pozdější rok je v pořádku.

### Snímek údajů

- K faktuře se ukládá kopie údajů dodavatele (včetně čísla účtu, plátcovství a údaje o zápisu) a odběratele. Pozdější změny v Mých údajích ani u odběratele se na ni neprojeví.
- Snímek dodavatele se pořídí při vytvoření a při úpravě se nemění. Snímek odběratele při vytvoření a při úpravě jen tehdy, když se změní vybraný odběratel.
- Při úpravě `customer_id: None` znamená „beze změny“ (odběratel smazaný z adresáře se ve formuláři ukáže jako „(smazán z adresáře)“).

### Plátce / neplátce DPH

Rozhoduje snímek dodavatele na faktuře.

- Plátce: sazby u položek, DUZP povinné, na faktuře rekapitulace DPH po sazbách.
- Neplátce: bez sazeb a rekapitulace, bez DUZP, na faktuře „Nejsem plátce DPH.“
- Omezení (rozhodnutí uživatele, zatím se neřeší):
  - sazba 0 % u plátce nemá na faktuře důvod (zákon o DPH u osvobozeného plnění vyžaduje odkaz na ustanovení zákona),
  - přenesená daňová povinnost („daň odvede zákazník“) není podporovaná.

### Výpočty (`shared::calc`)

- Základ položky = počet × cena za MJ, zaokrouhleno na haléře (polovina od nuly).
- Pro každou sazbu: součet základů, daň = součet × sazba / 100, zaokrouhleno na haléře.
- Celkem bez DPH = součet základů, celkem s DPH = základy + daně. K úhradě na haléře, bez zaokrouhlení na koruny.
- Stejný výpočet pro živé součty ve formuláři, přehled i PDF.

### Měna

Zatím jen CZK. Měna se ukládá ke každé faktuře, aby šlo později přidat EUR bez změny databáze.

### Mazání

- Smazat jde jen poslední fakturu v řadě, její číslo se uvolní. U ostatních je „Smazat“ v přehledu neaktivní s vysvětlením (`Conflict::NotLastInvoice`). Mazání se potvrzuje.
- Úpravy a mazání vystavených faktur zůstávají bez omezení (rozhodnuto nechat).

### Přehled a formulář

- Přehled: číslo, odběratel, vystaveno, splatnost, celkem s DPH, akce (upravit, PDF, smazat). Nejnovější nahoře (rok řady a pořadí sestupně), filtr podle řady.
- Formulář: řada (jen u nové faktury, u existující se zobrazí číslo a VS), odběratel, data kalendářem, splatnost 14 dní / 30 dní / jiné datum (ukládá se výsledné datum), položky s posunem a odebráním, živé součty a rekapitulace DPH.
- Nová faktura: datum vystavení a DUZP dnes (místní čas), splatnost 14 dní, jedna prázdná položka. DUZP se při změně data vystavení samo nemění.
- Dokud chybí Moje údaje, číselná řada nebo odběratel, místo formuláře jsou upozornění s odkazy.
- Chyby polí položky jsou na jednom řádku pod položkou („Popis: Toto pole je povinné.  Cena za MJ: …“), pole s chybou mají červený rámeček.
- Po uložení se aplikace vrací na přehled (bez hlášky s přiděleným číslem, rozhodnuto nechat).

## Export do PDF a QR Platba

- „PDF“ v přehledu a „Uložit PDF“ ve formuláři existující faktury (uloží uloženou verzi, ne neuložené změny).
- Postup: faktura se vysází na pozadí („Připravuji PDF…“), pak systémový dialog pro uložení (`rfd`, modální) s navrženým názvem, zápis a otevření ve výchozím prohlížeči PDF (`open`). Zrušení dialogu nic nedělá. Chyba zápisu se ukáže česky. Když se PDF nepodaří otevřít, zůstane uložené a aplikace to řekne.
- Chybějící příponu doplní aplikace (`.pdf`, velikost písmen nerozhoduje). Jiná „přípona“ je tečka v názvu, `.pdf` se připojí za celý název („faktura 26.10“ → „faktura 26.10.pdf“, nic se nenahrazuje). Když soubor s doplněnou příponou existuje, aplikace se sama zeptá, zda ho přepsat (systémový dialog se ptal jen na název bez přípony).
- Dialog a otevírání souborů jsou za traitem `pdf::Desktop`, testy používají `FakeDesktop`.
- Sázení (`backend/src/pdf.rs`):
  - šablona `backend/templates/invoice.typ` přes `include_str!`, PDF z vysázeného dokumentu dělá `typst-pdf`, běží v `spawn_blocking`,
  - data se připraví v Rustu včetně českého formátování (`shared::format`) a předají jako `data.json`, QR kód jako `qr.svg`. Šablona nic nepočítá a uživatelský text se nikdy nevyhodnotí jako značkování Typstu,
  - písmo Fira Sans (Regular, SemiBold, Bold, licence OFL) v `backend/assets/fonts`, tabulkové číslice. Stejné písmo používá i UI,
  - varování Typstu se logují, testy hlídají, že žádná nejsou. Na znak, který písmo nemá, Typst nevaruje (vysází prázdný čtvereček), proto se každý znak v `data.json` kontroluje proti tabulce `cmap` všech řezů (`backend::fonts::has_char`, vlastní kód). PDF se uloží, aplikace upozorní, chybějící znaky jdou do logu.
- Obsah: dodavatel (IČO, DIČ, údaj o zápisu), odběratel, číslo, VS, data, číslo účtu a IBAN, položky, rekapitulace DPH (plátce), celkem k úhradě, QR kód.
  - Nadpis: plátce „Faktura – daňový doklad“, neplátce „Faktura“ a pod dodavatelem „Nejsem plátce DPH.“
  - Cena za MJ bez zaokrouhlení (`format::price`, např. `0,3333`), základy a součty na haléře.
  - Číslo stránky v patičce jen u vícestránkové faktury.
- QR Platba (`backend/src/qr_payment.rs`): `SPD*1.0*ACC:<IBAN>*AM:<částka>*CC:CZK*X-VS:<VS>*MSG:<zpráva>`
  - částka s tečkou a dvěma desetinnými místy, zpráva „Faktura rr-xxx“ bez `*`, nejvýše 60 znaků,
  - QR přes `qrcode2` jako SVG, oprava chyb M, s klidovou zónou,
  - bez data splatnosti `DT` (rozhodnutí uživatele),
  - když částka není kladná nebo přesahuje 9 999 999,99, nebo nejde přečíst číslo účtu ve snímku, faktura je bez QR kódu.
- Název souboru `jmenoprijmeni-rr-xxx.pdf`: jméno ze snímku dodavatele bez diakritiky (vlastní tabulka), jen `a–z0–9`, malými písmeny. Když nic nezbude, `faktura-rr-xxx.pdf`.

## Aplikace

- Navigace nahoře: Faktury, Nová faktura, Odběratelé, Číselné řady, Moje údaje. Přechod na stránku ji vždy načte znovu.
- Neuložené změny: při odchodu ze stránky (navigace, „Zpět na…“) i při zavření okna se aplikace zeptá „Máte neuložené změny. Opravdu odejít a změny zahodit?“. Platí pro formulář faktury, odběratele, Moje údaje a otevřený formulář řady. Neuložené = formulář se liší od stavu po načtení nebo posledním uložení (předvyplněná řada u nové faktury se nepočítá). „Zrušit“ ve formuláři řady změny zahodí bez ptaní. Otevření jiného formuláře řady („Upravit“ u jiné řady, „Založit řadu“) se při neuložených změnách zeptá „Rozepsaná řada má neuložené změny. Opravdu je zahodit?“.
- Během ukládání formuláře nejde odejít: navigace a „Zpět na…“ jsou neaktivní, u řad i „Upravit“ a „Založit řadu“. Zavření okna se odloží: po úspěšném uložení se okno zavře samo, po neúspěšném se zeptá na neuložené změny. Jinak by se uložilo i to, co uživatel při odchodu „zahodil“.
- Potvrzovací dialogy (`widgets::confirm_dialog`) mají každý vlastní id: najednou můžou být otevřené dva (přepsání PDF a zavření okna), se stejným id by egui hlásilo kolizi. Ovládat jde jen horní dialog.
- Hlášky, které po úpravě formuláře už nemusí platit („Údaje jsou uložené.“, chyba uložení, chyby polí z uložení a z ARES), zmizí. Společná logika formulářů je v `app::form_state::FormState`.
- Mazání ze seznamů (faktury, odběratelé, řady) se potvrzuje dialogem (Esc nebo kliknutí mimo ho zruší), společně `widgets::Deletion`.
- Data se vybírají kalendářem (`app/src/calendar.rs`), datum na tlačítku česky. Dnešní datum podle místního času: posun proti UTC se zjistí na začátku `main`, dokud program běží v jednom vlákně (proto má `time` funkci `local-offset`).
- Vzhled (`app/src/theme.rs`): světlé barvy, Fira Sans (běžné, polotučné, tučné), výchozí písma egui jako záloha. Obsah má šířku nejvýše 912 bodů a je uprostřed. V nejužším okně (720 bodů) se pravý okraj formuláře faktury a přehledu ořízne (uživateli to nevadí).
- Odkazy (akce v tabulkách, „Zpět na…“, navigace) se při najetí myší podtrhnou a kurzor se změní na ruku (`widgets::link`), pro čtečky obrazovky a testy zůstávají tlačítky. Akce v řádku tabulky mají mezi sebou 20 bodů a vyplní zbytek šířky (`widgets::row_actions`), aby pruh řádku sahal k okraji rámečku. Sloupec „Další číslo“ u řad ukazuje jen číslo.
- Přístupnost a testy: pole jsou propojená s popiskem. Řada, odběratel a data mají jméno podle popisku a hodnotu vybraný text, pole položek jména „Popis, položka 1“ apod.
- Odebrání položky ukazuje „ד, Fira Sans nemá „✕“ (egui_kittest na chybějící znak spadne).
- Testy UI přes `egui_kittest` jsou součástí `cargo test`, falešný ARES pro testy je `backend::fake_ares` (funkce crate `test-support`). Snímky pro kontrolu vzhledu dělá ignorovaný test `screenshots` (viz `AGENTS.md`).
- CI: fmt a clippy na Linuxu, testy (včetně UI bez okna a sestavení spustitelného souboru) na Linuxu, Windows a macOS. Release sestavení v CI není, vedle ladicího se na runner nevejde. Závislosti se v profilu `dev` sestavují bez ladicích informací.

## Historie

- Fáze 0–6 (do 11/2026): webová aplikace (Axum + Leptos, JSON API pod `/api`). Pravidla validace, číslování, snímků a PDF z ní platí beze změny.
- Fáze 7 (11/2026): přechod na desktopovou aplikaci v egui po krocích (`backend` místo serveru, stránky v `app`), pak odstranění serveru, webového klienta a jejich závislostí. Uživatel ověřil na macOS 28. 11. 2026: ARES, dialog pro uložení a otevření PDF, kalendář, potvrzovací dialogy, databáze z webové verze.
- Fáze 8 (28. 11. 2026): opravy po review (zavření databáze, DIČ, `BEGIN IMMEDIATE`, neuložené změny, přepsání PDF, upozornění na rok řady při úpravě, mizející hlášky, chyby položek, chybějící znaky v PDF) a zjednodušení (bez serde v `shared`, data formuláře jako `Date`, `FormState`, `Deletion`, `widgets::table`, jeden falešný ARES, tento soubor bez popisu webového API).
- Fáze 9 (28. 11. 2026): opravy po druhém review (přípona PDF s tečkou v názvu, zamčený formulář odběratele během ARES, dotaz při přepnutí formuláře řady, vlastní id dialogů, blokování odchodu během ukládání, nepovinné IČO odběratele, release na Windows bez konzole, hláška při selhání ARES klienta, test souběžného vytvoření faktur, vzhled tabulek).
