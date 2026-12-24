import { useState, type FormEvent } from "react";
import {
  ChevronDown,
  Copy,
  Download,
  Heart,
  HeartFilled,
  HelpCircle,
  History,
  Info,
  ListMusic,
  MessageSquare,
  Music2,
  Plus,
  Replay,
  Send,
  SkipForward,
  Terminal,
  X,
} from "./icons";
import { HistoryExport } from "./HistoryExport";
import { QueueModePicker, QueueTrackActions } from "./QueueControls";
import { MembersButton, MembersList } from "./RoomMembers";
import { executeChatInput } from "../lib/commands";
import { errorText, t, tBackend, tExact } from "../lib/i18n";
import { isSameTrack, replayFavorite, replayHistoryItem } from "../lib/replay";
import { saveTrack } from "../lib/saveTrack";
import { useShownNames } from "../lib/trackNames";
import { useChatScroll } from "../lib/useChatScroll";
import { useTrackCover } from "../lib/useTrackCover";
import { apiToggleFavorite } from "../lib/tauri";
import { useIsRetro } from "../lib/theme";
import { useRoomStore } from "../store/useRoomStore";
import {
  formatBadge,
  formatDuration,
  formatLength,
  type ChatEntry,
  type FavoriteTrack,
  type Track,
} from "../types/room";

/** Événement du salon, à la manière d'une chronologie : une pastille, puis une phrase. */
function ChatEvent({
  entry,
  icon: Icon,
}: {
  entry: ChatEntry;
  icon: typeof Music2;
}) {
  return (
    <div className="flex items-start gap-2 text-xs text-zinc-400">
      <span className="chat-event-icon flex h-5 w-5 shrink-0 items-center justify-center">
        <Icon className="h-3 w-3" />
      </span>
      <p className="min-w-0 pt-0.5">
        {tBackend(entry.content)}
        {entry.meta && (
          <span className="block text-zinc-500">{tBackend(entry.meta)}</span>
        )}
      </p>
    </div>
  );
}

/** Réponse à une commande, visible seulement par l'utilisateur. */
function ChatReply({
  entry,
  icon: Icon,
}: {
  entry: ChatEntry;
  icon: typeof Music2;
}) {
  return (
    <div className="overflow-hidden rounded-md border border-white/[0.08]">
      <div className="flex items-center gap-2 border-b border-white/[0.08] bg-panel px-3 py-1.5 text-xs font-semibold text-zinc-100">
        <Icon className="h-3.5 w-3.5 text-zinc-400" />
        <span>{entry.content}</span>
      </div>
      {entry.meta && (
        <pre className="whitespace-pre-wrap px-3 py-2 font-mono text-xs leading-relaxed text-zinc-300">
          {entry.meta}
        </pre>
      )}
    </div>
  );
}

function ChatItem({ entry }: { entry: ChatEntry }) {
  switch (entry.kind) {
    case "help_local":
      return <ChatReply entry={entry} icon={HelpCircle} />;
    case "queue_local":
    case "np_local":
      return <ChatReply entry={entry} icon={Music2} />;
    case "vote_skip":
      return <ChatEvent entry={entry} icon={SkipForward} />;
    case "track_added":
      return <ChatEvent entry={entry} icon={Plus} />;
    case "system":
      return <ChatEvent entry={entry} icon={Info} />;
    default:
      return (
        <p className="text-sm text-zinc-200">
          <span className="mr-1.5 font-semibold text-white">
            {entry.sender_name}
          </span>
          {entry.kind === "command" ? (
            <code className="rounded-md bg-raised px-1.5 py-0.5 font-mono text-xs">
              {entry.content}
            </code>
          ) : (
            entry.content
          )}
        </p>
      );
  }
}

/** Ce qui précède une ligne du chat rétro, à la manière d'IRC. */
const LINE_MARKS: Partial<Record<ChatEntry["kind"], string>> = {
  track_added: "+",
  vote_skip: ">>",
  help_local: "?",
};

/** Message du thème rétro : une ligne de texte, sans bulle ni icône. */
function RetroChatItem({ entry }: { entry: ChatEntry }) {
  if (entry.kind === "user" || entry.kind === "command") {
    return (
      <p className="text-xs leading-relaxed text-white">
        <span className="font-bold">&lt;{entry.sender_name}&gt;</span>{" "}
        {entry.content}
      </p>
    );
  }
  return (
    <div className="flex gap-2 text-xs leading-relaxed text-zinc-400">
      <span aria-hidden="true">{LINE_MARKS[entry.kind] ?? "*"}</span>
      <p className="min-w-0 whitespace-pre-wrap">
        {tBackend(entry.content)}
        {entry.meta && `\n${tBackend(entry.meta)}`}
      </p>
    </div>
  );
}

