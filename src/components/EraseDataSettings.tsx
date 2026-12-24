import { useEffect, useRef, useState } from "react";
import { errorText, t } from "../lib/i18n";
import { apiEraseAllData } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import { Trash2 } from "./icons";

const BUTTON_CLASS =
  "btn shrink-0 cursor-pointer rounded-md border border-white/[0.08] px-2.5 py-1 text-small text-zinc-200 transition hover:border-white/[0.16] disabled:cursor-not-allowed disabled:opacity-50";

function EraseDialog({ onClose }: { onClose: () => void }) {
  const saveFolder = useRoomStore((s) => s.settings.save_folder);
  const inRoom = useRoomStore((s) => s.inRoom);
  const [erasing, setErasing] = useState(false);
  const [error, setError] = useState("");
  const dialogRef = useRef<HTMLDialogElement>(null);

  useEffect(() => dialogRef.current?.showModal(), []);

  const erase = async () => {
    setErasing(true);
    setError("");
    try {
      // L'app se ferme : la fenêtre reste bloquée jusque-là.
      await apiEraseAllData();
    } catch (err) {
      setError(errorText(err));
      setErasing(false);
    }
  };

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="erase-title"
      onCancel={(e) => {
        e.preventDefault();
        if (!erasing) onClose();
      }}
      className="m-auto max-h-[calc(100vh-1rem)] w-[calc(100vw-1rem)] max-w-sm overflow-y-auto rounded-2xl border border-white/[0.1] bg-panel p-5 text-zinc-300 shadow-2xl backdrop:bg-black/70"
    >
      <h2 id="erase-title" className="text-sm font-semibold text-white">
        {t("Effacer toutes les données ?")}
      </h2>
      <div className="mt-3 space-y-3 text-xs leading-relaxed">
        <div>
          <h3 className="font-medium text-white">{t("Supprimé :")}</h3>
          <ul className="list-disc pl-5">
            <li>{t("yt-dlp téléchargé par l'app")}</li>
            <li>
              {t("réglages, pseudo, salons, favoris et connexion last.fm")}
            </li>
            <li>{t("pochettes et copies temporaires des morceaux")}</li>
          </ul>
        </div>
        <div>
          <h3 className="font-medium text-white">{t("Gardé :")}</h3>
          <ul className="list-disc pl-5">
            <li className="break-words">
              {saveFolder
                ? t("vos morceaux téléchargés, dans {folder}", {
                    folder: saveFolder,
                  })
                : t("vos morceaux téléchargés et vos fichiers")}
            </li>
          </ul>
        </div>
        <div>
          {inRoom
            ? t(
                "Vous quittez le salon et l'app se ferme. Cette action est définitive.",
              )
            : t("L'app se ferme ensuite. Cette action est définitive.")}
        </div>
        {error && (
          <p role="alert" className="text-rose-300">
            {error}
          </p>
        )}
      </div>
      <div className="mt-4 flex flex-wrap justify-end gap-2">
        <button
          type="button"
          autoFocus
          disabled={erasing}
          onClick={onClose}
          className={BUTTON_CLASS}
        >
          {t("Annuler")}
        </button>
        <button
          type="button"
          disabled={erasing}
          onClick={() => void erase()}
          className={BUTTON_CLASS}
        >
          {t("Tout effacer et fermer")}
        </button>
      </div>
    </dialog>
  );
}

/** Efface tout ce que l'app garde sur l'ordinateur, sauf les morceaux de l'utilisateur. */
export function EraseDataSettings() {
  const [confirming, setConfirming] = useState(false);

  return (
    <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
      <div className="space-y-1">
        <div className="flex items-center gap-1.5 text-xs font-medium text-white">
          <Trash2 decor className="h-4 w-4 text-indigo-400" />
          <span>{t("Effacer toutes les données")}</span>
        </div>
        <p className="text-small leading-relaxed text-zinc-400">
          {t(
            "Supprime yt-dlp et tout ce que l'app garde sur cet ordinateur, puis ferme l'app. Vos morceaux téléchargés restent.",
          )}
        </p>
      </div>
      <button
        type="button"
        onClick={() => setConfirming(true)}
        className={BUTTON_CLASS}
      >
        {t("Effacer…")}
      </button>
      {confirming && <EraseDialog onClose={() => setConfirming(false)} />}
    </div>
  );
}
