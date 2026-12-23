import { errorText, t } from "./i18n";
import { useRoomStore } from "../store/useRoomStore";
import type { UserSettings } from "../types/room";
import { apiSaveTrack, apiUpdateUserSettings } from "./tauri";

/** Ouvre la fenêtre de choix de dossier (`FolderPicker`). `null` si annulé. */
function askFolder(start: string | null): Promise<string | null> {
  return new Promise((resolve) => {
    useRoomStore.getState().setFolderRequest({ start, resolve });
  });
}

/** Demande un dossier d'enregistrement, puis sauvegarde les réglages. `false` si annulé. */
export async function chooseSaveFolder(
  changes: Partial<UserSettings> = {},
): Promise<boolean> {
  const folder = await askFolder(
    useRoomStore.getState().settings.save_folder,
  );
  if (!folder) return false;
  const { settings, setSettings } = useRoomStore.getState();
  setSettings(
    await apiUpdateUserSettings({ ...settings, ...changes, save_folder: folder }),
  );
  return true;
}

/** Enregistre un morceau, en demandant le dossier la première fois. */
export async function saveTrack(track: {
  id: string;
  artist: string;
  title: string;
}): Promise<void> {
  const { settings, showToast } = useRoomStore.getState();
  try {
    if (!settings.save_folder && !(await chooseSaveFolder())) return;
    const fileName = await apiSaveTrack(track.id, track.artist, track.title);
    showToast(t("Enregistré : {file}", { file: fileName }), "success");
  } catch (err) {
    showToast(errorText(err), "error");
  }
}
