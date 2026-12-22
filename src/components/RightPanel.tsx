import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  HelpCircle,
  ListMusic,
  MessageSquare,
  Music2,
  Send,
  SkipForward,
  Terminal,
} from "lucide-react";
import { executeChatInput } from "../lib/commands";
import { useRoomStore } from "../store/useRoomStore";
import {
  formatDuration,
  formatQualityBadge,
  isTrackLossless,
  type ChatEntry,
} from "../types/room";

function ChatItem({ entry }: { entry: ChatEntry }) {
  if (entry.kind === "help_local") {
    return (
      <div className="rounded-xl border border-indigo-400/25 bg-indigo-500/10 p-3">
        <div className="mb-1.5 flex items-center gap-1.5 text-xs font-medium text-indigo-300">
          <HelpCircle className="h-3.5 w-3.5" />
          <span>{entry.content}</span>
        </div>
        {entry.meta && (
          <pre className="whitespace-pre-wrap font-mono text-[11px] leading-relaxed text-zinc-300">
            {entry.meta}
          </pre>
        )}
      </div>
    );
  }

  if (entry.kind === "queue_local" || entry.kind === "np_local") {
    return (
      <div className="rounded-xl border border-white/[0.08] bg-white/[0.03] p-3">
        <div className="mb-1 flex items-center gap-1.5 text-xs font-medium text-zinc-200">
          <Music2 className="h-3.5 w-3.5 text-indigo-400" />
          <span>{entry.content}</span>
        </div>
        {entry.meta && (
          <pre className="whitespace-pre-wrap font-mono text-[11px] leading-relaxed text-zinc-400">
            {entry.meta}
          </pre>
        )}
      </div>
    );
  }

  if (entry.kind === "vote_skip") {
    return (
      <div className="flex items-start gap-2 rounded-lg border border-amber-400/20 bg-amber-400/10 px-3 py-2 text-xs text-amber-200">
        <SkipForward className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-400" />
        <span>{entry.content}</span>
      </div>
    );
  }

  if (entry.kind === "track_added") {
    return (
      <div className="rounded-lg border border-emerald-400/20 bg-emerald-400/10 px-3 py-2 text-xs text-emerald-200">
        <div className="font-medium">{entry.content}</div>
        {entry.meta && (
          <div className="mt-0.5 font-mono text-[10px] text-emerald-300/80">
            {entry.meta}
          </div>
        )}
      </div>
    );
  }

  if (entry.kind === "system") {
    return (
      <div className="rounded-lg border border-white/[0.06] bg-white/[0.02] px-3 py-2 text-xs text-zinc-400">
        <div>{entry.content}</div>
        {entry.meta && (
          <div className="mt-0.5 font-mono text-[10px] text-zinc-500">
            {entry.meta}
          </div>
        )}
      </div>
    );
  }

  const isCommand = entry.kind === "command";
  return (
    <div className="text-xs leading-relaxed">
      <span className="mr-1.5 font-medium text-indigo-300">
        {entry.sender_name}
      </span>
      {isCommand ? (
        <code className="rounded bg-white/[0.06] px-1.5 py-0.5 font-mono text-[11px] text-zinc-200">
          {entry.content}
        </code>
      ) : (
        <span className="text-zinc-200">{entry.content}</span>
      )}
    </div>
  );
}

