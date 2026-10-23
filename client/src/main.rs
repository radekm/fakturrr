//! Fakturrr! – klient (Leptos, CSR).

mod api;
mod app;
mod form;
mod pages;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
