import {
  createContext,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { errorText, t } from "../lib/i18n";
import { apiOpenPage, type Page } from "../lib/tauri";
import { X } from "./icons";

/** Ouvre une page depuis la fenêtre, qui affiche l'erreur éventuelle. */
const OpenPage = createContext<(page: Page) => void>(() => {});

function PageLink({ page, children }: { page: Page; children: ReactNode }) {
  const openPage = useContext(OpenPage);
  return (
    <a
      href={`#${page}`}
      onClick={(e) => {
        e.preventDefault();
        openPage(page);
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
export function Paragraph({ text }: { text: string }) {
  // Avec deux groupes, `split` rend tour à tour : texte, libellé, page, texte...
  const parts = text.split(/\[([^\]]+)\]\((\w+)\)/);
  return (
    <p>
      {parts.map((part, i) => {
        if (i % 3 === 2) return null;
        if (i % 3 === 0) return part;
        return (
          <PageLink key={i} page={parts[i + 1] as Page}>
            {part}
          </PageLink>
        );
      })}
    </p>
  );
}

export function Heading({ children }: { children: string }) {
  return (
    <h3 className="pt-2 text-sm font-semibold text-white first:pt-0">
      {children}
    </h3>
  );
}

/** Fenêtre de lecture : un titre, des paragraphes et des liens. Échap la ferme. */
export function InfoDialog({
  title,
  onClose,
  children,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  // Affichée ici : le bandeau habituel resterait caché derrière la fenêtre.
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    dialog?.showModal();
    dialog?.focus();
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
      aria-labelledby="info-title"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      className="info-dialog m-auto max-h-[calc(100vh-1rem)] w-[calc(100vw-1rem)] max-w-lg overflow-y-auto rounded-2xl border border-white/[0.1] bg-panel text-zinc-100 shadow-2xl outline-none backdrop:bg-black/70"
    >
      <div className="sticky top-0">
        <div className="dialog-head flex items-center justify-between border-b border-white/[0.08] bg-panel px-4 py-2.5">
          <h2 id="info-title" className="text-sm font-semibold text-white">
            {title}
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
        <OpenPage value={(page) => void openPage(page)}>{children}</OpenPage>
      </div>
    </dialog>
  );
}