export function RightPanel() {
  const activeTab = useRoomStore((s) => s.activeTab);
  const setActiveTab = useRoomStore((s) => s.setActiveTab);
  const messages = useRoomStore((s) => s.messages);
  const queue = useRoomStore((s) => s.room?.queue ?? []);
  const showToast = useRoomStore((s) => s.showToast);

  const [input, setInput] = useState("");
  const endRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (activeTab === "chat") {
      endRef.current?.scrollIntoView({ behavior: "smooth" });
    }
  }, [messages.length, activeTab]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const raw = input.trim();
    if (!raw) return;
    setInput("");
    try {
      await executeChatInput(raw);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showToast(msg, "error");
    }
  };

  return (
    <aside className="flex w-80 shrink-0 flex-col border-l border-white/[0.08] bg-[#12141A]/90 backdrop-blur-md xl:w-96">
      {/* Onglets Chat / Queue */}
      <div className="flex h-11 shrink-0 border-b border-white/[0.08] px-2">
        <button
          type="button"
          onClick={() => setActiveTab("chat")}
          className={`flex flex-1 cursor-pointer items-center justify-center gap-2 border-b-2 text-xs font-medium transition ${
            activeTab === "chat"
              ? "border-indigo-400 text-white"
              : "border-transparent text-zinc-400 hover:text-zinc-200"
          }`}
        >
          <MessageSquare className="h-3.5 w-3.5" />
          <span>Chat</span>
        </button>

        <button
          type="button"
          onClick={() => setActiveTab("queue")}
          className={`flex flex-1 cursor-pointer items-center justify-center gap-2 border-b-2 text-xs font-medium transition ${
            activeTab === "queue"
              ? "border-indigo-400 text-white"
              : "border-transparent text-zinc-400 hover:text-zinc-200"
          }`}
        >
          <ListMusic className="h-3.5 w-3.5" />
          <span>File d'attente</span>
          <span className="rounded-full bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
            {queue.length}
          </span>
        </button>
      </div>

      {/* Contenu */}
      {activeTab === "chat" ? (
        <>
          <div className="flex-1 space-y-2.5 overflow-y-auto px-3.5 py-3">
            {messages.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center text-center text-xs text-zinc-500">
                <Terminal className="mb-2 h-5 w-5 text-zinc-600" />
                <p>Tapez un message ou une commande.</p>
                <p className="mt-1 font-mono text-[11px] text-zinc-600">
                  !help · !play · !skip · !np · !queue
                </p>
              </div>
            ) : (
              messages.map((entry) => <ChatItem key={entry.id} entry={entry} />)
            )}
            <div ref={endRef} />
          </div>

          <form
            onSubmit={(e) => void handleSubmit(e)}
            className="shrink-0 border-t border-white/[0.08] p-3"
          >
            <div className="flex items-center gap-2 rounded-lg border border-white/[0.08] bg-[#0B0C10] px-3 py-1.5 focus-within:border-indigo-500/60">
              <input
                type="text"
                value={input}
                onChange={(e) => setInput(e.target.value)}
                placeholder="Message ou !play, !skip, !help..."
                className="w-full bg-transparent font-mono text-xs text-zinc-100 placeholder-zinc-600 outline-none"
              />
              <button
                type="submit"
                aria-label="Envoyer"
                className="cursor-pointer text-zinc-400 transition hover:text-indigo-400"
              >
                <Send className="h-3.5 w-3.5" />
              </button>
            </div>
          </form>
        </>
      ) : (
        <div className="flex-1 space-y-2 overflow-y-auto px-3.5 py-3">
          {queue.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center text-center text-xs text-zinc-500">
              <ListMusic className="mb-2 h-5 w-5 text-zinc-600" />
              <p>La file d'attente est vide.</p>
              <p className="mt-1 font-mono text-[11px] text-zinc-600">
                Glissez un fichier audio ou utilisez !play
              </p>
            </div>
          ) : (
            queue.map((track, idx) => {
              const badge = formatQualityBadge(track.quality, track.source);
              const lossless = isTrackLossless(track.quality);
              return (
                <div
                  key={track.id}
                  className="flex items-center gap-3 rounded-xl border border-white/[0.06] bg-[#0B0C10]/70 p-2.5 transition hover:border-white/[0.12]"
                >
                  <div className="relative flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-[#171A22]">
                    {track.cover_url ? (
                      <img
                        src={track.cover_url}
                        alt={track.title}
                        className="h-full w-full object-cover"
                      />
                    ) : (
                      <Music2 className="h-4 w-4 text-zinc-600" />
                    )}
                    <span className="absolute bottom-0.5 right-0.5 rounded bg-black/75 px-1 font-mono text-[9px] text-zinc-300">
                      {idx + 1}
                    </span>
                  </div>

                  <div className="min-w-0 flex-1">
                    <div className="truncate text-xs font-medium text-zinc-100">
                      {track.title}
                    </div>
                    <div className="mt-0.5 truncate text-[11px] text-zinc-400">
                      {track.artist} · {track.added_by_name}
                    </div>
                    <div className="mt-1 flex items-center gap-2">
                      <span
                        className={`rounded px-1.5 py-0.5 font-mono text-[9px] ${
                          lossless
                            ? "bg-amber-400/15 text-amber-300"
                            : "bg-white/[0.06] text-zinc-400"
                        }`}
                      >
                        {badge}
                      </span>
                      <span className="font-mono text-[10px] text-zinc-500">
                        {formatDuration(track.duration_ms)}
                      </span>
                    </div>
                  </div>
                </div>
              );
            })
          )}
        </div>
      )}
    </aside>
  );
}
