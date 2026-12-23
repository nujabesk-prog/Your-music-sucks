import { Download, FolderOpen, Trash2 } from "./icons";
import { errorText, t } from "../lib/i18n";
import { chooseSaveFolder } from "../lib/saveTrack";
import { apiUpdateUserSettings } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";

/** Question posée au premier lancement : garder les morceaux joués ou les effacer. */
export function KeepTracksPrompt() {
  const settings = useRoomStore((s) => s.settings);
  const setSettings = useRoomStore((s) => s.setSettings);
  const showToast = useRoomStore((s) => s.showToast);

  if (settings.keep_tracks !== null) return null;

  // Sélection de dossier annulée : la question reste affichée.
  const answer = async (keep: boolean) => {
    try {
      if (keep) {
        await chooseSaveFolder({ keep_tracks: true });
      } else {
        setSettings(
          await apiUpdateUserSettings({ ...settings, keep_tracks: false }),
        );
      }
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 px-4 backdrop-blur-sm">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="keep-tracks-title"
        className="max-h-[calc(100vh-1rem)] w-full max-w-md overflow-y-auto rounded-2xl border border-white/[0.1] bg-panel p-5 shadow-2xl"
      >
        <h2
          id="keep-tracks-title"
          className="flex items-center gap-2 text-sm font-semibold text-white"
        >
          <Download decor className="h-4 w-4 text-indigo-400" />
          {t("Garder les morceaux écoutés ?")}
        </h2>
        <div className="mt-4 space-y-2.5">
          <button
            type="button"
            onClick={() => void answer(true)}
            className="flex w-full cursor-pointer items-start gap-3 rounded-xl border border-white/[0.08] bg-ground p-3.5 text-left transition hover:border-indigo-400/50"
          >
            <FolderOpen className="mt-0.5 h-4 w-4 shrink-0 text-indigo-400" />
            <span>
              <span className="block text-xs font-medium text-white">
                {t("Oui, choisir un dossier")}
              </span>
              <span className="mt-1 block text-[11px] leading-relaxed text-zinc-400">
                {t("Chaque morceau joué y est copié automatiquement.")}
              </span>
            </span>
          </button>
          <button
            type="button"
            onClick={() => void answer(false)}
            className="flex w-full cursor-pointer items-start gap-3 rounded-xl border border-white/[0.08] bg-ground p-3.5 text-left transition hover:border-indigo-400/50"
          >
            <Trash2 decor className="mt-0.5 h-4 w-4 shrink-0 text-zinc-400" />
            <span>
              <span className="block text-xs font-medium text-white">
                {t("Non, les effacer")}
              </span>
              <span className="mt-1 block text-[11px] leading-relaxed text-zinc-400">
                {t(
                  "Les morceaux reçus sont effacés à la sortie du salon. Le bouton « Enregistrer » permet de garder ceux qui vous plaisent.",
                )}
              </span>
            </span>
          </button>
        </div>
        <p className="mt-3 text-[11px] text-zinc-500">
          {t("Vous pourrez changer d'avis dans les réglages.")}
        </p>
      </div>
    </div>
  );
}
