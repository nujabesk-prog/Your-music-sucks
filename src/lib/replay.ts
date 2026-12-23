import { errorText } from "./i18n";
import { apiReplayFavorite, apiReplayTrack } from "./tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { FavoriteTrack, SessionHistoryItem } from "../types/room";

/**
 * Vrai si le favori et le morceau joué sont le même. Un morceau remis dans la file
 * change d'identifiant : on compare alors le lien, ou à défaut le titre.
 */
export function isSameTrack(
  fav: FavoriteTrack,
  item: SessionHistoryItem,
): boolean {
  if (fav.id === item.id) return true;
  if (fav.source_url && item.track.source_url) {
    return fav.source_url === item.track.source_url;
  }
  return (
    fav.title === item.title &&
    fav.artist === item.artist &&
    fav.duration_ms === item.duration_ms
  );
}

async function replay(request: Promise<void>): Promise<void> {
  try {
    await request;
  } catch (err) {
    useRoomStore.getState().showToast(errorText(err), "error");
  }
}

export function replayHistoryItem(item: SessionHistoryItem): Promise<void> {
  return replay(apiReplayTrack(item.track));
}

/** Un favori déjà joué dans ce salon repart du fichier encore présent, sans téléchargement. */
export function replayFavorite(fav: FavoriteTrack): Promise<void> {
  const played = useRoomStore
    .getState()
    .sessionHistory.find((item) => isSameTrack(fav, item));
  return played ? replayHistoryItem(played) : replay(apiReplayFavorite(fav.id));
}
