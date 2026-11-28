# Instrukce pro Clauda

Pravidla projektu jsou v `AGENTS.md` (vložený níže) a mají přednost. Tento soubor k nim přidává postup práce a záludnosti, na které už se narazilo.

@AGENTS.md

## Na začátku práce

- Přečti `PLAN.md`: aspoň stav a celou část, na které se pracuje. Rozhodnutí zapsaná v plánu platí.
- Projdi kód, na který navazuješ, a drž zavedené vzory místo vymýšlení nových:
  - `shared`: `model`, `validation` (`Field`, `FieldErrorKind`), `invoice` (validace a převod formuláře), `format` (české zobrazení), `series`, `calc`, `number`,
  - `backend`: `error` (`AppError`, `Conflict`), `test_util` a moduly jednotlivých částí,
  - `app`: `services` (`Services::spawn`, `Pending`), `messages` (české texty), `form_state` (neuložené změny a chyby formulářů), `widgets` (pole, sekce, tabulky, dialogy, `Deletion`), `calendar`, `pdf` (`Desktop`), `pages`, `tests`.
- Když narazíš na rozhodnutí, které `PLAN.md` neřeší (pravidla validace, chování UI, nová závislost), zeptej se uživatele dřív, než začneš psát. Odpověď pak zapiš do `PLAN.md`.
- Nové crates jen po dohodě, i když už jsou v `Cargo.lock` nepřímo (např. `typst`).

## Odevzdání

- Kontroly z `AGENTS.md`, testy UI a kontrola vzhledu podle snímků (i chybové stavy).
- Hotovou část odškrtni v `PLAN.md` a zapiš rozhodnutí, která jsi udělal, k části, které se týkají (`PLAN.md` popisuje současný stav, ne historii).
- Commit česky, u fáze `Fáze N: Název` a odrážky s tím, co přibylo. Push na `main`, předtím `git fetch origin main`.
- V závěrečné zprávě uživateli: co přibylo, která rozhodnutí jsi udělal sám, jak jsi to ověřil, co zbývá.

## Známé záludnosti

- sqlx 0.9 odmítá SQL skládané za běhu (`format!`), dotaz musí být statický řetězec.
- typst-as-lib nereexportuje typy Typstu. Data jdou do šablony jako soubor `data.json` přes statický resolver a typ dokumentu se odvodí z volání `typst_pdf::pdf`. Šabloně se předávají hotové texty (formátování v `shared::format`), uživatelský text se tak nikdy nevyhodnotí jako značkování Typstu.
- Varování Typstu (např. neznámé písmo) kompilaci nezastaví. Testy v `backend/src/pdf.rs` hlídají, že žádná nejsou. Na znak, který písmo nemá, Typst nevaruje vůbec, to hlídá `backend::fonts::has_char` (`Rendered::missing_chars`).
- Testy UI (`egui_kittest`) spadnou na znaku, který žádné písmo nemá (např. „✕“): kittest nastavuje `MissingGlyphPolicy::Panic`. Skutečná aplikace místo znaku ukáže čtvereček. V textech rozhraní proto používej znaky z Fira Sans (např. „ד).
- `Response::labelled_by` smaže widgetu vlastní popisek ve stromu přístupnosti. Tlačítko kalendáře a rozbalovací seznam proto hodnotu (vybraný text) dostávají přes `set_value` (`widgets::date_field`, `widgets::combo_field`), testy ji čtou přes `value()`.
- Dotazy `get_by_…` a `query_by_…` v kittestu spadnou, když najdou víc prvků. `TestApp::has_text` hledá „aspoň jeden“, u tlačítek, která jsou na stránce víckrát (navigace i záhlaví, „Smazat“ v řádku i v dialogu), použij `get_all_by_role_and_label` nebo `click_first_button`.
- Nové widgety si v prvním snímku vyžádají překreslení, po přechodu na jinou stránku je proto potřeba víc kroků. `TestApp` má `with_max_steps(20)`.
- Zarovnání doprava (`Layout::right_to_left`) uvnitř `Grid` zabere celou šířku a rozbije tabulku. Pro částky používej `widgets::right_cell` s pevnou šířkou.
- Dva modální dialogy se stejným id (`egui::Modal`) egui ohlásí jako kolizi id a kittest na znaku varování („🔥“) spadne. Každý `widgets::confirm_dialog` proto dostává vlastní id. Ovládat jde jen horní dialog, v testu se odpovídá nejdřív na něj.
- `Id::new` je v egui 0.37 zastaralé, deterministické id z hodnoty dělá `Id::unique(hodnota)`.
- Ukládání, které trvá (např. stav „Ukládám…“ v testu), jde vyvolat zámkem databáze z jiného spojení: `BEGIN IMMEDIATE` na spojení z poolu, po kontrole `COMMIT`. Spojení se musí pustit uvnitř runtime (`block_on`), jinak sqlx spadne.
- Posun místního času (`UtcOffset::current_local_offset`) jde na Unixu zjistit jen v jednovláknovém programu, proto se zjišťuje hned na začátku `main`.

## Ověření PDF

- `pdftoppm -r 110 -png faktura.pdf nahled` a prohlédnout obrázek.
- `pdftotext -layout faktura.pdf -`: text musí jít vytáhnout včetně diakritiky.
- `pdffonts faktura.pdf`: Fira Sans musí být vložená ve všech použitých řezech.
- QR kód dekódovat z obrázku ve 300 dpi přes OpenCV (`cv2.QRCodeDetector().detectAndDecode`) a porovnat s očekávaným řetězcem SPAYD.
- `qpdf --check faktura.pdf`. Hlášku `pdfinfo` „Suspects object is wrong type“ ignoruj, `/Suspects false` je platná hodnota.
- PDF uložené aplikací v testech je v dočasné složce (`app/src/tests.rs`, `temp_dir`).

## Cloudové prostředí

- Síť jde přes allowlist. Registr crates funguje, npm a cizí repozitáře na GitHubu byly zablokované. Soubory zvenku (písma apod.) ať dodá uživatel.
- Xvfb, Mesa (llvmpipe) a ImageMagick (`import`) jsou nainstalované, snímky aplikace tedy jdou udělat.
- Sestavení s eframe a typst je velké, `target/debug` snadno přeroste desítky GB. Při nedostatku místa smaž `target/debug/incremental`, případně `cargo clean`.
- Testovací skripty, databáze a logy z ručního spuštění a stažené soubory patří do dočasné složky, ne do repozitáře.
