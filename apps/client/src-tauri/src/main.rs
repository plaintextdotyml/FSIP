//! FSIP reference client (Tauri 2).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

fn main() {
    fsip_client_lib::run();
}
