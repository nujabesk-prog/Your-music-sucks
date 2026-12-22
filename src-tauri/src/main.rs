// Empêche l'ouverture d'une console supplémentaire sous Windows en mode release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    los_rodillos_player_lib::run();
}
