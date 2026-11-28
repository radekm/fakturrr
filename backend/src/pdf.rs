//! Export faktury do PDF: šablona v Typstu (`backend/templates/invoice.typ`)
//! a QR Platba.
//!
//! Data pro šablonu se připraví tady včetně českého formátování (`shared::format`)
//! a předají se jako soubor `data.json`, QR kód jako `qr.svg`. Šablona tak
//! dostane jen hotové texty a uživatelský text se nikdy nevyhodnotí jako
//! značkování Typstu.

use std::time::Instant;

use anyhow::{Context, anyhow};
use serde::Serialize;
use shared::{BankAccount, CustomerData, Invoice, Supplier, bank::format_iban, calc, format};
use typst_as_lib::TypstEngine;

use sqlx::SqlitePool;

use crate::{
    error::AppResult,
    fonts, invoices,
    qr_payment::{self, Payment},
};

const TEMPLATE: &str = include_str!("../templates/invoice.typ");

const FONTS: [&[u8]; 3] = [fonts::REGULAR, fonts::SEMIBOLD, fonts::BOLD];

#[derive(Debug, Serialize)]
struct PartyData {
    name: String,
    /// Řádky adresy: ulice, PSČ a město.
    address: Vec<String>,
    ico: Option<String>,
    dic: Option<String>,
}

#[derive(Debug, Serialize)]
struct ItemData {
    description: String,
    quantity: String,
    unit: String,
    unit_price: String,
    /// Jen u plátce DPH.
    vat_rate: Option<String>,
    base: String,
}

#[derive(Debug, Serialize)]
struct VatLineData {
    rate: String,
    base: String,
    vat: String,
    total: String,
}

/// Obsah `data.json` pro šablonu. Všechny hodnoty jsou hotové texty.
#[derive(Debug, Serialize)]
struct PdfData {
    /// Název dokumentu v metadatech PDF.
    title: String,
    heading: &'static str,
    number: String,
    variable_symbol: String,
    vat_payer: bool,
    supplier: PartyData,
    customer: PartyData,
    registry_note: String,
    issue_date: String,
    taxable_date: Option<String>,
    due_date: String,
    bank_account: String,
    iban: Option<String>,
    items: Vec<ItemData>,
    vat_lines: Vec<VatLineData>,
    total_without_vat: String,
    total_vat: String,
    total: String,
    has_qr: bool,
}

fn address(street: &str, postal_code: &str, city: &str) -> Vec<String> {
    let city_line = [postal_code, city]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    [street.to_string(), city_line]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect()
}

fn supplier_party(supplier: &Supplier) -> PartyData {
    PartyData {
        name: supplier.name.clone(),
        address: address(&supplier.street, &supplier.postal_code, &supplier.city),
        ico: Some(supplier.ico.clone()),
        dic: supplier.dic.clone(),
    }
}

fn customer_party(customer: &CustomerData) -> PartyData {
    PartyData {
        name: customer.name.clone(),
        address: address(&customer.street, &customer.postal_code, &customer.city),
        ico: customer.ico.clone(),
        dic: customer.dic.clone(),
    }
}

