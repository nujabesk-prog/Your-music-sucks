import { useState, type FormEvent } from "react";
import { AlertTriangle, Disc3, Plus, Ticket, User } from "lucide-react";
import { apiCreateRoom, apiJoinRoom } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";

export function Lobby() {
  const ytdlpStatus = useRoomStore((s) => s.ytdlpStatus);
  const applyRoomState = useRoomStore((s) => s.applyRoomState);
  const setTicket = useRoomStore((s) => s.setTicket);
  const setP2pStatus = useRoomStore((s) => s.setP2pStatus);
  const showToast = useRoomStore((s) => s.showToast);

  const [username, setUsername] = useState("nomaiden");
  const [roomName, setRoomName] = useState("Studio Lossless");
  const [ticketInput, setTicketInput] = useState("");
  const [busyMode, setBusyMode] = useState<"create" | "join" | null>(null);
  const [error, setError] = useState<string | null>(null);

  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!username.trim() || !roomName.trim()) {
      setError("Veuillez renseigner votre pseudo et le nom du salon.");
      return;
    }
    setBusyMode("create");
    try {
      const snapshot = await apiCreateRoom(roomName.trim(), username.trim());
      applyRoomState(snapshot.state);
      setTicket(snapshot.ticket);
      setP2pStatus(snapshot.p2p_status);
      showToast(`Salon « ${snapshot.state.room_name} » ouvert`, "success");
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setError(msg);
    } finally {
      setBusyMode(null);
    }
  };

  const handleJoin = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!username.trim() || !ticketInput.trim()) {
      setError("Veuillez renseigner votre pseudo et un ticket valide.");
      return;
    }
    setBusyMode("join");
    try {
      const snapshot = await apiJoinRoom(ticketInput.trim(), username.trim());
      applyRoomState(snapshot.state);
      setTicket(snapshot.ticket);
      setP2pStatus(snapshot.p2p_status);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setError(msg);
    } finally {
      setBusyMode(null);
    }
  };

  return (
    <div className="relative flex h-screen w-screen flex-col items-center justify-center overflow-hidden bg-[#0B0C10] px-6 text-zinc-100">
      {/* Halo subtil d'ambiance */}
      <div className="pointer-events-none absolute -top-40 left-1/2 h-96 w-[38rem] -translate-x-1/2 rounded-full bg-indigo-500/10 blur-[120px]" />

      <div className="relative z-10 w-full max-w-2xl">
        {/* En-tête minimaliste */}
        <div className="mb-8 flex flex-col items-center text-center">
          <div className="mb-4 flex h-12 w-12 items-center justify-center rounded-2xl border border-white/[0.08] bg-[#12141A] shadow-lg">
            <Disc3 className="h-6 w-6 text-indigo-400" />
          </div>
          <h1 className="text-2xl font-semibold tracking-tight text-white">
            LOS RODILLOS PLAYER
          </h1>
          <p className="mt-1.5 font-mono text-xs tracking-wide text-zinc-400">
            ÉCOUTE SYNCHRONISÉE LOSSLESS · IROH P2P · SANS SERVEUR CENTRAL
          </p>
        </div>

        {/* Alerte yt-dlp si absent */}
        {ytdlpStatus && !ytdlpStatus.available && (
          <div className="mb-5 flex items-center gap-3 rounded-xl border border-amber-500/25 bg-amber-500/10 px-4 py-2.5 text-xs text-amber-200">
            <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
            <span>
              <code className="font-mono font-medium">yt-dlp</code> non détecté
              (ou vérification en attente de l'Étape 4) : le partage de fichiers
              locaux reste disponible.
            </span>
          </div>
        )}

        {/* Champ Pseudo */}
        <div className="mb-5 rounded-xl border border-white/[0.08] bg-[#12141A]/90 p-4 backdrop-blur-md">
          <label
            htmlFor="lobby-username"
            className="mb-2 flex items-center gap-2 font-mono text-[11px] uppercase tracking-wider text-zinc-400"
          >
            <User className="h-3.5 w-3.5 text-zinc-500" />
            Votre pseudo
          </label>
          <input
            id="lobby-username"
            type="text"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            maxLength={32}
            placeholder="Ex: nomaiden"
            className="w-full rounded-lg border border-white/[0.08] bg-[#0B0C10] px-3.5 py-2 text-sm text-white placeholder-zinc-600 outline-none transition focus:border-indigo-500/60"
          />
        </div>

        {/* Deux cartes : Créer / Rejoindre */}
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {/* Créer un salon */}
          <form
            onSubmit={handleCreate}
            className="flex flex-col justify-between rounded-xl border border-white/[0.08] bg-[#12141A]/90 p-5 backdrop-blur-md transition hover:border-white/[0.14]"
          >
            <div>
              <div className="mb-3 flex items-center gap-2 text-sm font-medium text-white">
                <Plus className="h-4 w-4 text-indigo-400" />
                Créer un salon
              </div>
              <p className="mb-4 text-xs leading-relaxed text-zinc-400">
                Démarrez une session hôte P2P, partagez vos fichiers FLAC/WAV en
                bit-exact et générez un ticket pour vos amis.
              </p>
              <input
                type="text"
                value={roomName}
                onChange={(e) => setRoomName(e.target.value)}
                maxLength={48}
                placeholder="Nom du salon"
                className="w-full rounded-lg border border-white/[0.08] bg-[#0B0C10] px-3 py-2 text-sm text-white placeholder-zinc-600 outline-none transition focus:border-indigo-500/60"
              />
            </div>
            <button
              type="submit"
              disabled={busyMode !== null}
              className="mt-4 w-full cursor-pointer rounded-lg bg-indigo-500 px-4 py-2 text-sm font-medium text-white transition hover:bg-indigo-400 disabled:cursor-not-allowed disabled:opacity-50"
            >
              {busyMode === "create" ? "Initialisation..." : "Ouvrir le salon"}
            </button>
          </form>

          {/* Rejoindre avec un ticket */}
          <form
            onSubmit={handleJoin}
            className="flex flex-col justify-between rounded-xl border border-white/[0.08] bg-[#12141A]/90 p-5 backdrop-blur-md transition hover:border-white/[0.14]"
          >
            <div>
              <div className="mb-3 flex items-center gap-2 text-sm font-medium text-white">
                <Ticket className="h-4 w-4 text-emerald-400" />
                Rejoindre avec un ticket
              </div>
              <p className="mb-4 text-xs leading-relaxed text-zinc-400">
                Collez le ticket Iroh communiqué par l'hôte pour rejoindre le
                salon en P2P direct (avec relais de secours).
              </p>
              <input
                type="text"
                value={ticketInput}
                onChange={(e) => setTicketInput(e.target.value)}
                placeholder="ticket-iroh..."
                className="w-full rounded-lg border border-white/[0.08] bg-[#0B0C10] px-3 py-2 font-mono text-xs text-white placeholder-zinc-600 outline-none transition focus:border-emerald-500/60"
              />
            </div>
            <button
              type="submit"
              disabled={busyMode !== null}
              className="mt-4 w-full cursor-pointer rounded-lg border border-white/[0.12] bg-white/[0.05] px-4 py-2 text-sm font-medium text-zinc-100 transition hover:bg-white/[0.1] disabled:cursor-not-allowed disabled:opacity-50"
            >
              {busyMode === "join" ? "Connexion..." : "Rejoindre"}
            </button>
          </form>
        </div>

        {error && (
          <div className="mt-4 rounded-lg border border-rose-500/30 bg-rose-500/10 px-4 py-2.5 text-center text-xs text-rose-200">
            {error}
          </div>
        )}
      </div>
    </div>
  );
}
