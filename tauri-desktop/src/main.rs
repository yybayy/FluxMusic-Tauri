// FluxMusic masaüstü giriş noktası. Gerçek çekirdek `lib.rs` içinde
// (Android aynı kütüphaneyi `mobile_entry_point` ile kullanır).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    fluxmusic_desktop::run();
}
