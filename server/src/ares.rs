//! Načtení údajů o firmě z ARES (Administrativní registr ekonomických subjektů).
//!
//! REST API: `GET {ARES_URL}/ekonomicke-subjekty/{ico}`, bez klíče.
//! - 200: JSON s `obchodniJmeno`, `dic` (jen plátci DPH) a `sidlo` (adresa po částech),
//! - 404: subjekt neexistuje (`subKod` `VYSTUP_SUBJEKT_NENALEZEN`),
//! - jiné: chyba ARES.
//!
//! Všechna pole odpovědi bereme jako nepovinná a čísla (PSČ, čísla domů)
//! přijímáme jako číslo i jako řetězec, aby drobná změna formátu nic nerozbila.

use std::{fmt, time::Duration};

use anyhow::{Context, anyhow};
use axum::{
    Json,
    extract::{Path, State},
};
use serde::Deserialize;
use shared::{CustomerData, Field, FieldError, FieldErrorKind, ValidationErrors, validate_ico};

use crate::{
    error::{AppError, AppResult},
    routes::AppState,
};

/// Základní adresa REST API ARES.
pub const ARES_URL: &str = "https://ares.gov.cz/ekonomicke-subjekty-v-be/rest";

#[derive(Clone)]
pub struct AresClient {
    http: reqwest::Client,
    base_url: String,
}

#[derive(Debug)]
pub enum AresError {
    /// Subjekt s tímto IČO v ARES není.
    NotFound,
    /// ARES neodpověděl nebo odpověděl nečekaně.
    Unavailable(anyhow::Error),
}

impl AresClient {
    pub fn new(base_url: &str) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent(concat!("Fakturrr/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("Failed to create HTTP client for ARES")?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
        })
    }

    /// Údaje subjektu podle IČO (už ověřeného).
    pub async fn lookup(&self, ico: &str) -> Result<CustomerData, AresError> {
        let url = format!("{}/ekonomicke-subjekty/{ico}", self.base_url);
        let response = self
            .http
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|err| AresError::Unavailable(anyhow!(err).context("ARES request failed")))?;

        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(AresError::NotFound);
        }
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(AresError::Unavailable(anyhow!(
                "ARES returned status {status}: {body}"
            )));
        }

        let subject: EconomicSubject = response
            .json()
            .await
            .map_err(|err| AresError::Unavailable(anyhow!(err).context("Invalid ARES response")))?;
        Ok(subject.into_customer(ico))
    }
}

/// `GET /api/ares/{ico}` – údaje z ARES ve tvaru `CustomerData`, nic neukládá.
pub async fn get_ares(
    State(state): State<AppState>,
    Path(ico): Path<String>,
) -> AppResult<Json<CustomerData>> {
    if let Err(err) = validate_ico(&ico) {
        return Err(AppError::Validation(ValidationErrors(vec![FieldError {
            field: Field::Ico,
            kind: FieldErrorKind::Ico(err),
        }])));
    }

    match state.ares.lookup(&ico).await {
        Ok(data) => {
            tracing::info!(%ico, "ARES lookup succeeded");
            Ok(Json(data))
        }
        Err(AresError::NotFound) => Err(AppError::NotFound(format!(
            "Subject with IČO {ico} not found in ARES"
        ))),
        Err(AresError::Unavailable(err)) => Err(AppError::BadGateway(err)),
    }
}

/// Číslo, které ARES může poslat jako číslo i jako řetězec.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum NumOrStr {
    Num(u64),
    Str(String),
}

