import { useEffect, useState } from "react";
import { sanitizeCoverUrl } from "./coverUrl";
import { apiGetTrackCover } from "./tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { Track } from "../types/room";

/**
 * Résout la source d'image à afficher pour un morceau selon l'ordre de priorité :
 * 1. Pochette locale validée (Object URL révoqué au changement de morceau / démontage)
 * 2. URL distante HTTPS validée via `sanitizeCoverUrl`
 * 3. `null` (visuel vinyle par défaut)
 */
export function useTrackCover(track: Track | null | undefined): string | null {
  const trackId = track?.id ?? null;
  const coverHash = track?.cover_hash ?? null;
  const trackSource = track?.source ?? null;
  const coverVersion = useRoomStore((s) =>
    trackId ? (s.coverReadyVersions[trackId] ?? 0) : 0,
  );

  const [localUrl, setLocalUrl] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    let activeObjectUrl: string | null = null;

    if (!trackId || (trackSource !== "local_file" && !coverHash)) {
      setLocalUrl(null);
      return;
    }

    void apiGetTrackCover(trackId).then((blob) => {
      if (cancelled || !blob) {
        if (!cancelled) {
          setLocalUrl(null);
        }
        return;
      }
      const nextUrl = URL.createObjectURL(blob);
      activeObjectUrl = nextUrl;
      setLocalUrl(nextUrl);
    });

    return () => {
      cancelled = true;
      if (activeObjectUrl) {
        URL.revokeObjectURL(activeObjectUrl);
        activeObjectUrl = null;
      }
    };
  }, [trackId, coverHash, trackSource, coverVersion]);

  if (localUrl) {
    return localUrl;
  }

  return sanitizeCoverUrl(track?.cover_url);
}
