pub mod audio;
pub mod audio_decode;
pub mod commands;
pub mod p2p;
pub mod p2p_runtime;
pub mod p2p_sync;
pub mod room;
pub mod ytdlp;

use commands::AppState;
use tracing_subscriber::EnvFilter;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("vinyl_p2p_lib=info,warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let app_result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_backend_health,
            commands::get_ytdlp_status,
            commands::list_audio_devices,
            commands::select_audio_device,
            commands::set_volume,
            commands::create_room,
            commands::join_room,
            commands::leave_room,
            commands::send_chat_message,
            commands::request_play,
            commands::add_local_file,
            commands::toggle_play_pause,
            commands::pause_playback,
            commands::resume_playback,
            commands::request_skip,
            commands::seek_track,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = app_result {
        tracing::error!("Erreur fatale au démarrage de Tauri: {err}");
    }
}
