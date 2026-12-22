import { Download, Image, Leaf, Shield, Sliders, Volume2, X } from "lucide-react";
import { chooseSaveFolder } from "../lib/saveTrack";
import { apiUpdateUserSettings } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";

export function SettingsModal() {
  const settingsOpen = useRoomStore((s) => s.settingsOpen);
  const setSettingsOpen = useRoomStore((s) => s.setSettingsOpen);
  const settings = useRoomStore((s) => s.settings);
  const setSettings = useRoomStore((s) => s.setSettings);
  const showToast = useRoomStore((s) => s.showToast);

  if (!settingsOpen) return null;

  const toggleSetting = async (
    key:
      | "privacy_relay_only"
      | "audio_normalization"
      | "online_cover_lookup"
      | "keep_tracks"
      | "plain_mode",
  ) => {
    const next = { ...settings, [key]: !settings[key] };
    setSettings(next);
    try {
      const saved = await apiUpdateUserSettings(next);
      setSettings(saved);
      if (key === "privacy_relay_only") {
        showToast(
          saved.privacy_relay_only
            ? "Connexion protégée activée (effectif au prochain salon)"
            : "Connexion directe autorisée (effectif au prochain salon)",
          "info",
        );
      } else if (key === "audio_normalization") {
        showToast(
          saved.audio_normalization
            ? "Normalisation audio activée"
            : "Normalisation audio désactivée",
          "info",
        );
      } else if (key === "plain_mode") {
        showToast(
          saved.plain_mode ? "Mode sobre activé" : "Mode sobre désactivé",
          "info",
        );
      } else if (key === "keep_tracks") {
        showToast(
          saved.keep_tracks
            ? "Les prochains morceaux joués seront gardés"
            : "Les morceaux seront effacés à la sortie du salon",
          "info",
        );
      } else {
        showToast(
          saved.online_cover_lookup
            ? "Recherche de pochettes activée"
            : "Recherche de pochettes désactivée",
          "info",
        );
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showToast(msg, "error");
    }
  };

  // Garder les morceaux demande un dossier : sans choix, le réglage reste désactivé.
  const pickFolder = async (keepTracks: boolean) => {
    try {
      if ((await chooseSaveFolder({ keep_tracks: keepTracks })) && keepTracks) {
        showToast("Les prochains morceaux joués seront gardés", "info");
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), "error");
    }
  };

  const toggleKeepTracks = () =>
    settings.keep_tracks || settings.save_folder
      ? toggleSetting("keep_tracks")
      : pickFolder(true);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 px-4 backdrop-blur-sm">
      <div className="max-h-[calc(100vh-2rem)] w-full max-w-md overflow-y-auto rounded-2xl border border-white/[0.1] bg-[#12141A] p-5 shadow-2xl">
        <div className="mb-4 flex items-center justify-between border-b border-white/[0.08] pb-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-white">
            <Sliders className="h-4 w-4 text-indigo-400" />
            <span>Réglages — Your music sucks</span>
          </div>
          <button
            type="button"
            onClick={() => setSettingsOpen(false)}
            aria-label="Fermer les réglages"
            className="cursor-pointer rounded-md p-1 text-zinc-400 transition hover:bg-white/[0.06] hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4">
          {/* Confidentialité IP */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-[#0B0C10] p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Shield className="h-4 w-4 text-emerald-400" />
                <span>Connexion protégée</span>
              </div>
              <p className="text-[11px] leading-relaxed text-zinc-400">
                Masque votre adresse IP en passant par une connexion chiffrée
                avec les autres auditeurs du salon.
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.privacy_relay_only}
              onClick={() => void toggleSetting("privacy_relay_only")}
              className={`relative mt-0.5 h-5 w-9 shrink-0 cursor-pointer rounded-full transition ${
                settings.privacy_relay_only ? "bg-emerald-500" : "bg-zinc-700"
              }`}
            >
              <span
                className={`block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
                  settings.privacy_relay_only
                    ? "translate-x-4.5"
                    : "translate-x-1"
                }`}
              />
            </button>
          </div>

          {/* Normalisation audio */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-[#0B0C10] p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Volume2 className="h-4 w-4 text-indigo-400" />
                <span>Normalisation audio</span>
              </div>
              <p className="text-[11px] leading-relaxed text-zinc-400">
                Égalise automatiquement le volume entre les fichiers locaux
                (FLAC/WAV) et les flux YouTube / SoundCloud sans altérer le
                signal.
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.audio_normalization}
              onClick={() => void toggleSetting("audio_normalization")}
              className={`relative mt-0.5 h-5 w-9 shrink-0 cursor-pointer rounded-full transition ${
                settings.audio_normalization ? "bg-indigo-500" : "bg-zinc-700"
              }`}
            >
              <span
                className={`block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
                  settings.audio_normalization
                    ? "translate-x-4.5"
                    : "translate-x-1"
                }`}
              />
            </button>
          </div>

          {/* Recherche de pochettes manquantes */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-[#0B0C10] p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Image className="h-4 w-4 text-indigo-400" />
                <span>Rechercher les pochettes manquantes</span>
              </div>
              <p className="text-[11px] leading-relaxed text-zinc-400">
                Complète automatiquement la pochette des fichiers locaux qui
                n'en contiennent pas.
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.online_cover_lookup}
              onClick={() => void toggleSetting("online_cover_lookup")}
              className={`relative mt-0.5 h-5 w-9 shrink-0 cursor-pointer rounded-full transition ${
                settings.online_cover_lookup ? "bg-indigo-500" : "bg-zinc-700"
              }`}
            >
              <span
                className={`block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
                  settings.online_cover_lookup
                    ? "translate-x-4.5"
                    : "translate-x-1"
                }`}
              />
            </button>
          </div>

          {/* Garder ou effacer les morceaux joués */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-[#0B0C10] p-3.5">
            <div className="min-w-0 space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Download className="h-4 w-4 text-indigo-400" />
                <span>Garder les morceaux joués</span>
              </div>
              <p className="text-[11px] leading-relaxed text-zinc-400">
                Activé : chaque morceau joué est copié dans votre dossier.
                Désactivé : les morceaux reçus sont effacés à la sortie du
                salon, sauf ceux que vous enregistrez vous-même.
              </p>
              <button
                type="button"
                onClick={() => void pickFolder(settings.keep_tracks === true)}
                title={settings.save_folder ?? undefined}
                className="block max-w-full cursor-pointer truncate font-mono text-[11px] text-indigo-300 transition hover:text-indigo-200"
              >
                {settings.save_folder
                  ? `Dossier : ${settings.save_folder}`
                  : "Choisir un dossier…"}
              </button>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.keep_tracks === true}
              aria-label="Garder les morceaux joués"
              onClick={() => void toggleKeepTracks()}
              className={`relative mt-0.5 h-5 w-9 shrink-0 cursor-pointer rounded-full transition ${
                settings.keep_tracks ? "bg-indigo-500" : "bg-zinc-700"
              }`}
            >
              <span
                className={`block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
                  settings.keep_tracks ? "translate-x-4.5" : "translate-x-1"
                }`}
              />
            </button>
          </div>

          {/* Mode sobre */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-[#0B0C10] p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Leaf className="h-4 w-4 text-indigo-400" />
                <span>Mode sobre</span>
              </div>
              <p className="text-[11px] leading-relaxed text-zinc-400">
                Retire les animations et les effets décoratifs pour ménager le
                processeur. Le son ne change pas.
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.plain_mode}
              aria-label="Mode sobre"
              onClick={() => void toggleSetting("plain_mode")}
              className={`relative mt-0.5 h-5 w-9 shrink-0 cursor-pointer rounded-full transition ${
                settings.plain_mode ? "bg-indigo-500" : "bg-zinc-700"
              }`}
            >
              <span
                className={`block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
                  settings.plain_mode ? "translate-x-4.5" : "translate-x-1"
                }`}
              />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