/// Data pro šablonu a text QR Platby (`None`, když platbu nejde zakódovat).
fn pdf_data(invoice: &Invoice) -> (PdfData, Option<String>) {
    let vat_payer = invoice.supplier.vat_payer;
    let currency = invoice.currency;
    let money = |value| format::money_with_currency(value, currency);
    let totals = calc::totals(&invoice.items, vat_payer);
    let number = invoice.number.to_string();
    let variable_symbol = invoice.number.variable_symbol();

    // Číslo účtu je ve snímku ověřené. Kdyby přesto nešlo přečíst,
    // faktura vznikne bez IBAN a QR kódu.
    let iban = match invoice.supplier.bank_account.parse::<BankAccount>() {
        Ok(account) => Some(account.to_iban()),
        Err(err) => {
            tracing::warn!(
                invoice_id = invoice.id,
                error = %err,
                "Invalid bank account in invoice snapshot, PDF without IBAN and QR code"
            );
            None
        }
    };
    let message = format!("Faktura {number}");
    let spayd = iban.as_deref().and_then(|iban| {
        qr_payment::spayd(&Payment {
            iban,
            amount: totals.total_with_vat,
            currency,
            variable_symbol: &variable_symbol,
            message: &message,
        })
    });

    let data = PdfData {
        title: format!("Faktura {number}"),
        heading: if vat_payer {
            "Faktura – daňový doklad"
        } else {
            "Faktura"
        },
        number,
        variable_symbol,
        vat_payer,
        supplier: supplier_party(&invoice.supplier),
        customer: customer_party(&invoice.customer),
        registry_note: invoice.supplier.registry_note.clone(),
        issue_date: format::date(invoice.issue_date),
        taxable_date: invoice.taxable_date.filter(|_| vat_payer).map(format::date),
        due_date: format::date(invoice.due_date),
        bank_account: invoice.supplier.bank_account.clone(),
        iban: iban.as_deref().map(format_iban),
        items: invoice
            .items
            .iter()
            .map(|item| ItemData {
                description: item.description.clone(),
                quantity: format::decimal(item.quantity),
                unit: item.unit.clone(),
                unit_price: format::price(item.unit_price),
                vat_rate: item
                    .vat_rate
                    .filter(|_| vat_payer)
                    .map(|rate| format!("{} %", format::decimal(rate))),
                base: format::money(calc::item_base(item)),
            })
            .collect(),
        vat_lines: totals
            .vat_lines
            .iter()
            .map(|line| VatLineData {
                rate: format!("{} %", format::decimal(line.rate)),
                base: money(line.base),
                vat: money(line.vat),
                total: money(line.base + line.vat),
            })
            .collect(),
        total_without_vat: money(totals.total_without_vat),
        total_vat: money(totals.total_vat),
        total: money(totals.total_with_vat),
        has_qr: spayd.is_some(),
    };
    (data, spayd)
}

/// Vysázené PDF, varování Typstu a znaky, které písmo nemá.
pub struct Rendered {
    pub pdf: Vec<u8>,
    pub pages: usize,
    pub warnings: Vec<String>,
    /// Znaky z textů faktury, které Fira Sans nemá (v PDF jsou jako prázdný
    /// čtvereček). Typst na ně nevaruje.
    pub missing_chars: Vec<char>,
}

/// Znaky textu, které písmo nemá, každý jednou. Řídicí znaky (konce řádků)
/// se nevykreslují, ty se nekontrolují.
fn missing_chars(text: &str) -> Vec<char> {
    let mut missing: Vec<char> = text
        .chars()
        .filter(|c| !c.is_control() && !fonts::has_char(*c))
        .collect();
    missing.sort_unstable();
    missing.dedup();
    missing
}

/// Vysází fakturu do PDF. Je to výpočetně náročné, [`invoice_pdf`] ho pouští
/// přes `spawn_blocking`.
pub fn render(invoice: &Invoice) -> anyhow::Result<Rendered> {
    let (data, spayd) = pdf_data(invoice);
    let json = serde_json::to_string(&data).context("Failed to serialize PDF data")?;
    // Všechny texty, které se na faktuře vytisknou, jsou v data.json.
    let missing_chars = missing_chars(&json);
    let json = json.into_bytes();

    let mut files: Vec<(&str, Vec<u8>)> = vec![("data.json", json)];
    if let Some(spayd) = &spayd {
        files.push(("qr.svg", qr_payment::qr_svg(spayd)?.into_bytes()));
    }

    let engine = TypstEngine::builder()
        .main_file(TEMPLATE)
        .fonts(FONTS)
        .with_static_file_resolver(files)
        .build();
    let compiled = engine.compile();
    let warnings = compiled
        .warnings
        .iter()
        .map(|warning| warning.message.to_string())
        .collect();
    let document = compiled
        .output
        .map_err(|err| anyhow!("Typst compilation failed: {err:?}"))?;
    let pdf = typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
        .map_err(|err| anyhow!("PDF export failed: {err:?}"))?;

    Ok(Rendered {
        pdf,
        pages: document.pages().len(),
        warnings,
        missing_chars,
    })
}

