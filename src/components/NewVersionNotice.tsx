import { errorText, t } from "../lib/i18n";
import { apiOpenPage } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import { Download, X } from "./icons";

/** Annonce une version plus récente, avec le lien de téléchargement. Fermée, elle revient au
 * prochain lancement : une version différente empêche d'écouter ensemble. */
export function NewVersionNotice() {
  const version = useRoomStore((s) => s.newVersion);
  const setNewVersion = useRoomStore((s) => s.setNewVersion);
  const showToast = useRoomStore((s) => s.showToast);
  if (!version) return null;
  return (
    <div className="box flex items-center gap-3 rounded-xl border border-white/[0.08] bg-panel/90 px-4 py-2.5 text-xs text-zinc-300">
      <Download decor className="h-4 w-4 shrink-0 text-zinc-500" />
      <span>
        {t(
          "La version {version} est disponible. Dans un salon, tout le monde doit avoir la même.",
          { version },
        )}
      </span>
      <button
        type="button"
        onClick={() =>
          void apiOpenPage("latest_release").catch((err) =>
            showToast(errorText(err), "error"),
          )
        }
        className="btn ml-auto shrink-0 cursor-pointer rounded-md bg-white/[0.07] px-2.5 py-1 text-xs text-zinc-200 transition hover:bg-white/[0.14]"
      >
        {t("Télécharger")}
      </button>
      <button
        type="button"
        onClick={() => setNewVersion(null)}
        aria-label={t("Fermer ce message")}
        title={t("Fermer ce message")}
        className="shrink-0 cursor-pointer rounded-lg p-1 text-zinc-500 transition hover:bg-white/[0.06] hover:text-white"
      >
        <X className="h-4 w-4" />
      </button>
    </div>
  );
}
