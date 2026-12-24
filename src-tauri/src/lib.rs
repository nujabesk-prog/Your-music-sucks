pub mod audio;
pub mod audio_decode;
pub mod audio_input;
pub mod commands;
pub mod cover_art;
pub mod cover_lookup;
pub mod erase;
pub mod folder_browser;
pub mod join_gate;
pub mod lastfm;
pub mod incoming;
pub mod input_monitor;
pub mod live;
pub mod live_codec;
pub mod live_playback;
pub mod live_runtime;
pub mod media_keys;
pub mod media_tools;
pub mod p2p;
pub mod p2p_code;
pub mod p2p_directory;
pub mod p2p_guards;
pub mod p2p_runtime;
pub mod p2p_sync;
pub mod room;
pub mod scrobbler;
pub mod song_names;
pub mod storage;
pub mod track_budget;
pub mod track_downloads;
pub mod track_export;
pub mod updates;
pub mod ytdlp;

use commands::AppState;
use media_keys::MediaKeysManager;
use media_tools::MediaTools;
use storage::{enforce_lru_cache_limit, StorageManager, COVER_CACHE_MAX_BYTES};
use tauri::Manager;
use tracing_subscriber::EnvFilter;
use ytdlp::MediaResolver;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("your_music_sucks_lib=info,warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    if erase::run_if_requested() {
        return;
    }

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
            let orphaned_sessions = storage.cleanup_orphaned_blob_sessions();
            if orphaned_sessions > 0 {
                tracing::info!(
                    "Sessions temporaires orphelines nettoyées au démarrage : {orphaned_sessions}."
                );
            }
            let leftover_tracks = storage.clear_room_tracks();
            if leftover_tracks > 0 {
                tracing::info!("Morceaux de salons précédents effacés au démarrage : {leftover_tracks}.");
            }
            if let Ok(stats) =
                enforce_lru_cache_limit(&storage.covers_cache_dir(), COVER_CACHE_MAX_BYTES)
            {
                if stats.removed_files > 0 {
                    tracing::info!(
                        "Cache LRU pochettes nettoyé au démarrage : {} fichier(s), {} octets libérés.",
                        stats.removed_files,
                        stats.freed_bytes
                    );
                }
            }
            let tools = MediaTools::new(storage.tools_dir());
            let media = MediaResolver::new(storage.ytdlp_cache_dir(), tools.clone());
            tauri::async_runtime::spawn(async move {
                match tools.update().await {
                    Ok(true) => tracing::info!("yt-dlp mis à jour."),
                    Ok(false) => {}
                    Err(err) => tracing::warn!("Mise à jour de yt-dlp impossible : {err:#}"),
                }
            });
            let media_keys = MediaKeysManager::init(app.handle());
            app.manage(AppState::new(storage, media, media_keys));
            scrobbler::spawn_scrobbler(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_backend_health,
            commands::get_ytdlp_status,
            commands::list_audio_devices,
            commands::select_audio_device,
            commands::list_input_devices,
            commands::start_input_test,
            commands::stop_input_test,
            commands::get_input_level,
            commands::set_volume,
            commands::create_room,
            commands::join_room,
            commands::reopen_room,
            commands::leave_room,
            commands::send_chat_message,
            commands::request_play,
            commands::add_local_file,
            commands::replay_track,
            commands::replay_favorite,
            commands::get_track_cover,
            commands::save_track,
            commands::save_history,
            commands::toggle_play_pause,
            commands::pause_playback,
            commands::resume_playback,
            commands::request_live,
            commands::end_live,
            commands::request_skip,
            commands::set_queue_mode,
            commands::edit_queue,
            commands::seek_track,
            commands::get_saved_channels,
            commands::delete_saved_channel,
            commands::get_favorites,
            commands::toggle_favorite,
            commands::get_user_settings,
            commands::update_user_settings,
            commands::erase_all_data,
            commands::get_shown_names,
            commands::open_page,
            updates::find_new_version,
            commands::get_lastfm_status,
            commands::connect_lastfm,
            commands::cancel_lastfm_connection,
            commands::disconnect_lastfm,
            commands::start_public_directory,
            commands::stop_public_directory,
            commands::list_public_rooms,
            folder_browser::list_folders,
            folder_browser::list_places,
            folder_browser::create_folder,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = app_result {
        tracing::error!("Erreur fatale au démarrage de Tauri: {err}");
    }
}
