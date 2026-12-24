import { t } from "../lib/i18n";
import type { useLive } from "../lib/useLive";

/** État du live sur la platine : compte à rebours, puis « En direct ». */
export function LiveStatus({
  live,
}: {
  live: NonNullable<ReturnType<typeof useLive>>;
}) {
  const { startsIn, isOwn, track } = live;
  if (startsIn === null) return t("Préparation du live…");
  const name = track.added_by_name;
  if (startsIn > 0) {
    return isOwn
      ? t("Votre live commence dans {count} s", { count: startsIn })
      : t("{name} en live dans {count} s", { name, count: startsIn });
  }
  return (
    <span className="on-air">
      {isOwn
        ? t("Vous êtes en direct")
        : t("En direct : {name}", { name })}
    </span>
  );
}
