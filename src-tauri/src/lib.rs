pub mod audio;
pub mod audio_decode;
pub mod commands;
pub mod media_keys;
pub mod p2p;
pub mod p2p_directory;
pub mod p2p_runtime;
pub mod p2p_sync;
pub mod room;
pub mod storage;
pub mod ytdlp;

use commands::AppState;
use media_keys::MediaKeysManager;
use storage::{enforce_lru_cache_limit, StorageManager, BLOB_CACHE_MAX_BYTES};
use tauri::Manager;
use tracing_subscriber::EnvFilter;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("los_rodillos_player_lib=info,warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let app_result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("los-rodillos-player-data"));
            let storage = StorageManager::new(data_dir);
            if let Err(err) = storage.load_or_create_secret_key() {
                tracing::warn!("Impossible de précharger l'identité Iroh persistante: {err}");
            }
            if let Ok(stats) =
                enforce_lru_cache_limit(&storage.blobs_cache_dir(), BLOB_CACHE_MAX_BYTES)
            {
                if stats.removed_files > 0 {
                    tracing::info!(
                        "Cache LRU nettoyé au démarrage : {} fichier(s), {} octets libérés.",
                        stats.removed_files,
                        stats.freed_bytes
                    );
                }
            }
            let media_keys = MediaKeysManager::init(app.handle());
            app.manage(AppState::new(storage, media_keys));
            Ok(())
        })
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
            commands::get_saved_channels,
            commands::delete_saved_channel,
            commands::get_favorites,
            commands::toggle_favorite,
            commands::get_user_settings,
            commands::update_user_settings,
            commands::start_public_directory,
            commands::stop_public_directory,
            commands::list_public_rooms,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = app_result {
        tracing::error!("Erreur fatale au démarrage de Tauri: {err}");
    }
}
