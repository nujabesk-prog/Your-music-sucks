import { useEffect, useState, type FormEvent } from "react";
import {
  Bookmark,
  Disc3,
  Download,
  Globe,
  Lock,
  Plus,
  Radio,
  Shield,
  Sliders,
  Ticket,
  Trash2,
  User,
  Users,
  X,
} from "./icons";
import { errorText, t } from "../lib/i18n";
import { reopenRoom } from "../lib/reopenRoom";
import {
  apiCreateRoom,
  apiDeleteSavedChannel,
  apiGetSavedChannels,
  apiGetYtDlpStatus,
  apiJoinRoom,
  apiStartPublicDirectory,
  apiStopPublicDirectory,
  apiUpdateUserSettings,
} from "../lib/tauri";
import { useIsRetro } from "../lib/theme";
import { useRoomStore } from "../store/useRoomStore";
import type { PublicRoomAnnouncement, SavedChannel } from "../types/room";
import { RoomPasswordForm } from "./RoomPasswordForm";

/** Titre du thème rétro. */
const BANNER = `
#   #  ###  #   # ####     #   # #   #  #### ###  ####     #### #   #  #### #   #  ####
 # #  #   # #   # #   #    ## ## #   # #      #  #        #     #   # #     #  #  #
  #   #   # #   # ####     # # # #   #  ###   #  #         ###  #   # #     ###    ###
  #   #   # #   # #  #     #   # #   #     #  #  #            # #   # #     #  #      #
  #    ###   ###  #   #    #   #  ###  ####  ###  ####    ####   ###   #### #   # ####
`.slice(1, -1);

