import { useRoomStore } from "../store/useRoomStore";
import type { SavedChannel } from "../types/room";
import { apiGetSavedChannels, apiReopenRoom } from "./tauri";

/** Rouvre un salon du carnet, comme hôte ou comme invité, et met l'interface à jour. */
export async function reopenRoom(
  channel: SavedChannel,
  username: string,
  password?: string,
): Promise<void> {
  const snapshot = await apiReopenRoom(channel.id, username, password);
  const store = useRoomStore.getState();
  store.applyRoomState(snapshot.state);
  store.setTicket(snapshot.ticket);
  store.setP2pStatus(snapshot.p2p_status);
  await apiGetSavedChannels()
    .then(store.setSavedChannels)
    .catch(() => {});
}
