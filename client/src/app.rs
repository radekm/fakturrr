//! Kořenová komponenta: hlavička s navigací, routy a patička se stavem serveru.

use leptos::prelude::*;
use leptos_router::{
    components::{A, Route, Router, Routes},
    path,
};

use crate::{api, pages};

#[component]
pub fn App() -> impl IntoView {
    view! {
        <Router>
            <header>
                <span class="logo">"Fakturrr!"</span>
                <nav>
                    <A href="/">"Faktury"</A>
                    <A href="/faktury/nova">"Nová faktura"</A>
                    <A href="/odberatele">"Odběratelé"</A>
                    <A href="/ciselne-rady">"Číselné řady"</A>
                    <A href="/moje-udaje">"Moje údaje"</A>
                </nav>
            </header>
            <main>
                <Routes fallback=|| view! { <h1>"Stránka nenalezena"</h1> }>
                    <Route path=path!("/") view=pages::InvoiceList />
                    <Route path=path!("/faktury/nova") view=pages::InvoiceEdit />
                    <Route path=path!("/faktury/:id") view=pages::InvoiceEdit />
                    <Route path=path!("/odberatele") view=pages::Customers />
                    <Route path=path!("/odberatele/novy") view=pages::CustomerEdit />
                    <Route path=path!("/odberatele/:id") view=pages::CustomerEdit />
                    <Route path=path!("/ciselne-rady") view=pages::NumberSeriesPage />
                    <Route path=path!("/moje-udaje") view=pages::SupplierSettings />
                </Routes>
            </main>
            <footer>
                <ServerStatus />
            </footer>
        </Router>
    }
}

/// Ukazuje, zda je server dostupný. Slouží i jako ověření propojení klienta se serverem.
#[component]
fn ServerStatus() -> impl IntoView {
    let health = LocalResource::new(api::health);

    view! {
        <Suspense fallback=|| view! { "Připojuji se k serveru…" }>
            {move || {
                health
                    .get()
                    .map(|result| match result {
                        Ok(health) => format!("Server běží, verze {}", health.version),
                        Err(err) => err.to_string(),
                    })
            }}
        </Suspense>
    }
}
