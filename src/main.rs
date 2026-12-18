//! DS4Rust : utilise une manette PS5 (DualSense ou DualSense Edge) sous Windows,
//! comme DS4Windows, mais en Rust et en consommant le moins possible.
//!
//! Options de ligne de commande :
//!   --tray   démarre directement dans la zone de notification
//!   --debug  ouvre une console qui affiche le journal en direct

#![windows_subsystem = "windows"]
// Hors Windows, seuls les tests utilisent les modules communs.
#![cfg_attr(not(windows), allow(dead_code, unused_macros, unused_imports))]

#[macro_use]
mod log;

mod config;
mod dsu;
mod dualsense;
mod keys;
mod lights;
mod mapping;
mod paths;
mod profile;

#[cfg(windows)]
mod controller;
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod gui;
#[cfg(windows)]
mod hidhide;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod input_sim;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod util;
#[cfg(windows)]
mod vigem;

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let debug = args.iter().any(|a| a == "--debug");
    let tray_only = args.iter().any(|a| a == "--tray");

    if debug {
        util::alloc_console();
    }
    log::init(debug);
    std::panic::set_hook(Box::new(|info| log_error!("Panique : {info}")));

    if !util::acquire_single_instance() {
        tray::activate_existing_instance();
        return;
    }

    log_info!("DS4Rust {} démarre", env!("CARGO_PKG_VERSION"));
    if let Some(path) = log::path() {
        log_info!("Journal : {}", path.display());
    }

    let shared = engine::Shared::new();
    let engine = engine::start(shared.clone());
    let start_hidden = tray_only || config::settings().start_minimized;
    gui::run(shared, engine, start_hidden);
    log_info!("DS4Rust fermé");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("DS4Rust ne fonctionne que sous Windows.");
}
