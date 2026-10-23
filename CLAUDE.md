# Instrukce pro Clauda

Pravidla projektu jsou v `AGENTS.md` (vložený níže) a mají přednost. Tento soubor k nim přidává postup práce a záludnosti, na které už se narazilo.

@AGENTS.md

## Na začátku práce

- Přečti `PLAN.md`: aspoň stav a celou fázi, na které se pracuje. Rozhodnutí zapsaná v plánu platí.
- Projdi kód, na který navazuješ, a drž zavedené vzory místo vymýšlení nových:
  - `shared`: `model`, `validation` (`Field`, `FieldErrorKind`), `invoice` (validace a převod formuláře), `format` (české zobrazení), `series`, `calc`, `number`,
  - `server`: `error` (`AppError`), `routes`, `test_util`, a moduly jednotlivých částí,
  - `client`: `api` (`ApiError` s českými hláškami), `form`, `pages`.
- Když narazíš na rozhodnutí, které `PLAN.md` neřeší (pravidla validace, chování UI, nová závislost), zeptej se uživatele dřív, než začneš psát. Odpověď pak zapiš do `PLAN.md`.
- Nové crates jen po dohodě, i když už jsou v `Cargo.lock` nepřímo (např. `typst`).

## Odevzdání

- Kontroly z `AGENTS.md`, sestavení přes Trunk a ověření v prohlížeči včetně chybových cest.
- Hotovou část odškrtni v `PLAN.md` a zapiš do něj rozhodnutí, která jsi udělal.
- Commit česky, u fáze `Fáze N: Název` a odrážky s tím, co přibylo. Push na `main`, předtím `git fetch origin main`.
- V závěrečné zprávě uživateli: co přibylo, která rozhodnutí jsi udělal sám, jak jsi to ověřil, co zbývá.

## Známé záludnosti

- sqlx 0.9 odmítá SQL skládané za běhu (`format!`), dotaz musí být statický řetězec.
- typst-as-lib nereexportuje typy Typstu. Data jdou do šablony jako soubor `data.json` přes statický resolver a typ dokumentu se odvodí z volání `typst_pdf::pdf`. Šabloně se předávají hotové texty (formátování v `shared::format`), uživatelský text se tak nikdy nevyhodnotí jako značkování Typstu.
- Varování Typstu (např. neznámé písmo) kompilaci nezastaví. Testy v `server/src/pdf.rs` hlídají, že žádná nejsou.
- Odkazy z klienta na `/api/...` (např. PDF) potřebují `rel="external"` a `download`, jinak je zachytí router Leptosu.
- V Playwright `page.route` nezachytí stahování souborů. Chybu při stahování je potřeba vyvolat na skutečném serveru (např. smazat fakturu přes API a kliknout na její odkaz).
- Headless Chromium má anglické locale, `<input type="date">` proto ukazuje `mm/dd/yyyy`. Není to chyba aplikace.
- CSS pravidlo `.field input { width: 100% }` platí i pro přepínače a zaškrtávací pole, ty potřebují `width: auto`.

## Ověření PDF

- `pdftoppm -r 110 -png faktura.pdf nahled` a prohlédnout obrázek.
- `pdftotext -layout faktura.pdf -`: text musí jít vytáhnout včetně diakritiky.
- `pdffonts faktura.pdf`: Fira Sans musí být vložená ve všech použitých řezech.
- QR kód dekódovat z obrázku ve 300 dpi přes OpenCV (`cv2.QRCodeDetector().detectAndDecode`) a porovnat s očekávaným řetězcem SPAYD.
- `qpdf --check faktura.pdf`. Hlášku `pdfinfo` „Suspects object is wrong type“ ignoruj, `/Suspects false` je platná hodnota.

## Cloudové prostředí

- Síť jde přes allowlist. Registr crates funguje, npm a cizí repozitáře na GitHubu byly zablokované. Soubory zvenku (písma apod.) ať dodá uživatel.
- Trunk, cíl `wasm32-unknown-unknown` a Chromium pro Playwright nemusí být nainstalované. Instalaci Trunku (desítky minut) spusť hned na začátku na pozadí.
- Testovací skripty, server s vlastním `Config.json` a stažené soubory patří do dočasné složky, ne do repozitáře.