impl fmt::Display for NumOrStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NumOrStr::Num(n) => write!(f, "{n}"),
            NumOrStr::Str(s) => f.write_str(s.trim()),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EconomicSubject {
    obchodni_jmeno: Option<String>,
    dic: Option<String>,
    sidlo: Option<Address>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Address {
    nazev_obce: Option<String>,
    nazev_casti_obce: Option<String>,
    nazev_mestskeho_obvodu: Option<String>,
    nazev_ulice: Option<String>,
    cislo_domovni: Option<NumOrStr>,
    /// 1 = číslo popisné, 2 = číslo evidenční.
    typ_cislo_domovni: Option<NumOrStr>,
    cislo_orientacni: Option<NumOrStr>,
    cislo_orientacni_pismeno: Option<String>,
    psc: Option<NumOrStr>,
    psc_txt: Option<String>,
    textova_adresa: Option<String>,
}

impl EconomicSubject {
    fn into_customer(self, ico: &str) -> CustomerData {
        let address = self.sidlo.unwrap_or_default();
        let (street, city, postal_code) = address.parts();
        CustomerData {
            name: self.obchodni_jmeno.unwrap_or_default().trim().to_string(),
            street,
            city,
            postal_code,
            ico: ico.to_string(),
            dic: self
                .dic
                .map(|dic| dic.trim().to_string())
                .filter(|dic| !dic.is_empty()),
        }
    }
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

impl Address {
    /// Ulice s číslem, město a PSČ.
    fn parts(&self) -> (String, String, String) {
        let postal_code = self
            .psc
            .as_ref()
            .map(|psc| format_postal_code(&psc.to_string()))
            .or_else(|| non_empty(&self.psc_txt).map(format_postal_code))
            .unwrap_or_default();

        let Some(municipality) = non_empty(&self.nazev_obce) else {
            // Adresa bez rozpadu na části (např. zahraniční): celý text do ulice,
            // město doplní uživatel.
            let street = non_empty(&self.textova_adresa).unwrap_or_default();
            return (street.to_string(), String::new(), postal_code);
        };

        // V Praze se v adrese uvádí obvod („Praha 7“), jinde název obce.
        let city = match non_empty(&self.nazev_mestskeho_obvodu) {
            Some(district) if municipality == "Praha" => district,
            _ => municipality,
        };

        (
            self.street_line(municipality),
            city.to_string(),
            postal_code,
        )
    }

    /// Např. „Jankovcova 1522/53“, „Lhota 12“ (obec bez ulic) nebo „Lhota č. ev. 5“.
    fn street_line(&self, municipality: &str) -> String {
        let place = non_empty(&self.nazev_ulice)
            .or_else(|| non_empty(&self.nazev_casti_obce))
            .unwrap_or(municipality);

        let mut number = String::new();
        if let Some(house) = &self.cislo_domovni {
            let evidence = self
                .typ_cislo_domovni
                .as_ref()
                .is_some_and(|t| t.to_string() == "2");
            if evidence {
                number.push_str("č. ev. ");
            }
            number.push_str(&house.to_string());
        }
        if let Some(orientation) = &self.cislo_orientacni {
            if !number.is_empty() {
                number.push('/');
            }
            number.push_str(&orientation.to_string());
            if let Some(letter) = non_empty(&self.cislo_orientacni_pismeno) {
                number.push_str(letter);
            }
        }

        if number.is_empty() {
            place.to_string()
        } else {
            format!("{place} {number}")
        }
    }
}

/// České PSČ ve tvaru „170 00“. Jiné tvary nechá beze změny.
fn format_postal_code(psc: &str) -> String {
    let psc = psc.trim();
    if psc.len() == 5 && psc.bytes().all(|b| b.is_ascii_digit()) {
        format!("{} {}", &psc[..3], &psc[3..])
    } else {
        psc.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{call, test_app_with_ares};
    use axum::{Router, http::Method, http::StatusCode, routing::get};
    use shared::{ErrorResponse, IcoError};

    fn parse(json: &str, ico: &str) -> CustomerData {
        serde_json::from_str::<EconomicSubject>(json)
            .unwrap()
            .into_customer(ico)
    }

    /// Zkrácená skutečná odpověď ARES.
    const ALZA: &str = r#"{
        "ico": "27082440",
        "obchodniJmeno": "Alza.cz a.s.",
        "sidlo": {
            "kodStatu": "CZ",
            "nazevStatu": "Česká republika",
            "kodKraje": 19,
            "nazevKraje": "Hlavní město Praha",
            "kodObce": 554782,
            "nazevObce": "Praha",
            "nazevMestskehoObvodu": "Praha 7",
            "nazevMestskeCastiObvodu": "Praha 7",
            "nazevUlice": "Jankovcova",
            "cisloDomovni": 1522,
            "typCisloDomovni": 1,
            "cisloOrientacni": 53,
            "nazevCastiObce": "Holešovice",
            "psc": 17000,
            "textovaAdresa": "Jankovcova 1522/53, Holešovice, 17000 Praha 7"
        },
        "pravniForma": "121",
        "dic": "CZ27082440"
    }"#;

    #[test]
    fn parses_company_in_prague() {
        assert_eq!(
            parse(ALZA, "27082440"),
            CustomerData {
                name: "Alza.cz a.s.".into(),
                street: "Jankovcova 1522/53".into(),
                city: "Praha 7".into(),
                postal_code: "170 00".into(),
                ico: "27082440".into(),
                dic: Some("CZ27082440".into()),
            }
        );
    }

    #[test]
    fn parses_village_without_streets_and_without_dic() {
        let json = r#"{
            "obchodniJmeno": "Jan Novák",
            "sidlo": {
                "nazevObce": "Lhota",
                "nazevCastiObce": "Dolní Lhota",
                "cisloDomovni": "12",
                "psc": "25601"
            }
        }"#;
        let data = parse(json, "00000051");
        assert_eq!(data.street, "Dolní Lhota 12");
        assert_eq!(data.city, "Lhota");
        assert_eq!(data.postal_code, "256 01");
        assert_eq!(data.dic, None);
    }

    #[test]
    fn handles_evidence_number_and_orientation_letter() {
        let json = r#"{
            "obchodniJmeno": "Chata s.r.o.",
            "sidlo": {"nazevObce": "Brno", "nazevMestskehoObvodu": "Brno-střed",
                      "nazevUlice": "Údolní", "cisloDomovni": 5, "typCisloDomovni": 2,
                      "cisloOrientacni": 7, "cisloOrientacniPismeno": "a", "psc": 60200}
        }"#;
        let data = parse(json, "00000051");
        assert_eq!(data.street, "Údolní č. ev. 5/7a");
        // Mimo Prahu se obvod do adresy nepíše.
        assert_eq!(data.city, "Brno");
    }

    #[test]
    fn falls_back_to_text_address() {
        let json = r#"{
            "obchodniJmeno": "Foreign GmbH",
            "dic": "",
            "sidlo": {"kodStatu": "DE", "textovaAdresa": "Hauptstraße 1, 10115 Berlin",
                      "pscTxt": "10115"}
        }"#;
        let data = parse(json, "00000051");
        assert_eq!(data.street, "Hauptstraße 1, 10115 Berlin");
        assert_eq!(data.city, "");
        assert_eq!(data.postal_code, "101 15");
        assert_eq!(data.dic, None);
    }

    #[test]
    fn tolerates_missing_fields() {
        let data = parse("{}", "27082440");
        assert_eq!(
            data,
            CustomerData {
                ico: "27082440".into(),
                ..CustomerData::default()
            }
        );
    }

    /// Falešný ARES na náhodném portu, vrací adresu jeho REST API.
    async fn fake_ares() -> String {
        async fn subject(Path(ico): Path<String>) -> axum::response::Response {
            use axum::response::IntoResponse;
            match ico.as_str() {
                "27082440" => ([("content-type", "application/json")], ALZA).into_response(),
                "00006947" => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"kod":"OBECNA_CHYBA","popis":"Chyba"}"#,
                )
                    .into_response(),
                "00000051" => ([("content-type", "application/json")], "<html>").into_response(),
                _ => (
                    StatusCode::NOT_FOUND,
                    r#"{"kod":"NENALEZENO","subKod":"VYSTUP_SUBJEKT_NENALEZEN"}"#,
                )
                    .into_response(),
            }
        }

        let app = Router::new().route("/rest/ekonomicke-subjekty/{ico}", get(subject));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}/rest")
    }

    #[tokio::test]
    async fn api_returns_data_from_ares() {
        let app = test_app_with_ares(&fake_ares().await).await;
        let (status, body) = call(&app.router, Method::GET, "/api/ares/27082440", None).await;
        assert_eq!(status, StatusCode::OK);
        let data: CustomerData = serde_json::from_slice(&body).unwrap();
        assert_eq!(data, parse(ALZA, "27082440"));
        // Nic se neuložilo.
        assert!(crate::customers::list(&app.db).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn api_reports_ares_errors() {
        let app = test_app_with_ares(&fake_ares().await).await;

        // Nenalezeno.
        let (status, body) = call(&app.router, Method::GET, "/api/ares/00000001", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(error.error, "Subject with IČO 00000001 not found in ARES");

        // Chyba ARES a nečitelná odpověď.
        for ico in ["00006947", "00000051"] {
            let (status, body) =
                call(&app.router, Method::GET, &format!("/api/ares/{ico}"), None).await;
            assert_eq!(status, StatusCode::BAD_GATEWAY, "{ico}");
            let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
            assert_eq!(error.error, "External service unavailable");
        }
    }

    #[tokio::test]
    async fn api_reports_unreachable_ares() {
        // Port 9 (discard) nikdo neposlouchá.
        let app = test_app_with_ares("http://127.0.0.1:9/rest").await;
        let (status, _) = call(&app.router, Method::GET, "/api/ares/27082440", None).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn api_validates_ico_before_calling_ares() {
        let app = test_app_with_ares("http://127.0.0.1:9/rest").await;
        let (status, body) = call(&app.router, Method::GET, "/api/ares/27082441", None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            error.fields,
            [FieldError {
                field: Field::Ico,
                kind: FieldErrorKind::Ico(IcoError::Checksum),
            }]
        );
    }
}