/// Text bez diakritiky malými písmeny, jen `a–z` a `0–9`.
/// Diakritika se odstraňuje vlastní tabulkou (čeština, slovenština,
/// nejběžnější znaky sousedních jazyků), ostatní znaky se vynechají.
fn ascii_slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let replacement = match c {
            'a'..='z' | '0'..='9' => {
                out.push(c);
                continue;
            }
            'á' | 'ä' | 'à' | 'â' | 'ą' => "a",
            'č' | 'ć' | 'ç' => "c",
            'ď' => "d",
            'é' | 'ě' | 'ë' | 'è' | 'ê' | 'ę' => "e",
            'í' | 'ï' | 'î' => "i",
            'ĺ' | 'ľ' | 'ł' => "l",
            'ň' | 'ń' => "n",
            'ó' | 'ö' | 'ô' | 'ò' | 'ő' => "o",
            'ŕ' | 'ř' => "r",
            'š' | 'ś' => "s",
            'ť' => "t",
            'ú' | 'ů' | 'ü' | 'ù' | 'û' | 'ű' => "u",
            'ý' | 'ÿ' => "y",
            'ž' | 'ź' | 'ż' => "z",
            'ß' => "ss",
            _ => "",
        };
        out.push_str(replacement);
    }
    out
}

/// Název souboru `jmenoprijmeni-rr-xxx.pdf` podle jména ve snímku dodavatele.
/// Když ze jména nic nezbude (např. jen znaky mimo latinku), použije se `faktura`.
pub fn file_name(invoice: &Invoice) -> String {
    let mut name = ascii_slug(&invoice.supplier.name);
    if name.is_empty() {
        name = "faktura".to_string();
    }
    format!("{name}-{}.pdf", invoice.number)
}

/// Hotové PDF faktury s navrhovaným názvem souboru.
pub struct InvoicePdf {
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// Některé znaky písmo nemá, v PDF jsou jako prázdné čtverečky.
    pub missing_chars: bool,
}

