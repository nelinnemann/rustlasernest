//! Launch the LaserNest desktop GUI through the library entry point.
//!
//! This example is the smoke-test harness for the real GUI (the lead wires `src/main.rs` to
//! `lasernest::cli` / `lasernest::app` separately). It runs the same `app::run()` the release
//! binary will use, so release-exe smoke tests and CUA checks exercise the production window.
//!
//! Interactive use:
//! ```text
//! cargo run --release --example gui_smoke
//! ```
//!
//! Automated smoke run (see the `Automation / smoke hook` section of `src/app.rs`):
//! ```powershell
//! $env:LASERNEST_AUTORUN = '1'
//! $env:LASERNEST_AUTORUN_SOURCE = 'C:\...\research\iced-probe\gui-smoke\source'
//! # optional: show the first sheet page instead of Summary.png (1-based; page 1 = Summary)
//! $env:LASERNEST_AUTORUN_PAGE = '2'
//! # optional: show the scrollable text report instead of the page image
//! $env:LASERNEST_AUTORUN_VIEW = 'report'
//! cargo run --release --example gui_smoke
//! ```
//!
//! In autorun mode the app prints `[lasernest-autorun] starting/…finished/…failed …` lines to
//! stderr; with no `LASERNEST_AUTORUN` variable the hooks are inert and the window opens with an
//! empty form, exactly like the production GUI.

fn main() -> iced::Result {
    lasernest::app::run()
}
