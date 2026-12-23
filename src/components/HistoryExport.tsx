import { Copy, Download } from "./icons";
import { copyHistory, saveHistory } from "../lib/historyExport";
import { t } from "../lib/i18n";
import { useRoomStore } from "../store/useRoomStore";

const BUTTON_CLASS =
  "btn flex flex-auto cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-white/[0.08] py-1.5 text-small text-zinc-300 transition hover:border-indigo-400/50 hover:text-white";

/** Export des morceaux joués depuis l'arrivée dans le salon. */
export function HistoryExport() {
  const isEmpty = useRoomStore((s) => s.sessionHistory.length === 0);
  if (isEmpty) return null;
  return (
    <div className="export-bar flex gap-1.5 px-3.5 pt-2.5">
      <button
        type="button"
        onClick={() => void copyHistory()}
        title={t("Copier les morceaux joués, avec leurs liens")}
        className={BUTTON_CLASS}
      >
        <Copy className="h-3.5 w-3.5" />
        <span>{t("Copier la liste")}</span>
      </button>
      <button
        type="button"
        onClick={() => void saveHistory("txt")}
        title={t("Enregistrer la liste en .txt, lisible par yt-dlp")}
        aria-label={t("Enregistrer la liste en .txt, lisible par yt-dlp")}
        className={BUTTON_CLASS}
      >
        <Download className="h-3.5 w-3.5" />
        <span>.txt</span>
      </button>
      <button
        type="button"
        onClick={() => void saveHistory("json")}
        title={t("Enregistrer la liste en .json")}
        aria-label={t("Enregistrer la liste en .json")}
        className={BUTTON_CLASS}
      >
        <Download className="h-3.5 w-3.5" />
        <span>.json</span>
      </button>
    </div>
  );
}