/// Načte fakturu a vysází ji do PDF.
pub async fn invoice_pdf(db: &SqlitePool, id: i64) -> AppResult<InvoicePdf> {
    let invoice = invoices::get(db, id).await?;

    let started = Instant::now();
    let file_name = file_name(&invoice);
    let number = invoice.number;
    let rendered = tokio::task::spawn_blocking(move || render(&invoice))
        .await
        .context("PDF rendering task failed")??;
    for warning in &rendered.warnings {
        tracing::warn!(invoice_id = id, %warning, "Typst warning");
    }
    if !rendered.missing_chars.is_empty() {
        let chars: String = rendered.missing_chars.iter().collect();
        tracing::warn!(invoice_id = id, %chars, "Characters missing in invoice font");
    }
    tracing::info!(
        invoice_id = id,
        number = %number,
        pages = rendered.pages,
        bytes = rendered.pdf.len(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "Invoice PDF generated"
    );

    Ok(InvoicePdf {
        file_name,
        bytes: rendered.pdf,
        missing_chars: !rendered.missing_chars.is_empty(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::AppError,
        test_util::{insert_series, test_db},
    };
    use rust_decimal::Decimal;
    use shared::{Currency, DEFAULT_REGISTRY_NOTE, InvoiceInput, InvoiceItem, InvoiceNumber};
    use std::str::FromStr;
    use time::macros::date;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn supplier(vat_payer: bool) -> Supplier {
        Supplier {
            name: "Jan Novák".into(),
            street: "Dlouhá 1".into(),
            city: "Praha".into(),
            postal_code: "110 00".into(),
            ico: "27082440".into(),
            dic: vat_payer.then(|| "CZ8001011234".into()),
            vat_payer,
            bank_account: "19-2000145399/0800".into(),
            registry_note: DEFAULT_REGISTRY_NOTE.into(),
        }
    }

    fn customer() -> CustomerData {
        CustomerData {
            name: "Alza.cz a.s.".into(),
            street: "Jankovcova 1522/53".into(),
            city: "Praha 7".into(),
            postal_code: "170 00".into(),
            ico: Some("27082440".into()),
            dic: Some("CZ27082440".into()),
        }
    }

    fn item(quantity: &str, description: &str, unit_price: &str, vat_rate: &str) -> InvoiceItem {
        InvoiceItem {
            quantity: d(quantity),
            unit: "hod".into(),
            description: description.into(),
            unit_price: d(unit_price),
            vat_rate: Some(d(vat_rate)),
        }
    }

    fn invoice(vat_payer: bool) -> Invoice {
        Invoice {
            id: 1,
            series_id: 1,
            number: InvoiceNumber::new(2026, 15),
            customer_id: Some(1),
            issue_date: date!(2026 - 10 - 23),
            taxable_date: vat_payer.then_some(date!(2026 - 10 - 23)),
            due_date: date!(2026 - 11 - 06),
            currency: Currency::CZK,
            supplier: supplier(vat_payer),
            customer: customer(),
            items: vec![
                item("10", "Programování – úprava eshopu", "1000", "21"),
                item("1", "Kniha", "0.3333", "12"),
                item("1", "Sleva", "-500", "21"),
            ],
        }
    }

    #[test]
    fn payer_data() {
        let (data, spayd) = pdf_data(&invoice(true));
        assert_eq!(data.heading, "Faktura – daňový doklad");
        assert_eq!(data.number, "26-015");
        assert_eq!(data.variable_symbol, "26015");
        assert_eq!(data.taxable_date.as_deref(), Some("23. 10. 2026"));
        assert_eq!(data.due_date, "6. 11. 2026");
        assert_eq!(data.iban.as_deref(), Some("CZ65 0800 0000 1920 0014 5399"));
        assert_eq!(data.supplier.address, ["Dlouhá 1", "110 00 Praha"]);
        assert_eq!(data.supplier.dic.as_deref(), Some("CZ8001011234"));
        assert_eq!(data.items[1].unit_price, "0,3333");
        assert_eq!(data.items[1].base, "0,33");
        assert_eq!(data.items[0].vat_rate.as_deref(), Some("21 %"));
        assert_eq!(data.items[0].base, "10\u{a0}000,00");
        let rates: Vec<_> = data.vat_lines.iter().map(|l| l.rate.as_str()).collect();
        assert_eq!(rates, ["12 %", "21 %"]);
        // 12 %: 0,33 → DPH 0,04; 21 %: 9 500 → DPH 1 995.
        assert_eq!(data.vat_lines[0].total, "0,37\u{a0}Kč");
        assert_eq!(data.vat_lines[1].vat, "1\u{a0}995,00\u{a0}Kč");
        assert_eq!(data.total, "11\u{a0}495,37\u{a0}Kč");
        assert!(data.has_qr);
        assert_eq!(
            spayd.as_deref(),
            Some(
                "SPD*1.0*ACC:CZ6508000000192000145399*AM:11495.37*CC:CZK*X-VS:26015*MSG:Faktura 26-015"
            )
        );
    }

    #[test]
    fn non_payer_data() {
        let (data, _) = pdf_data(&invoice(false));
        assert_eq!(data.heading, "Faktura");
        assert!(!data.vat_payer);
        assert_eq!(data.taxable_date, None);
        assert!(data.vat_lines.is_empty());
        assert!(data.items.iter().all(|item| item.vat_rate.is_none()));
        assert_eq!(data.supplier.dic, None);
        assert_eq!(data.total, "9\u{a0}500,33\u{a0}Kč");
    }

    #[test]
    fn no_qr_for_zero_total_or_invalid_account() {
        let mut free = invoice(true);
        free.items = vec![item("1", "Zdarma", "0", "21")];
        let (data, spayd) = pdf_data(&free);
        assert!(!data.has_qr);
        assert_eq!(spayd, None);

        let mut broken = invoice(true);
        broken.supplier.bank_account = "123456789/0100".into();
        let (data, spayd) = pdf_data(&broken);
        assert_eq!(data.iban, None);
        assert!(!data.has_qr && spayd.is_none());
    }

    #[test]
    fn reports_characters_missing_in_font() {
        let mut invoice = invoice(true);
        invoice.items[0].description = "Čaj 中文 🍵, Ωμέγα, Привет\nřádek".into();
        invoice.customer.name = "Kavárna 🍵".into();
        let rendered = render(&invoice).unwrap();
        assert!(rendered.pdf.starts_with(b"%PDF-"));
        // Typst sám nevaruje, proto vlastní kontrola.
        assert!(rendered.warnings.is_empty());
        assert_eq!(rendered.missing_chars, ['中', '文', '🍵']);
    }

    #[test]
    fn renders_pdf_without_warnings() {
        for vat_payer in [true, false] {
            let rendered = render(&invoice(vat_payer)).unwrap();
            assert!(rendered.pdf.starts_with(b"%PDF-"));
            assert_eq!(rendered.pages, 1);
            assert_eq!(
                rendered.warnings,
                Vec::<String>::new(),
                "vat_payer={vat_payer}"
            );
            assert!(rendered.missing_chars.is_empty(), "vat_payer={vat_payer}");
        }
        // Bez QR kódu a s textem, který vypadá jako značkování Typstu.
        let mut tricky = invoice(true);
        tricky.items = vec![item("1", "#panic(\"x\") *tučně* $x$ [a] \\", "0", "21")];
        tricky.customer.name = "#set page(paper: \"a5\")".into();
        let rendered = render(&tricky).unwrap();
        assert!(rendered.pdf.starts_with(b"%PDF-"));
        assert!(rendered.warnings.is_empty());
    }

    #[test]
    fn customer_without_ico_and_dic() {
        let mut foreign = invoice(true);
        foreign.customer.ico = None;
        let (data, _) = pdf_data(&foreign);
        assert_eq!(data.customer.ico, None);
        assert_eq!(data.supplier.ico.as_deref(), Some("27082440"));
        let rendered = render(&foreign).unwrap();
        assert!(rendered.warnings.is_empty());

        // Soukromá osoba: ani IČO, ani DIČ.
        foreign.customer.dic = None;
        let rendered = render(&foreign).unwrap();
        assert!(rendered.pdf.starts_with(b"%PDF-"));
        assert!(rendered.warnings.is_empty());
    }

    #[test]
    fn renders_long_invoice_on_more_pages() {
        let mut long = invoice(true);
        long.items = (1..=80)
            .map(|i| item("1", &format!("Položka {i}"), "100", "21"))
            .collect();
        let rendered = render(&long).unwrap();
        assert!(rendered.warnings.is_empty());
        assert!(rendered.pages > 1, "pages = {}", rendered.pages);
        assert_eq!(render(&invoice(true)).unwrap().pages, 1);
    }

    #[test]
    fn file_names_are_ascii() {
        assert_eq!(ascii_slug("Jan Novák"), "jannovak");
        assert_eq!(ascii_slug("Žluťoučký Kůň Ďábelský"), "zlutouckykundabelsky");
        assert_eq!(ascii_slug("Řehoř O'Neill-Černý"), "rehoroneillcerny");
        assert_eq!(ascii_slug("Ľubomír Šťastný"), "lubomirstastny");
        assert_eq!(ascii_slug("Jürgen Groß 2"), "jurgengross2");
        assert_eq!(ascii_slug("ĚŠČŘŽÝÁÍÉÚŮŤĎŇ"), "escrzyaieuutdn");
        assert_eq!(file_name(&invoice(true)), "jannovak-26-015.pdf");

        let mut other = invoice(true);
        other.supplier.name = "山田 太郎".into();
        assert_eq!(file_name(&other), "faktura-26-015.pdf");
    }

    #[tokio::test]
    async fn invoice_pdf_loads_and_renders_invoice() {
        let db = test_db().await;
        crate::supplier::save(&db, supplier(true)).await.unwrap();
        let customer_id = crate::customers::create(&db, customer()).await.unwrap().id;
        let series_id = insert_series(&db, 2026).await;
        let input = InvoiceInput {
            series_id: Some(series_id),
            customer_id: Some(customer_id),
            issue_date: date!(2026 - 10 - 23),
            taxable_date: Some(date!(2026 - 10 - 23)),
            due_date: date!(2026 - 11 - 06),
            currency: Currency::CZK,
            items: vec![item("2", "Konzultace", "1500", "21")],
        };
        let created = invoices::create(&db, input).await.unwrap();

        let pdf = invoice_pdf(&db, created.id).await.unwrap();
        assert_eq!(pdf.file_name, "jannovak-26-001.pdf");
        assert!(pdf.bytes.starts_with(b"%PDF-"));
        assert!(!pdf.missing_chars);

        let Err(AppError::NotFound(message)) = invoice_pdf(&db, 42).await else {
            panic!("expected not found");
        };
        assert_eq!(message, "Invoice 42 not found");
    }
}