export function Lobby() {
  const retro = useIsRetro();
  const ytdlpStatus = useRoomStore((s) => s.ytdlpStatus);
  const settings = useRoomStore((s) => s.settings);
  const setSettings = useRoomStore((s) => s.setSettings);
  const savedChannels = useRoomStore((s) => s.savedChannels);
  const setSavedChannels = useRoomStore((s) => s.setSavedChannels);
  const publicRooms = useRoomStore((s) => s.publicRooms);
  const setPublicRooms = useRoomStore((s) => s.setPublicRooms);
  const applyRoomState = useRoomStore((s) => s.applyRoomState);
  const setTicket = useRoomStore((s) => s.setTicket);
  const setP2pStatus = useRoomStore((s) => s.setP2pStatus);
  const setSettingsOpen = useRoomStore((s) => s.setSettingsOpen);
  const showToast = useRoomStore((s) => s.showToast);

  // `null` tant que rien n'est saisi : les réglages arrivent après le premier affichage.
  const [typedUsername, setUsername] = useState<string | null>(null);
  const username = typedUsername ?? (settings.username || "nomaiden");
  const [roomName, setRoomName] = useState("Studio Your music sucks");
  const [isPublic, setIsPublic] = useState(false);
  const [createPassword, setCreatePassword] = useState("");
  const [ticketInput, setTicketInput] = useState("");
  const [joinPassword, setJoinPassword] = useState("");
  const [directoryTab, setDirectoryTab] = useState<"public" | "saved">("public");
  const [busyMode, setBusyMode] = useState<"create" | "join" | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Salon du carnet dont le mot de passe est en cours de saisie. */
  const [passwordFor, setPasswordFor] = useState<string | null>(null);

  // Relu à chaque retour à l'accueil : le premier lien d'un salon a pu installer yt-dlp
  useEffect(() => {
    void apiGetYtDlpStatus()
      .then((status) => useRoomStore.getState().setYtDlpStatus(status))
      .catch(() => {});
  }, []);

  // Démarre l'écoute de l'annuaire public Iroh tant qu'on est dans le Lobby
  useEffect(() => {
    void apiStartPublicDirectory()
      .then((rooms) => setPublicRooms(rooms))
      .catch(() => {});
    return () => {
      void apiStopPublicDirectory().catch(() => {});
    };
  }, [setPublicRooms]);

  const hideYtDlpNotice = () => {
    const next = { ...settings, ytdlp_notice_hidden: true };
    setSettings(next);
    void apiUpdateUserSettings(next).catch((err) => showToast(errorText(err), "error"));
  };

  const persistUsername = async (name: string) => {
    if (settings.username === name) return;
    const next = { ...settings, username: name };
    setSettings(next);
    void apiUpdateUserSettings(next).catch(() => {});
  };

  const refreshSavedChannels = () => {
    void apiGetSavedChannels()
      .then((list) => setSavedChannels(list))
      .catch(() => {});
  };

  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    const cleanUser = username.trim();
    const cleanRoom = roomName.trim();
    if (!cleanUser || !cleanRoom) {
      setError(t("Veuillez renseigner votre pseudo et le nom du salon."));
      return;
    }
    setBusyMode("create");
    try {
      await persistUsername(cleanUser);
      const snapshot = await apiCreateRoom(
        cleanRoom,
        cleanUser,
        isPublic,
        isPublic ? undefined : createPassword,
      );
      applyRoomState(snapshot.state);
      setTicket(snapshot.ticket);
      setP2pStatus(snapshot.p2p_status);
      refreshSavedChannels();
      showToast(t("Salon « {room} » ouvert", { room: snapshot.state.room_name }), "success");
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusyMode(null);
    }
  };

  const joinWithTicket = async (ticket: string, password?: string) => {
    setError(null);
    const cleanUser = username.trim();
    if (!cleanUser || !ticket.trim()) {
      setError(t("Veuillez renseigner votre pseudo et un ticket valide."));
      return;
    }
    setBusyMode("join");
    try {
      await persistUsername(cleanUser);
      const snapshot = await apiJoinRoom(ticket.trim(), cleanUser, password);
      applyRoomState(snapshot.state);
      setTicket(snapshot.ticket);
      setP2pStatus(snapshot.p2p_status);
      refreshSavedChannels();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusyMode(null);
    }
  };

  const handleJoinSubmit = async (e: FormEvent) => {
    e.preventDefault();
    await joinWithTicket(ticketInput, joinPassword);
  };

  const handleLaunchSavedChannel = async (
    ch: SavedChannel,
    password?: string,
  ) => {
    setError(null);
    const cleanUser = username.trim();
    if (!cleanUser) {
      setError(t("Veuillez renseigner votre pseudo."));
      return;
    }
    if (ch.needs_password && !password) {
      setPasswordFor((current) => (current === ch.id ? null : ch.id));
      return;
    }
    setBusyMode(ch.is_host ? "create" : "join");
    try {
      await persistUsername(cleanUser);
      await reopenRoom(ch, cleanUser, password);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusyMode(null);
    }
  };

  const handleDeleteSaved = async (channelId: string) => {
    try {
      const updated = await apiDeleteSavedChannel(channelId);
      setSavedChannels(updated);
      showToast(t("Salon retiré du carnet"), "info");
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const handleJoinPublic = async (room: PublicRoomAnnouncement) => {
    await joinWithTicket(room.ticket);
  };

  return (
    <div className="relative flex h-screen w-screen flex-col items-center overflow-y-auto bg-ground px-6 py-8 text-zinc-100">
      <div className="decor pointer-events-none fixed -top-40 left-1/2 h-96 w-[38rem] -translate-x-1/2 rounded-full bg-indigo-500/10 blur-[120px]" />

      <div className="relative z-10 w-full max-w-3xl space-y-5">
        {/* En-tête + bouton réglages */}
        <div className="relative flex flex-col items-center text-center">
          <button
            type="button"
            onClick={() => setSettingsOpen(true)}
            className="absolute right-0 top-0 flex cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.08] bg-panel px-2.5 py-1.5 font-mono text-[11px] text-zinc-300 transition hover:border-white/[0.16] hover:text-white"
          >
            {settings.privacy_relay_only && (
              <Shield className="h-3.5 w-3.5 text-emerald-400" />
            )}
            <Sliders decor className="h-3.5 w-3.5 text-zinc-400" />
            <span>{t("Réglages")}</span>
          </button>

          {retro ? (
            <h1 aria-label="Your music sucks" className="mt-9">
              <pre aria-hidden="true" className="ascii-banner">
                {BANNER}
              </pre>
            </h1>
          ) : (
            <>
              <div className="mb-3 flex h-12 w-12 items-center justify-center rounded-2xl border border-white/[0.08] bg-panel shadow-lg">
                <Disc3 className="h-6 w-6 text-indigo-400" />
              </div>
              <h1 className="text-2xl font-semibold tracking-tight text-white">
                Your music sucks
              </h1>
            </>
          )}
        </div>

        {/* yt-dlp sera téléchargé au premier lien */}
        {ytdlpStatus && !ytdlpStatus.available && !settings.ytdlp_notice_hidden && (
          <div className="flex items-center gap-3 rounded-xl border border-white/[0.08] bg-panel/90 px-4 py-2.5 text-xs text-zinc-400">
            <Download decor className="h-4 w-4 shrink-0 text-zinc-500" />
            <span>
              {t("Au premier lien YouTube, SoundCloud ou Spotify, l'app téléchargera yt-dlp (environ 40 Mo), une seule fois.")}
            </span>
            <button
              type="button"
              onClick={hideYtDlpNotice}
              aria-label={t("Fermer ce message")}
              title={t("Fermer ce message")}
              className="ml-auto shrink-0 cursor-pointer rounded-lg p-1 text-zinc-500 transition hover:bg-white/[0.06] hover:text-white"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        )}

        {/* Champ Pseudo */}
        <div className="rounded-xl border border-white/[0.08] bg-panel/90 p-3.5 backdrop-blur-md">
          <label
            htmlFor="lobby-username"
            className="mb-1.5 flex items-center gap-2 font-mono text-[11px] uppercase tracking-wider text-zinc-400"
          >
            <User className="h-3.5 w-3.5 text-zinc-500" />
            {t("Votre pseudo")}
          </label>
          <input
            id="lobby-username"
            type="text"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            maxLength={32}
            placeholder={t("Ex: nomaiden")}
            className="w-full rounded-lg border border-white/[0.08] bg-ground px-3.5 py-2 text-sm text-white placeholder-zinc-600 outline-none transition focus:border-indigo-500/60"
          />
        </div>

        {/* Cartes Créer / Rejoindre */}
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <form
            onSubmit={handleCreate}
            className="flex flex-col justify-between rounded-xl border border-white/[0.08] bg-panel/90 p-4 backdrop-blur-md transition hover:border-white/[0.14]"
          >
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2 text-sm font-medium text-white">
                  <Plus className="h-4 w-4 text-indigo-400" />
                  {t("Créer un salon")}
                </div>
                <div className="flex rounded-lg border border-white/[0.08] bg-ground p-0.5 font-mono text-[10px]">
                  <button
                    type="button"
                    aria-pressed={!isPublic}
                    onClick={() => setIsPublic(false)}
                    className={`flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 transition ${
                      !isPublic
                        ? "bg-white/[0.1] text-white"
                        : "text-zinc-500 hover:text-zinc-300"
                    }`}
                  >
                    <Lock className="h-3 w-3" />
                    {t("Privé")}
                  </button>
                  <button
                    type="button"
                    aria-pressed={isPublic}
                    onClick={() => setIsPublic(true)}
                    className={`flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 transition ${
                      isPublic
                        ? "bg-indigo-500/25 text-indigo-200"
                        : "text-zinc-500 hover:text-zinc-300"
                    }`}
                  >
                    <Globe className="h-3 w-3" />
                    {t("Public")}
                  </button>
                </div>
              </div>

              <input
                type="text"
                value={roomName}
                onChange={(e) => setRoomName(e.target.value)}
                maxLength={48}
                placeholder={t("Nom du salon")}
                className="w-full rounded-lg border border-white/[0.08] bg-ground px-3 py-2 text-sm text-white placeholder-zinc-600 outline-none transition focus:border-indigo-500/60"
              />

              {!isPublic && (
                <input
                  type="password"
                  value={createPassword}
                  onChange={(e) => setCreatePassword(e.target.value)}
                  placeholder={t("Mot de passe (optionnel)")}
                  className="w-full rounded-lg border border-white/[0.08] bg-ground px-3 py-1.5 font-mono text-xs text-white placeholder-zinc-600 outline-none transition focus:border-indigo-500/60"
                />
              )}
            </div>

            <button
              type="submit"
              disabled={busyMode !== null}
              className="mt-4 w-full cursor-pointer rounded-lg bg-indigo-500 px-4 py-2 text-sm font-medium text-white transition hover:bg-indigo-400 disabled:cursor-not-allowed disabled:opacity-50"
            >
              {busyMode === "create"
                ? t("Initialisation...")
                : isPublic
                  ? t("Ouvrir en Public")
                  : t("Ouvrir en Privé")}
            </button>
          </form>

          <form
            onSubmit={handleJoinSubmit}
            className="flex flex-col justify-between rounded-xl border border-white/[0.08] bg-panel/90 p-4 backdrop-blur-md transition hover:border-white/[0.14]"
          >
            <div className="space-y-3">
              <div className="flex items-center gap-2 text-sm font-medium text-white">
                <Ticket className="h-4 w-4 text-emerald-400" />
                {t("Rejoindre avec un ticket")}
              </div>
              <input
                type="text"
                value={ticketInput}
                onChange={(e) => setTicketInput(e.target.value)}
                placeholder={t("Collez le ticket reçu")}
                className="w-full rounded-lg border border-white/[0.08] bg-ground px-3 py-2 font-mono text-xs text-white placeholder-zinc-600 outline-none transition focus:border-emerald-500/60"
              />
              <input
                type="password"
                value={joinPassword}
                onChange={(e) => setJoinPassword(e.target.value)}
                placeholder={t("Mot de passe du salon (si privé protégé)")}
                className="w-full rounded-lg border border-white/[0.08] bg-ground px-3 py-1.5 font-mono text-xs text-white placeholder-zinc-600 outline-none transition focus:border-emerald-500/60"
              />
            </div>

            <button
              type="submit"
              disabled={busyMode !== null}
              className="mt-4 w-full cursor-pointer rounded-lg border border-white/[0.12] bg-white/[0.05] px-4 py-2 text-sm font-medium text-zinc-100 transition hover:bg-white/[0.1] disabled:cursor-not-allowed disabled:opacity-50"
            >
              {busyMode === "join" ? t("Connexion...") : t("Rejoindre")}
            </button>
          </form>
        </div>

        {error && (
          <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-4 py-2.5 text-center text-xs text-rose-200">
            {error}
          </div>
        )}

        {/* Salons Publics en direct & Mes Salons */}
        <div className="rounded-xl border border-white/[0.08] bg-panel/90 backdrop-blur-md">
          <div className="flex flex-wrap border-b border-white/[0.08] px-3">
            <button
              type="button"
              onClick={() => setDirectoryTab("public")}
              className={`flex cursor-pointer items-center gap-2 border-b-2 px-3 py-2.5 text-xs font-medium transition ${
                directoryTab === "public"
                  ? "border-indigo-400 text-white"
                  : "border-transparent text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <Radio className="h-3.5 w-3.5 text-emerald-400" />
              <span>{t("Salons Publics en direct")}</span>
              <span className="rounded-full bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px]">
                {publicRooms.length}
              </span>
            </button>

            <button
              type="button"
              onClick={() => setDirectoryTab("saved")}
              className={`flex cursor-pointer items-center gap-2 border-b-2 px-3 py-2.5 text-xs font-medium transition ${
                directoryTab === "saved"
                  ? "border-indigo-400 text-white"
                  : "border-transparent text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <Bookmark className="h-3.5 w-3.5 text-indigo-400" />
              <span>{t("Mes Salons")}</span>
              <span className="rounded-full bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px]">
                {savedChannels.length}
              </span>
            </button>
          </div>

          <div className="max-h-52 overflow-y-auto p-3">
            {directoryTab === "public" ? (
              publicRooms.length === 0 ? (
                <p className="py-6 text-center font-mono text-xs text-zinc-500">
                  {t("Recherche de salons publics en cours… Aucun salon public détecté pour l'instant.")}
                </p>
              ) : (
                <div className="space-y-2">
                  {publicRooms.map((r) => (
                    <div
                      key={r.room_id}
                      className="flex items-center justify-between gap-3 rounded-lg border border-white/[0.06] bg-ground px-3.5 py-2.5"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-xs font-medium text-white">
                            {r.name}
                          </span>
                          <span className="flex items-center gap-1 font-mono text-[10px] text-emerald-300">
                            <Users className="h-3 w-3" />
                            {r.peer_count}
                          </span>
                        </div>
                        <div className="truncate font-mono text-[11px] text-zinc-500">
                          {r.current_track_title || t("En attente de lecture")}
                        </div>
                      </div>
                      <button
                        type="button"
                        disabled={busyMode !== null}
                        onClick={() => void handleJoinPublic(r)}
                        className="shrink-0 cursor-pointer rounded-md bg-indigo-500/20 px-3 py-1.5 text-xs font-medium text-indigo-200 transition hover:bg-indigo-500/35"
                      >
                        {t("Rejoindre")}
                      </button>
                    </div>
                  ))}
                </div>
              )
            ) : savedChannels.length === 0 ? (
              <p className="py-6 text-center font-mono text-xs text-zinc-500">
                {t("Aucun salon enregistré dans votre carnet. Créez ou rejoignez un salon pour le retrouver ici.")}
              </p>
            ) : (
              <div className="space-y-2">
                {savedChannels.map((ch) => (
                  <div
                    key={ch.id}
                    className="rounded-lg border border-white/[0.06] bg-ground px-3.5 py-2.5"
                  >
                    <div className="flex items-center justify-between gap-3">
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-xs font-medium text-white">
                            {ch.name}
                          </span>
                          <span className="rounded bg-white/[0.06] px-1.5 py-0.5 font-mono text-[9px] text-zinc-400">
                            {ch.is_public ? t("PUBLIC") : t("PRIVÉ")} ·{" "}
                            {ch.is_host ? t("HÔTE") : t("INVITÉ")}
                          </span>
                        </div>
                      </div>
                      <div className="flex items-center gap-1.5">
                        <button
                          type="button"
                          disabled={busyMode !== null}
                          onClick={() => void handleLaunchSavedChannel(ch)}
                          className="cursor-pointer rounded-md bg-white/[0.07] px-2.5 py-1 text-xs text-zinc-200 transition hover:bg-white/[0.14]"
                        >
                          {ch.is_host ? t("Relancer") : t("Rejoindre")}
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleDeleteSaved(ch.id)}
                          aria-label={t("Supprimer du carnet")}
                          className="cursor-pointer rounded-md p-1 text-zinc-500 transition hover:bg-rose-500/15 hover:text-rose-300"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </div>
                    {ch.needs_password && passwordFor === ch.id && (
                      <RoomPasswordForm
                        channel={ch}
                        disabled={busyMode !== null}
                        onSubmit={(password) =>
                          void handleLaunchSavedChannel(ch, password)
                        }
                      />
                    )}
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