function QueueTrackItem({ track, index }: { track: Track; index: number }) {
  const badge = formatBadge(track);
  const retro = useIsRetro();
  const safeCoverUrl = useTrackCover(track);
  const { title, artist, original } = useShownNames()(track);

  if (retro) {
    return (
      <div className="flex gap-2 text-xs leading-relaxed">
        <span className="text-zinc-400">
          {String(index + 1).padStart(2, "0")}
        </span>
        {safeCoverUrl && (
          <img
            src={safeCoverUrl}
            alt=""
            referrerPolicy="no-referrer"
            className="retro-cover mt-1 h-10 w-10 border border-white/[0.08]"
          />
        )}
        <div className="min-w-0 flex-1">
          <div title={original} className="truncate text-white">{title}</div>
          <div className="truncate text-zinc-400">
            {artist} · {track.added_by_name}
          </div>
          <div className="text-zinc-400">
            {track.live ? badge : `${badge} · ${formatLength(track)}`}
          </div>
        </div>
        <QueueTrackActions track={track} index={index} />
      </div>
    );
  }

  return (
    <div className="flex items-center gap-3 p-3 hover:bg-panel">
      <div className="relative flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-md bg-raised">
        {safeCoverUrl ? (
          <img
            src={safeCoverUrl}
            alt={track.title}
            referrerPolicy="no-referrer"
            className="h-full w-full object-cover"
          />
        ) : (
          <Music2 className="h-4 w-4 text-zinc-600" />
        )}
        <span className="absolute bottom-0.5 right-0.5 rounded bg-black/75 px-1 text-[9px] text-zinc-300">
          {index + 1}
        </span>
      </div>

      <div className="min-w-0 flex-1">
        <div title={original} className="truncate text-xs font-medium text-zinc-100">
          {title}
        </div>
        <div className="mt-0.5 truncate text-small text-zinc-400">
          {artist} · {track.added_by_name}
        </div>
        <div className="mt-1 flex items-center gap-2">
          <span className="label whitespace-nowrap">{badge}</span>
          {!track.live && (
            <span className="text-xs text-zinc-500">{formatLength(track)}</span>
          )}
        </div>
      </div>
      <QueueTrackActions track={track} index={index} />
    </div>
  );
}

/** Désactivé pendant la demande, pour qu'un double clic n'ajoute pas deux fois le morceau. */
function ReplayButton({
  title,
  onReplay,
}: {
  title: string;
  onReplay: () => Promise<void>;
}) {
  const [pending, setPending] = useState(false);
  return (
    <button
      type="button"
      disabled={pending}
      onClick={() => {
        setPending(true);
        void onReplay().finally(() => setPending(false));
      }}
      title={t("Remettre dans la queue")}
      aria-label={t("Remettre {title} dans la queue", { title })}
      className="cursor-pointer rounded-md p-1.5 text-zinc-500 transition hover:bg-white/[0.06] hover:text-zinc-200 disabled:cursor-default disabled:opacity-40"
    >
      <Replay className="h-3.5 w-3.5" />
    </button>
  );
}

