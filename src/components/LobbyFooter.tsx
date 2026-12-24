import { useState } from "react";
import { t } from "../lib/i18n";
import { CreditsDialog } from "./CreditsDialog";
import { HelpDialog } from "./HelpDialog";

const LINK_CLASS =
  "cursor-pointer px-2 text-small text-zinc-500 hover:text-white hover:underline";

/** Liens discrets en bas de l'accueil. */
export function LobbyFooter() {
  const [open, setOpen] = useState<"help" | "credits" | null>(null);
  const close = () => setOpen(null);
  return (
    <footer className="mt-auto flex shrink-0 gap-2 pt-6">
      <button
        type="button"
        onClick={() => setOpen("help")}
        className={LINK_CLASS}
      >
        {t("Aide")}
      </button>
      <button
        type="button"
        onClick={() => setOpen("credits")}
        className={LINK_CLASS}
      >
        {t("Crédits")}
      </button>
      {open === "help" && <HelpDialog onClose={close} />}
      {open === "credits" && <CreditsDialog onClose={close} />}
    </footer>
  );
}
