import { useEffect, useState } from "react";
import { useRoomStore } from "../store/useRoomStore";
import type { Track } from "../types/room";

interface CurrentLive {
  track: Track;
  /** L'utilisateur est la personne en live. */
  isOwn: boolean;
  /** L'hôte et la personne en live peuvent l'arrêter. */
  canEnd: boolean;
  /** Secondes avant le début, 0 une fois en direct, `null` si l'hôte ne l'a pas encore lancé. */
  startsIn: number | null;
}

/** Live en cours ou sur le point de commencer. Ne redessine chaque seconde qu'avant le début. */
export function useLive(): CurrentLive | null {
  const room = useRoomStore((s) => s.room);
  const anchorMs = useRoomStore((s) => s.positionAnchorMs);
  const syncedAt = useRoomStore((s) => s.positionSyncedAt);
  const [, redraw] = useState(0);

  const track = room?.playback.current_track;
  const isScheduled = room?.playback.status === "playing";
  // Avant le début, la position est négative.
  const remainingMs = Math.max(0, syncedAt - anchorMs - performance.now());
  const isCounting = Boolean(track?.live) && isScheduled && remainingMs > 0;

  useEffect(() => {
    if (!isCounting) return;
    const timer = window.setTimeout(
      () => redraw((n) => n + 1),
      remainingMs % 1000 || 1000,
    );
    return () => window.clearTimeout(timer);
  });

  if (!room || !track?.live) return null;
  const isOwn = track.added_by === room.local_peer_id;
  return {
    track,
    isOwn,
    canEnd: isOwn || room.is_host,
    startsIn: isScheduled ? Math.ceil(remainingMs / 1000) : null,
  };
}
