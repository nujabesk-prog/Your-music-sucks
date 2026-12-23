import { UploadCloud } from "./icons";
import { t } from "../lib/i18n";

export function DropOverlay() {
  return (
    <div className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-ground/85">
      <div className="flex flex-col items-center rounded-2xl border border-dashed border-indigo-400/60 bg-panel/90 px-12 py-10 text-center ">
        <div className="mb-4 flex h-14 items-center justify-center text-zinc-400 retro:w-14 retro:bg-indigo-500/15 retro:text-indigo-300">
          <UploadCloud className="h-7 w-7" />
        </div>
        <h3 className="text-lg font-semibold text-white">
          {t("Déposez vos fichiers audio")}
        </h3>
        <p className="mt-1.5 text-xs text-zinc-400">
          {t(
            "FLAC · WAV · AIFF · MP3 · OGG · OPUS · AAC — Qualité d'origine préservée",
          )}
        </p>
      </div>
    </div>
  );
}
