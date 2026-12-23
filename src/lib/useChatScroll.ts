import { useCallback, useLayoutEffect, useRef, useState } from "react";

/** Distance du bas, en pixels, sous laquelle on considère que le chat est lu jusqu'au bout. */
const BOTTOM_MARGIN = 40;

/**
 * Défilement du chat : suit les nouveaux messages quand on est en bas, ne bouge pas quand on
 * relit plus haut. `lastMessageId` signale l'arrivée d'un message, `visible` l'onglet affiché.
 */
export function useChatScroll(lastMessageId: string | undefined, visible: boolean) {
  const listRef = useRef<HTMLDivElement | null>(null);
  const following = useRef(true);
  /** Premier message visible et sa hauteur dans la liste, pour garder la lecture en place. */
  const anchor = useRef<{ node: HTMLElement; top: number } | null>(null);
  const [hasNew, setHasNew] = useState(false);

  const onScroll = useCallback(() => {
    const list = listRef.current;
    if (!list) return;
    following.current =
      list.scrollHeight - list.scrollTop - list.clientHeight <= BOTTOM_MARGIN;
    if (following.current) setHasNew(false);
    const node = Array.from(list.children).find(
      (child): child is HTMLElement =>
        child instanceof HTMLElement &&
        child.offsetTop + child.offsetHeight > list.scrollTop,
    );
    anchor.current = node ? { node, top: node.offsetTop } : null;
  }, []);

  const scrollToEnd = useCallback(() => {
    following.current = true;
    setHasNew(false);
    const list = listRef.current;
    if (list) list.scrollTop = list.scrollHeight;
  }, []);

  // Revenir sur l'onglet Chat montre les derniers messages.
  useLayoutEffect(() => {
    if (visible) scrollToEnd();
  }, [visible, scrollToEnd]);

  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list || !lastMessageId) return;
    if (following.current) {
      scrollToEnd();
      return;
    }
    setHasNew(true);
    // Les plus vieux messages sont retirés au-delà de la limite : on compense leur hauteur.
    const kept = anchor.current;
    if (kept?.node.isConnected) {
      list.scrollTop += kept.node.offsetTop - kept.top;
      kept.top = kept.node.offsetTop;
    }
  }, [lastMessageId, scrollToEnd]);

  return { listRef, hasNew, onScroll, scrollToEnd };
}
