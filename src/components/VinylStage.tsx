import { useIsRetro } from "../lib/theme";
import { ModernStage } from "./ModernStage";
import { RetroStage } from "./RetroStage";

export function VinylStage() {
  return useIsRetro() ? <RetroStage /> : <ModernStage />;
}
