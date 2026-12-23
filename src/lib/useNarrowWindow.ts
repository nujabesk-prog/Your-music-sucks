import { useSyncExternalStore } from "react";

/** Même seuil que les classes `max-[960px]:` : en dessous, le panneau de droite se replie. */
const query = window.matchMedia("(width < 960px)");

function subscribe(onChange: () => void) {
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}

export function useNarrowWindow(): boolean {
  return useSyncExternalStore(subscribe, () => query.matches);
}
