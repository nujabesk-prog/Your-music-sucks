import { t } from "../lib/i18n";
import { useIsRetro } from "../lib/theme";
import { useRoomStore } from "../store/useRoomStore";
import { ListMusic, MessageSquare } from "./icons";

const BUTTON =
  "flex h-8 min-w-8 cursor-pointer items-center justify-center gap-1 rounded-md border border-white/[0.08] px-1.5 text-[11px] text-zinc-300 transition hover:border-white/[0.16] hover:text-white aria-pressed:bg-white/[0.1]";

/** Accès au chat et à la queue quand la fenêtre est trop étroite pour les garder affichés. */
export function PanelToggles() {
  const retro = useIsRetro();
  const activeTab = useRoomStore((s) => s.activeTab);
  const panelOpen = useRoomStore((s) => s.panelOpen);
  const queueLength = useRoomStore((s) => s.room?.queue.length ?? 0);

  const toggle = (tab: "chat" | "queue") => {
    const store = useRoomStore.getState();
    store.setPanelOpen(!panelOpen || activeTab !== tab);
    store.setActiveTab(tab);
  };

  return (
    <div className="hidden gap-1.5 max-[960px]:flex">
      <button
        type="button"
        aria-pressed={panelOpen && activeTab === "chat"}
        aria-label={t("Chat")}
        title={t("Chat")}
        onClick={() => toggle("chat")}
        className={BUTTON}
      >
        <MessageSquare className="h-4 w-4" />
        {retro && <span>{t("Chat")}</span>}
      </button>
      <button
        type="button"
        aria-pressed={panelOpen && activeTab === "queue"}
        aria-label={t("Queue ({count} à venir)", { count: queueLength })}
        title={t("Queue ({count} à venir)", { count: queueLength })}
        onClick={() => toggle("queue")}
        className={BUTTON}
      >
        <ListMusic className="h-4 w-4" />
        {retro && <span>{t("Queue")}</span>}
        <span className="font-mono text-[10px]">{queueLength}</span>
      </button>
    </div>
  );
}
