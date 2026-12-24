import { getVersion } from "@tauri-apps/api/app";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { errorText, t } from "../lib/i18n";
import { apiOpenPage, type Page } from "../lib/tauri";
import { X } from "./icons";

type OpenPage = (page: Page) => void;

function PageLink({
  page,
  onOpen,
  children,
}: {
  page: Page;
  onOpen: OpenPage;
  children: ReactNode;
}) {
  return (
    <a
      href={`#${page}`}
      onClick={(e) => {
        e.preventDefault();
        onOpen(page);
      }}
      // Le clic du milieu ouvrirait une deuxième fenêtre de l'app.
      onAuxClick={(e) => e.preventDefault()}
      className="text-indigo-300 underline underline-offset-2 hover:text-white"
    >
      {children}
    </a>
  );
}

/** Texte où `[libellé](page)` devient un lien. */
function Paragraph({ text, onOpen }: { text: string; onOpen: OpenPage }) {
  // Avec deux groupes, `split` rend tour à tour : texte, libellé, page, texte...
  const parts = text.split(/\[([^\]]+)\]\((\w+)\)/);
  return (
    <p>
      {parts.map((part, i) => {
        if (i % 3 === 2) return null;
        if (i % 3 === 0) return part;
        return (
          <PageLink key={i} page={parts[i + 1] as Page} onOpen={onOpen}>
            {part}
          </PageLink>
        );
      })}
    </p>
  );
}

function Heading({ children }: { children: string }) {
  return (
    <h3 className="pt-2 text-sm font-semibold text-white first:pt-0">
      {children}
    </h3>
  );
}

function CreditsDialog({ onClose }: { onClose: () => void }) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [version, setVersion] = useState("");
  // Affichée ici : le bandeau habituel resterait caché derrière la fenêtre.
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    dialog?.showModal();
    dialog?.focus();
    void getVersion()
      .then(setVersion)
      .catch(() => {});
    return () => dialog?.close();
  }, []);

  const openPage = async (page: Page) => {
    try {
      await apiOpenPage(page);
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
  };

  return (
    <dialog
      ref={dialogRef}
      tabIndex={-1}
      aria-labelledby="credits-title"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      className="credits m-auto max-h-[calc(100vh-1rem)] w-[calc(100vw-1rem)] max-w-lg overflow-y-auto rounded-2xl border border-white/[0.1] bg-panel text-zinc-100 shadow-2xl outline-none backdrop:bg-black/70"
    >
      <div className="sticky top-0">
        <div className="dialog-head flex items-center justify-between border-b border-white/[0.08] bg-panel px-4 py-2.5">
          <h2 id="credits-title" className="text-sm font-semibold text-white">
            Your music sucks {version}
          </h2>
          <button
            type="button"
            onClick={onClose}
            aria-label={t("Fermer")}
            className="cursor-pointer rounded-md p-1 text-zinc-400 transition hover:bg-white/[0.06] hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        {error && (
          <p
            role="alert"
            className="border-b border-white/[0.08] bg-panel px-4 py-2 text-xs break-words text-rose-300 select-text"
          >
            {error}
          </p>
        )}
      </div>

      <div className="space-y-2 p-4 text-[13px] leading-relaxed text-zinc-300">
        <Heading>{t("À propos de cette app")}</Heading>
        <p>
          {t(
            "Cette app est « vibe-codée » : nous ne sommes pas développeurs professionnels, et elle a été construite avec l'aide de l'IA. Attendez-vous à quelques imperfections !",
          )}
        </p>

        <Heading>{t("Un bug, une idée ?")}</Heading>
        <Paragraph
          onOpen={(page) => void openPage(page)}
          text={t(
            "[Ouvrez une issue sur GitHub](issues) (un compte gratuit suffit). Vérifiez d'abord que personne ne l'a déjà signalé, puis dites-nous ce que vous avez fait, ce qui s'est passé, votre système (Windows, macOS ou Linux) et la version de l'app.",
          )}
        />

        <Heading>{t("Envie de corriger vous-même ?")}</Heading>
        <Paragraph
          onOpen={(page) => void openPage(page)}
          text={t(
            "Faites un fork du [dépôt](repository), votre modification sur une nouvelle branche, puis ouvrez une [pull request](pull_requests) vers « main » en expliquant ce qu'elle change.",
          )}
        />

        <Heading>{t("Crédits")}</Heading>
        <Paragraph
          onOpen={(page) => void openPage(page)}
          text={t(
            "Le thème Moderne s'inspire de près de KDE Plasma, et le thème Rétro de Konsole, son terminal. Tout le mérite des designs d'origine revient à la communauté KDE, qui en fait des logiciels libres. Si l'allure de cette app vous plaît, essayez les originaux sur [kde.org](kde), et soutenez-les si vous le pouvez.",
          )}
        />
        <p>{t("Ce projet n'est ni affilié à KDE, ni approuvé par KDE.")}</p>
      </div>
    </dialog>
  );
}

/** Lien discret en bas de l'accueil, et la fenêtre qu'il ouvre. */
export function Credits() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="mt-auto shrink-0 cursor-pointer px-2 pt-6 text-small text-zinc-500 hover:text-white hover:underline"
      >
        {t("Crédits")}
      </button>
      {open && <CreditsDialog onClose={() => setOpen(false)} />}
    </>
  );
}
