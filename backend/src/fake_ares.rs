//! Falešný ARES pro testy `backend` i aplikace (funkce crate `test-support`).
//! Běží na náhodném portu ve vlastním vlákně, takže ho jde spustit
//! z asynchronního testu i z testu aplikace bez runtime.
//!
//! - 27082440 (Alza): údaje firmy,
//! - 00006947: chyba serveru ARES,
//! - 00000051: nečitelná odpověď,
//! - jiné IČO: subjekt nenalezen.

use axum::{
    Router,
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};

/// Zkrácená skutečná odpověď ARES pro Alzu (27082440).
pub const ALZA: &str = r#"{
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

async fn subject(Path(ico): Path<String>) -> Response {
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

/// Spustí falešný ARES a vrátí adresu jeho REST API (pro `AresClient::new`).
pub fn spawn() -> String {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("fake ARES runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("fake ARES port");
            sender
                .send(listener.local_addr().expect("fake ARES address"))
                .expect("fake ARES address receiver");
            let app = Router::new().route("/rest/ekonomicke-subjekty/{ico}", get(subject));
            axum::serve(listener, app).await.expect("fake ARES server");
        });
    });
    let address = receiver.recv().expect("fake ARES did not start");
    format!("http://{address}/rest")
}
