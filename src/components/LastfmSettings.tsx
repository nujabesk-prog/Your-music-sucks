import { useEffect, useState } from "react";
import { errorText, t } from "../lib/i18n";
import {
  apiCancelLastfmConnection,
  apiConnectLastfm,
  apiDisconnectLastfm,
  apiGetLastfmStatus,
  onLastfmStatus,
} from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { LastfmStatus } from "../types/room";
import { Radio } from "./icons";

/** Compte last.fm : relié ou non, et ce qui y est envoyé. */
export function LastfmSettings() {
  const showToast = useRoomStore((s) => s.showToast);
  const [status, setStatus] = useState<LastfmStatus | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void apiGetLastfmStatus()
      .then(setStatus)
      .catch(() => {});
    return onLastfmStatus(setStatus);
  }, []);

  if (!status) return null;

  const run = async (action: () => Promise<LastfmStatus>) => {
    setBusy(true);
    try {
      setStatus(await action());
    } catch (err) {
      showToast(errorText(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const copyLink = async (link: string) => {
    try {
      await navigator.clipboard.writeText(link);
      showToast(t("Copié dans le presse-papiers"), "success");
    } catch {
      showToast(t("Impossible d'accéder au presse-papiers"), "error");
    }
  };

  const connected = status.username !== null && !status.needs_reconnect;
  const { current } = status;

  let button: [string, () => Promise<LastfmStatus>] | null = null;
  if (status.auth_url) button = [t("Annuler"), apiCancelLastfmConnection];
  else if (connected) button = [t("Déconnecter"), apiDisconnectLastfm];
  else if (status.available) button = [t("Se connecter"), apiConnectLastfm];

  return (
    <div className="flex items-start justify-between gap-4 rounded-xl border border-white/[0.08] bg-ground p-3.5">
      <div className="min-w-0 space-y-1">
        <div className="flex items-center gap-1.5 text-xs font-medium text-white">
          <Radio className="h-4 w-4 text-indigo-400" />
          <span>
            {connected
              ? t("last.fm : {name}", { name: status.username ?? "" })
              : "last.fm"}
          </span>
        </div>
        <p className="text-[11px] leading-relaxed text-zinc-400">
          {!status.available
            ? t("Cette version de l'app a été compilée sans clé last.fm.")
            : status.auth_url
              ? t(
                  "Autorisez l'app dans votre navigateur, puis revenez ici.",
                )
              : status.needs_reconnect
                ? t(
                    "last.fm n'accepte plus la connexion de {name}. Reconnectez-vous pour envoyer vos écoutes.",
                    { name: status.username ?? "" },
                  )
                : t(
                    "Ajoute à votre profil les morceaux que vous écoutez ici. En cas de doute, l'artiste et le titre sont vérifiés auprès de MusicBrainz.",
                  )}
        </p>
        {status.auth_url && (
          <button
            type="button"
            onClick={() => void copyLink(status.auth_url ?? "")}
            className="block cursor-pointer text-left text-[11px] text-indigo-300 transition hover:text-indigo-200"
          >
            {t("Rien ne s'est ouvert ? Copier le lien")}
          </button>
        )}
        {current && (
          <p className="text-[11px] leading-relaxed break-words text-zinc-300">
            {current.artist
              ? t("En cours : {artist} — {title}", {
                  artist: current.artist,
                  title: current.title,
                })
              : t("Non reconnu, donc pas envoyé : {title}", {
                  title: current.title,
                })}
          </p>
        )}
        {status.waiting > 0 && (
          <p className="text-[11px] text-zinc-400">
            {t("Écoutes en attente d'envoi : {count}", {
              count: status.waiting,
            })}
          </p>
        )}
      </div>
      {button && (
        <button
          type="button"
          disabled={busy}
          onClick={() => button && void run(button[1])}
          className="shrink-0 cursor-pointer rounded-md border border-white/[0.12] px-2.5 py-1 text-[11px] text-zinc-200 transition hover:bg-white/[0.06] disabled:opacity-50"
        >
          {button[0]}
        </button>
      )}
    </div>
  );
}
