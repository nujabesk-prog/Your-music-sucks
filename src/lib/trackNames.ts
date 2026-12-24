import { useEffect } from "react";
import { tExact } from "./i18n";
import { apiGetShownNames, onLastfmStatus } from "./tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { Track } from "../types/room";

interface ShownTrack {
  title: string;
  artist: string;
  /** Titre et artiste d'origine, à montrer au survol. */
  original: string;
}

/** Donne le nom à afficher d'un morceau : nettoyé s'il a pu être lu, sinon celui d'origine. */
export function useShownNames(): (track: Track) => ShownTrack {
  const names = useRoomStore((s) => s.trackNames);
  return (track) => {
    const artist = tExact(track.artist);
    return {
      title: track.title,
      artist,
      ...names[track.id],
      original: `${track.title}\n${artist}`,
    };
  };
}

/** Lit une seule fois le nom de chaque morceau du salon. À monter une fois dans l'app. */
export function useTrackNamesSync() {
  const room = useRoomStore((s) => s.room);

  useEffect(() => {
    if (!room) return;
    const { trackNames, addTrackNames } = useRoomStore.getState();
    const { current_track: current } = room.playback;
    const unread = [...(current ? [current] : []), ...room.queue].filter(
      (track) => !Object.hasOwn(trackNames, track.id),
    );
    if (unread.length === 0) return;
    void apiGetShownNames(unread)
      .then((names) =>
        addTrackNames(
          Object.fromEntries(unread.map(({ id }, i) => [id, names[i]])),
        ),
      )
      .catch(() => {});
  }, [room]);

  // Pour last.fm, MusicBrainz a pu remettre l'artiste et le titre dans le bon ordre.
  useEffect(
    () =>
      onLastfmStatus(({ current }) => {
        if (!current?.artist) return;
        const { track_id: id, title, artist } = current;
        const { trackNames, correctTrackName } = useRoomStore.getState();
        const shown = trackNames[id];
        if (shown?.title !== title || shown.artist !== artist) {
          correctTrackName(id, { title, artist });
        }
      }),
    [],
  );
}
