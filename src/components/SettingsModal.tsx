import {
  Download,
  Image,
  Languages,
  Leaf,
  Mic,
  Palette,
  Shield,
  Sliders,
  Volume2,
  X,
} from "./icons";
import { currentLanguage, errorText, t } from "../lib/i18n";
import { chooseSaveFolder } from "../lib/saveTrack";
import { apiUpdateUserSettings } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import { THEMES } from "../lib/theme";
import type { Language, Theme } from "../types/room";
import { EraseDataSettings } from "./EraseDataSettings";
import { LastfmSettings } from "./LastfmSettings";
import { Switch } from "./Switch";

const LANGUAGES: [Language, string][] = [
  ["fr", "Français"],
  ["en", "English"],
];

export function SettingsModal() {
  const settingsOpen = useRoomStore((s) => s.settingsOpen);
  const setSettingsOpen = useRoomStore((s) => s.setSettingsOpen);
  const setAudioPanel = useRoomStore((s) => s.setAudioPanel);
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
            ? t("Connexion protégée activée (effectif au prochain salon)")
            : t("Connexion directe autorisée (effectif au prochain salon)"),
          "info",
        );
      } else if (key === "audio_normalization") {
        showToast(
          saved.audio_normalization
            ? t("Normalisation audio activée")
            : t("Normalisation audio désactivée"),
          "info",
        );
      } else if (key === "plain_mode") {
        showToast(
          saved.plain_mode ? t("Mode sobre activé") : t("Mode sobre désactivé"),
          "info",
        );
      } else if (key === "keep_tracks") {
        showToast(
          saved.keep_tracks
            ? t("Les prochains morceaux joués seront gardés")
            : t("Les morceaux seront effacés à la sortie du salon"),
          "info",
        );
      } else {
        showToast(
          saved.online_cover_lookup
            ? t("Recherche de pochettes activée")
            : t("Recherche de pochettes désactivée"),
          "info",
        );
      }
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const changeLanguage = async (language: Language) => {
    try {
      setSettings(await apiUpdateUserSettings({ ...settings, language }));
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const changeTheme = async (theme: Theme) => {
    try {
      setSettings(await apiUpdateUserSettings({ ...settings, theme }));
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  // Garder les morceaux demande un dossier : sans choix, le réglage reste désactivé.
  const pickFolder = async (keepTracks: boolean) => {
    try {
      if ((await chooseSaveFolder({ keep_tracks: keepTracks })) && keepTracks) {
        showToast(t("Les prochains morceaux joués seront gardés"), "info");
      }
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const toggleKeepTracks = () =>
    settings.keep_tracks || settings.save_folder
      ? toggleSetting("keep_tracks")
      : pickFolder(true);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 px-4">
      <div className="dialog max-h-[calc(100vh-2rem)] w-full max-w-md overflow-y-auto rounded-2xl border border-white/[0.1] bg-panel p-5 shadow-2xl">
        <div className="dialog-head mb-4 flex items-center justify-between border-b border-white/[0.08] pb-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-white">
            <Sliders decor className="h-4 w-4 text-indigo-400" />
            <span>{t("Réglages — Your music sucks")}</span>
          </div>
          <button
            type="button"
            onClick={() => setSettingsOpen(false)}
            aria-label={t("Fermer les réglages")}
            className="cursor-pointer rounded-md p-1 text-zinc-400 transition hover:bg-white/[0.06] hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="settings-list space-y-4">
          {/* Langue : libellé dans les deux langues pour rester trouvable */}
          <div className="flex items-center justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="flex items-center gap-1.5 text-xs font-medium text-white">
              <Languages className="h-4 w-4 text-indigo-400" />
              <span>Langue / Language</span>
            </div>
            <div className="segmented flex rounded-lg border border-white/[0.08] p-0.5 text-small">
              {LANGUAGES.map(([code, label]) => (
                <button
                  key={code}
                  type="button"
                  lang={code}
                  aria-pressed={currentLanguage() === code}
                  onClick={() => void changeLanguage(code)}
                  className={`cursor-pointer rounded-md px-2.5 py-1 transition ${
                    currentLanguage() === code
                      ? "bg-white/[0.1] text-white"
                      : "text-zinc-500 hover:text-zinc-300"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {/* Thème */}
          <div className="flex items-center justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="flex items-center gap-1.5 text-xs font-medium text-white">
              <Palette className="h-4 w-4 text-indigo-400" />
              <span>{t("Thème")}</span>
            </div>
            <div className="segmented flex rounded-lg border border-white/[0.08] p-0.5 text-small">
              {THEMES.map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  aria-pressed={settings.theme === id}
                  onClick={() => void changeTheme(id)}
                  className={`cursor-pointer rounded-md px-2.5 py-1 transition ${
                    settings.theme === id
                      ? "bg-white/[0.1] text-white"
                      : "text-zinc-500 hover:text-zinc-300"
                  }`}
                >
                  {t(label)}
                </button>
              ))}
            </div>
          </div>

          {/* Confidentialité IP */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Shield decor className="h-4 w-4 text-emerald-400" />
                <span>{t("Connexion protégée")}</span>
              </div>
              <p className="text-small leading-relaxed text-zinc-400">
                {t(
                  "Masque votre adresse IP en passant par une connexion chiffrée avec les autres auditeurs du salon.",
                )}
              </p>
            </div>
            <Switch
              checked={settings.privacy_relay_only}
              label={t("Connexion protégée")}
              onToggle={() => void toggleSetting("privacy_relay_only")}
            />
          </div>

          {/* Entrée et sortie son */}
          <div className="flex items-center justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="flex items-center gap-1.5 text-xs font-medium text-white">
              <Mic decor className="h-4 w-4 text-indigo-400" />
              <span>{t("Entrée et sortie son")}</span>
            </div>
            <button
              type="button"
              onClick={() => {
                setSettingsOpen(false);
                setAudioPanel("input");
              }}
              className="btn shrink-0 cursor-pointer rounded-md border border-white/[0.08] px-2.5 py-1 text-small text-zinc-200 transition hover:border-white/[0.16]"
            >
              {t("Régler")}
            </button>
          </div>

          {/* Normalisation audio */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Volume2 decor className="h-4 w-4 text-indigo-400" />
                <span>{t("Normalisation audio")}</span>
              </div>
              <p className="text-small leading-relaxed text-zinc-400">
                {t(
                  "Baisse d'environ 3 dB le volume des fichiers locaux (FLAC/WAV), souvent plus forts que les flux YouTube / SoundCloud. Le signal est donc modifié.",
                )}
              </p>
            </div>
            <Switch
              checked={settings.audio_normalization}
              label={t("Normalisation audio")}
              onToggle={() => void toggleSetting("audio_normalization")}
            />
          </div>

          {/* Recherche de pochettes manquantes */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Image className="h-4 w-4 text-indigo-400" />
                <span>{t("Rechercher les pochettes manquantes")}</span>
              </div>
              <p className="text-small leading-relaxed text-zinc-400">
                {t(
                  "Complète automatiquement la pochette des fichiers locaux qui n'en contiennent pas.",
                )}
              </p>
            </div>
            <Switch
              checked={settings.online_cover_lookup}
              label={t("Rechercher les pochettes manquantes")}
              onToggle={() => void toggleSetting("online_cover_lookup")}
            />
          </div>

          {/* Garder ou effacer les morceaux joués */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="min-w-0 space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Download decor className="h-4 w-4 text-indigo-400" />
                <span>{t("Garder les morceaux joués")}</span>
              </div>
              <p className="text-small leading-relaxed text-zinc-400">
                {t(
                  "Activé : chaque morceau joué est copié dans votre dossier. Désactivé : les morceaux reçus sont effacés à la sortie du salon, sauf ceux que vous enregistrez vous-même.",
                )}
              </p>
              <button
                type="button"
                onClick={() => void pickFolder(settings.keep_tracks === true)}
                title={settings.save_folder ?? undefined}
                className="block max-w-full cursor-pointer truncate text-small text-indigo-300 transition hover:text-indigo-200"
              >
                {settings.save_folder
                  ? t("Dossier : {folder}", { folder: settings.save_folder })
                  : t("Choisir un dossier…")}
              </button>
            </div>
            <Switch
              checked={settings.keep_tracks === true}
              label={t("Garder les morceaux joués")}
              onToggle={() => void toggleKeepTracks()}
            />
          </div>

          <LastfmSettings />

          {/* Mode sobre */}
          <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
            <div className="space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-medium text-white">
                <Leaf className="h-4 w-4 text-indigo-400" />
                <span>{t("Mode sobre")}</span>
              </div>
              <p className="text-small leading-relaxed text-zinc-400">
                {t(
                  "Retire les animations et les effets décoratifs pour ménager le processeur. Le son ne change pas.",
                )}
              </p>
            </div>
            <Switch
              checked={settings.plain_mode}
              label={t("Mode sobre")}
              onToggle={() => void toggleSetting("plain_mode")}
            />
          </div>

          <EraseDataSettings />
        </div>
      </div>
    </div>
  );
}