/** `shown` : faux quand le panneau est replié ; il reste monté pour garder la saisie en cours. */
export function RightPanel({ shown }: { shown: boolean }) {
  const retro = useIsRetro();
  const ChatLine = retro ? RetroChatItem : ChatItem;
  const activeTab = useRoomStore((s) => s.activeTab);
  const setActiveTab = useRoomStore((s) => s.setActiveTab);
  const messages = useRoomStore((s) => s.messages);
  const queue = useRoomStore((s) => s.room?.queue ?? []);
  const sessionHistory = useRoomStore((s) => s.sessionHistory);
  const favorites = useRoomStore((s) => s.favorites);
  const setFavorites = useRoomStore((s) => s.setFavorites);
  const showToast = useRoomStore((s) => s.showToast);
  const setPanelOpen = useRoomStore((s) => s.setPanelOpen);
  const shownName = useShownNames();

  const [input, setInput] = useState("");
  const [membersOpen, setMembersOpen] = useState(false);
  const [historyFilter, setHistoryFilter] = useState<"session" | "favorites">(
    "session",
  );
  const chat = useChatScroll(messages.at(-1)?.id, shown && activeTab === "chat");

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const raw = input.trim();
    if (!raw) return;
    setInput("");
    chat.scrollToEnd();
    try {
      await executeChatInput(raw);
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const handleToggleFav = async (track: FavoriteTrack) => {
    try {
      const [added, updated] = await apiToggleFavorite(track);
      setFavorites(updated);
      showToast(
        added ? t("Ajouté aux favoris locaux") : t("Retiré des favoris"),
        "info",
      );
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const handleCopyTrack = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      showToast(t("Copié dans le presse-papiers"), "success");
    } catch {
      showToast(t("Impossible d'accéder au presse-papiers"), "error");
    }
  };

  return (
    <aside
      className={`side-panel ${shown ? "flex" : "hidden"} w-80 shrink-0 flex-col border-l border-white/[0.08] bg-panel/90 max-[960px]:w-[22rem] max-[760px]:w-full max-[760px]:border-l-0 xl:w-96`}
    >
      {/* Onglets Chat / Queue / Historique */}
      <div className="tabs flex h-11 shrink-0 border-b border-white/[0.08] px-1.5">
        <button
          type="button"
          onClick={() => setActiveTab("chat")}
          aria-current={activeTab === "chat" || undefined}
          className={`tab flex flex-1 cursor-pointer items-center justify-center gap-1.5 border-b-2 text-xs font-medium transition ${
            activeTab === "chat"
              ? "border-indigo-400 text-white"
              : "border-transparent text-zinc-400 hover:text-zinc-200"
          }`}
        >
          <MessageSquare className="h-3.5 w-3.5" />
          <span>{t("Chat")}</span>
        </button>

        <button
          type="button"
          onClick={() => setActiveTab("queue")}
          aria-current={activeTab === "queue" || undefined}
          className={`tab flex flex-1 cursor-pointer items-center justify-center gap-1.5 border-b-2 text-xs font-medium transition ${
            activeTab === "queue"
              ? "border-indigo-400 text-white"
              : "border-transparent text-zinc-400 hover:text-zinc-200"
          }`}
        >
          <ListMusic className="h-3.5 w-3.5" />
          <span>{t("Queue")}</span>
          <span className="counter rounded-full bg-white/[0.08] px-1.5 py-0.5 text-tiny text-zinc-300">
            {queue.length}
          </span>
        </button>

        <button
          type="button"
          onClick={() => setActiveTab("history")}
          aria-current={activeTab === "history" || undefined}
          className={`tab flex flex-1 cursor-pointer items-center justify-center gap-1.5 border-b-2 text-xs font-medium transition ${
            activeTab === "history"
              ? "border-indigo-400 text-white"
              : "border-transparent text-zinc-400 hover:text-zinc-200"
          }`}
        >
          <History className="h-3.5 w-3.5" />
          <span>{t("Historique")}</span>
        </button>

        <MembersButton
          open={membersOpen && activeTab === "chat"}
          onToggle={() => {
            // La liste vit dans le chat : depuis un autre onglet, on y revient.
            setMembersOpen(activeTab !== "chat" || !membersOpen);
            setActiveTab("chat");
          }}
        />

        <button
          type="button"
          onClick={() => setPanelOpen(false)}
          aria-label={t("Fermer le panneau")}
          title={t("Fermer le panneau")}
          className="my-auto hidden shrink-0 cursor-pointer rounded-md p-1.5 text-zinc-400 transition hover:bg-white/[0.06] hover:text-zinc-200 max-[960px]:block"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      {/* Contenu */}
      {activeTab === "chat" && (
        <>
          {membersOpen && <MembersList />}
          <div
            ref={chat.listRef}
            onScroll={chat.onScroll}
            className="relative flex-1 space-y-2.5 overflow-y-auto px-3.5 py-3 [overflow-anchor:none]"
          >
            {messages.length === 0 ? (
              <div className="empty flex h-full flex-col items-center justify-center text-center text-xs text-zinc-500">
                <Terminal className="mb-2 h-5 w-5 text-zinc-600" />
                <p>{t("Tapez un message ou une commande.")}</p>
                <p className="mt-1 text-small text-zinc-600">
                  !help · !play · !live · !skip · !np · !queue
                </p>
              </div>
            ) : (
              messages.map((entry) => <ChatLine key={entry.id} entry={entry} />)
            )}
          </div>

          {chat.hasNew && (
            <div className="relative">
              <button
                type="button"
                onClick={chat.scrollToEnd}
                className="absolute bottom-2 left-1/2 flex -translate-x-1/2 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full border border-indigo-400/40 bg-raised px-3 py-1.5 text-xs font-medium text-zinc-100 shadow-lg transition hover:border-indigo-400"
              >
                <span>{t("Nouveau message")}</span>
                <ChevronDown className="h-3.5 w-3.5" />
              </button>
            </div>
          )}

          <form
            onSubmit={(e) => void handleSubmit(e)}
            className="shrink-0 border-t border-white/[0.08] p-3"
          >
            <div className="flex items-center gap-2 rounded-lg border border-white/[0.08] bg-ground px-3 py-1.5 focus-within:border-indigo-500/60">
              <input
                type="text"
                value={input}
                onChange={(e) => setInput(e.target.value)}
                placeholder={t("Message ou !play, !skip, !help...")}
                className="w-full bg-transparent text-xs text-zinc-100 placeholder-zinc-600 outline-none"
              />
              <button
                type="submit"
                aria-label={t("Envoyer")}
                className="cursor-pointer text-zinc-400 transition hover:text-indigo-400"
              >
                <Send className="h-3.5 w-3.5" />
              </button>
            </div>
          </form>
        </>
      )}

      {activeTab === "queue" && <QueueModePicker />}
      {activeTab === "queue" && (
        <div className="list flex-1 space-y-2 overflow-y-auto px-3.5 py-3">
          {queue.length === 0 ? (
            <div className="empty flex h-full flex-col items-center justify-center text-center text-xs text-zinc-500">
              <ListMusic className="mb-2 h-5 w-5 text-zinc-600" />
              <p>{t("La queue est vide.")}</p>
              <p className="mt-1 text-small text-zinc-600">
                {t("Glissez un fichier audio ou utilisez !play")}
              </p>
            </div>
          ) : (
            queue.map((track, idx) => (
              <QueueTrackItem key={track.id} track={track} index={idx} />
            ))
          )}
        </div>
      )}

      {activeTab === "history" && (
        <div className="flex flex-1 flex-col overflow-hidden">
          <div className="border-b border-white/[0.06] px-3.5 py-2">
            <div className="segmented flex gap-1.5">
              <button
                type="button"
                onClick={() => setHistoryFilter("session")}
                data-selected={historyFilter === "session" || undefined}
                className={`flex-1 cursor-pointer rounded-md py-1 text-small transition ${
                  historyFilter === "session"
                    ? "bg-white/[0.1] text-white"
                    : "text-zinc-500 hover:text-zinc-300"
                }`}
              >
                {t("Session ({count})", { count: sessionHistory.length })}
              </button>
              <button
                type="button"
                onClick={() => setHistoryFilter("favorites")}
                data-selected={historyFilter === "favorites" || undefined}
                className={`flex-1 cursor-pointer rounded-md py-1 text-small transition ${
                  historyFilter === "favorites"
                    ? "bg-white/[0.1] text-white"
                    : "text-zinc-500 hover:text-zinc-300"
                }`}
              >
                {t("Favoris ({count})", { count: favorites.length })}
              </button>
            </div>
          </div>

          {historyFilter === "session" && <HistoryExport />}

          <div className="list flex-1 space-y-2 overflow-y-auto px-3.5 py-3">
            {historyFilter === "session" ? (
              sessionHistory.length === 0 ? (
                <div className="empty flex h-full flex-col items-center justify-center text-center text-xs text-zinc-500">
                  <History className="mb-2 h-5 w-5 text-zinc-600" />
                  <p>{t("Aucun morceau joué dans cette session.")}</p>
                </div>
              ) : (
                sessionHistory.map((item) => {
                  const favorite = favorites.find((f) => isSameTrack(f, item));
                  const isFav = favorite !== undefined;
                  const name = shownName(item.track);
                  const favPayload: FavoriteTrack = {
                    id: item.id,
                    title: item.title,
                    artist: item.artist,
                    duration_ms: item.duration_ms,
                    source_url: item.track.source_url ?? null,
                    quality_badge: item.quality_badge,
                    added_by_name: item.added_by_name,
                    saved_at: Math.floor(Date.now() / 1000),
                  };
                  return (
                    <div
                      key={item.id}
                      className="flex items-center justify-between gap-2 rounded-xl border border-white/[0.06] bg-ground/70 p-2.5"
                    >
                      <div className="min-w-0 flex-1">
                        <div title={name.original} className="truncate text-xs font-medium text-zinc-100">
                          {name.title}
                        </div>
                        <div className="mt-0.5 truncate text-small text-zinc-400">
                          {name.artist} · {item.added_by_name}
                        </div>
                        <div className="mt-1 flex items-center gap-2 text-tiny text-zinc-500">
                          <span>{item.quality_badge}</span>
                          {!item.track.live && (
                            <span>{formatDuration(item.duration_ms)}</span>
                          )}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1">
                        {!item.track.live && (
                          <>
                            <ReplayButton
                              title={item.title}
                              onReplay={() => replayHistoryItem(item)}
                            />
                            <button
                              type="button"
                              onClick={() => void saveTrack(item)}
                              title={t("Enregistrer ce morceau sur cet ordinateur")}
                              aria-label={t("Enregistrer {title}", { title: item.title })}
                              className="cursor-pointer rounded-md p-1.5 text-zinc-500 transition hover:bg-white/[0.06] hover:text-zinc-200"
                            >
                              <Download className="h-3.5 w-3.5" />
                            </button>
                          </>
                        )}
                        <button
                          type="button"
                          onClick={() =>
                            void handleCopyTrack(`${item.title} - ${item.artist}`)
                          }
                          title={t("Copier le titre")}
                          className="cursor-pointer rounded-md p-1.5 text-zinc-500 transition hover:bg-white/[0.06] hover:text-zinc-200"
                        >
                          <Copy className="h-3.5 w-3.5" />
                        </button>
                        {!item.track.live && (
                          <button
                            type="button"
                            onClick={() =>
                              void handleToggleFav(favorite ?? favPayload)
                            }
                            title={
                              isFav
                                ? t("Retirer des favoris")
                                : t("Sauvegarder en favoris")
                            }
                            className={`cursor-pointer rounded-md p-1.5 transition ${
                              isFav
                                ? "text-rose-400 hover:bg-rose-500/15"
                                : "text-zinc-500 hover:bg-white/[0.06] hover:text-rose-300"
                            }`}
                          >
                            {isFav ? (
                              <HeartFilled className="h-3.5 w-3.5 fill-current" />
                            ) : (
                              <Heart className="h-3.5 w-3.5" />
                            )}
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })
              )
            ) : favorites.length === 0 ? (
              <div className="empty flex h-full flex-col items-center justify-center text-center text-xs text-zinc-500">
                <Heart className="mb-2 h-5 w-5 text-zinc-600" />
                <p>{t("Aucun favori enregistré.")}</p>
                <p className="mt-1 text-small text-zinc-600">
                  {t("Cliquez sur le cœur dans l'historique")}
                </p>
              </div>
            ) : (
              favorites.map((fav) => (
                <div
                  key={fav.id}
                  className="flex items-center justify-between gap-2 rounded-xl border border-white/[0.06] bg-ground/70 p-2.5"
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-xs font-medium text-zinc-100">
                      {fav.title}
                    </div>
                    <div className="mt-0.5 truncate text-small text-zinc-400">
                      {tExact(fav.artist)} · {fav.added_by_name}
                    </div>
                    <div className="mt-1 flex items-center gap-2 text-tiny text-zinc-500">
                      <span>{fav.quality_badge}</span>
                      <span>{formatDuration(fav.duration_ms)}</span>
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    <ReplayButton
                      title={fav.title}
                      onReplay={() => replayFavorite(fav)}
                    />
                    <button
                      type="button"
                      onClick={() =>
                        void handleCopyTrack(
                          fav.source_url || `${fav.title} - ${fav.artist}`,
                        )
                      }
                      title={t("Copier")}
                      className="cursor-pointer rounded-md p-1.5 text-zinc-500 transition hover:bg-white/[0.06] hover:text-zinc-200"
                    >
                      <Copy className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleToggleFav(fav)}
                      title={t("Retirer des favoris")}
                      className="cursor-pointer rounded-md p-1.5 text-rose-400 transition hover:bg-rose-500/15"
                    >
                      <HeartFilled className="h-3.5 w-3.5 fill-current" />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </aside>
  );
}
