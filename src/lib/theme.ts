import { useRoomStore } from "../store/useRoomStore";
import type { Theme } from "../types/room";

/** Thèmes proposés dans les réglages. */
export const THEMES = [
  ["modern", "Moderne"],
  ["retro", "Rétro"],
] as const satisfies readonly (readonly [Theme, string])[];

export function useIsRetro(): boolean {
  return useRoomStore((s) => s.settings.theme === "retro");
}
