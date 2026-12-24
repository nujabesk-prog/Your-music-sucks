import {
  useEffect,
  useRef,
  useState,
  type ComponentType,
  type FormEvent,
} from "react";
import {
  ArrowUp,
  Drive,
  Folder as FolderIcon,
  FolderOpen,
  Home,
  Pin,
  Unpin,
  X,
} from "./icons";
import { errorText, t } from "../lib/i18n";
import {
  apiCreateFolder,
  apiListFolders,
  apiListPlaces,
  apiUpdateUserSettings,
  openSystemFolderDialog,
} from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { FolderListing, FolderRequest, Place } from "../types/room";

const PLACE_LABELS = {
  home: "Dossier personnel",
  music: "Musique",
  downloads: "Téléchargements",
  documents: "Documents",
  desktop: "Bureau",
} as const;

const FIELD_CLASS =
  "min-w-0 flex-1 rounded-md border border-white/[0.08] bg-ground px-2.5 py-1 text-xs text-white placeholder-zinc-600 outline-none";
const BUTTON_CLASS =
  "btn shrink-0 cursor-pointer whitespace-nowrap rounded-md border border-white/[0.08] px-3 py-1.5 text-xs text-zinc-200 hover:text-white disabled:cursor-not-allowed disabled:opacity-50";
const ICON_BUTTON_CLASS =
  "shrink-0 cursor-pointer rounded-md p-1.5 text-zinc-400 hover:bg-white/[0.06] hover:text-white disabled:cursor-not-allowed disabled:opacity-40";

/** Dernière partie d'un chemin Unix ou Windows ; le chemin entier pour une racine. */
function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

function SidebarItem({
  icon: Icon,
  label,
  path,
  current,
  onOpen,
  onUnpin,
}: {
  icon: ComponentType<{ className?: string }>;
  label: string;
  path: string;
  current: boolean;
  onOpen: (path: string) => void;
  onUnpin?: () => void;
}) {
  return (
    <li
      className={`folder-row flex items-center rounded-md ${current ? "bg-white/[0.1]" : ""}`}
    >
      <button
        type="button"
        onClick={() => onOpen(path)}
        title={path}
        aria-current={current || undefined}
        className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 px-2 py-1 text-left text-xs text-zinc-200 hover:text-white"
      >
        <Icon className="h-4 w-4 shrink-0 text-zinc-400" />
        <span className="truncate">{label}</span>
      </button>
      {onUnpin && (
        <button
          type="button"
          onClick={onUnpin}
          title={t("Détacher {folder}", { folder: label })}
          aria-label={t("Détacher {folder}", { folder: label })}
          className={ICON_BUTTON_CLASS}
        >
          <X className="h-3.5 w-3.5" />
        </button>
      )}
    </li>
  );
}

function FolderDialog({ request }: { request: FolderRequest }) {
  const pinned = useRoomStore((s) => s.settings.pinned_folders);
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [places, setPlaces] = useState<Place[]>([]);
  const [typedPath, setTypedPath] = useState("");
  /** Nom saisi pour un nouveau dossier ; `null` tant que le champ est fermé. */
  const [newName, setNewName] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  /** Numéro de la dernière ouverture demandée : une réponse plus ancienne est ignorée. */
  const lastOpen = useRef(0);

  /** Affiche un dossier et retourne son chemin, ou `null` s'il ne s'ouvre pas. */
  const openFolder = async (path: string | null): Promise<string | null> => {
    const id = ++lastOpen.current;
    try {
      const next = await apiListFolders(path);
      if (id !== lastOpen.current) return null;
      setListing(next);
      setTypedPath(next.path);
      setNewName(null);
      setError(null);
      listRef.current?.scrollTo(0, 0);
      return next.path;
    } catch (err) {
      if (id !== lastOpen.current) return null;
      // Dossier enregistré disparu (disque débranché) : on part de l'emplacement par défaut.
      if (path !== null && path === request.start && !listing) {
        return openFolder(null);
      }
      setError(errorText(err));
      return null;
    }
  };

  useEffect(() => {
    const dialog = dialogRef.current;
    dialog?.showModal();
    dialog?.focus();
    void openFolder(request.start);
    void apiListPlaces()
      .then(setPlaces)
      .catch(() => {});
    return () => dialog?.close();
    // Une seule fois par demande : le parent remonte ce composant à chaque nouvelle demande.
  }, []);

  const finish = (folder: string | null) => {
    useRoomStore.getState().setFolderRequest(null);
    request.resolve(folder);
  };

  /** Un chemin saisi mais pas encore ouvert compte : il est vérifié, puis choisi. */
  const chooseFolder = async () => {
    if (!listing) return;
    const folder =
      typedPath === listing.path ? listing.path : await openFolder(typedPath);
    if (folder) finish(folder);
  };

  const togglePin = async (path: string) => {
    const { settings, setSettings } = useRoomStore.getState();
    const pinned_folders = settings.pinned_folders.includes(path)
      ? settings.pinned_folders.filter((folder) => folder !== path)
      : [...settings.pinned_folders, path];
    try {
      setSettings(await apiUpdateUserSettings({ ...settings, pinned_folders }));
    } catch (err) {
      setError(errorText(err));
    }
  };

  const createFolder = async (e: FormEvent) => {
    e.preventDefault();
    if (!listing || !newName?.trim()) return;
    try {
      await openFolder(await apiCreateFolder(listing.path, newName));
    } catch (err) {
      setError(errorText(err));
    }
  };

  const useSystemDialog = async () => {
    try {
      const folder = await openSystemFolderDialog();
      if (folder) finish(folder);
    } catch (err) {
      setError(errorText(err));
    }
  };

  const pinButton = (path: string) => {
    const isPinned = pinned.includes(path);
    const label = t(isPinned ? "Détacher {folder}" : "Épingler {folder}", {
      folder: folderName(path),
    });
    const Icon = isPinned ? Unpin : Pin;
    return (
      <button
        type="button"
        onClick={() => void togglePin(path)}
        title={label}
        aria-label={label}
        className={`${ICON_BUTTON_CLASS} ${isPinned ? "text-white" : ""}`}
      >
        <Icon className="h-4 w-4" />
      </button>
    );
  };

  return (
    <dialog
      ref={dialogRef}
      tabIndex={-1}
      aria-labelledby="folder-picker-title"
      onCancel={(e) => {
        e.preventDefault();
        finish(null);
      }}
      className="folder-picker m-auto h-[min(560px,calc(100vh-1rem))] w-[calc(100vw-1rem)] max-w-3xl flex-col overflow-hidden rounded-2xl border border-white/[0.1] bg-panel text-zinc-100 shadow-2xl outline-none backdrop:bg-black/70"
    >
      <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] px-4 py-2.5">
        <h2
          id="folder-picker-title"
          className="flex items-center gap-2 text-sm font-semibold text-white"
        >
          <FolderOpen className="h-4 w-4 text-zinc-400" />
          {t("Choisir un dossier")}
        </h2>
        <button
          type="button"
          onClick={() => finish(null)}
          aria-label={t("Annuler le choix")}
          className={ICON_BUTTON_CLASS}
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <div className="folder-body flex min-h-0 flex-1">
        <nav className="folder-sidebar w-52 shrink-0 overflow-y-auto border-r border-white/[0.08] p-2">
          <h3 className="px-2 py-1 text-small font-semibold text-zinc-400">
            {t("Épinglés")}
          </h3>
          {pinned.length === 0 && (
            <p className="px-2 py-1 text-small text-zinc-500">
              {t("Aucun dossier épinglé")}
            </p>
          )}
          <ul>
            {pinned.map((path) => (
              <SidebarItem
                key={path}
                icon={FolderIcon}
                label={folderName(path)}
                path={path}
                current={listing?.path === path}
                onOpen={(folder) => void openFolder(folder)}
                onUnpin={() => void togglePin(path)}
              />
            ))}
          </ul>
          <h3 className="mt-2 px-2 py-1 text-small font-semibold text-zinc-400">
            {t("Emplacements")}
          </h3>
          <ul>
            {places.map(({ kind, name, path }) => (
              <SidebarItem
                key={path}
                icon={
                  kind === "home" ? Home : kind === "drive" ? Drive : FolderIcon
                }
                label={kind === "drive" ? name : t(PLACE_LABELS[kind])}
                path={path}
                current={listing?.path === path}
                onOpen={(folder) => void openFolder(folder)}
              />
            ))}
          </ul>
        </nav>

        <div className="folder-main flex min-h-0 min-w-0 flex-1 flex-col">
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void openFolder(typedPath);
            }}
            className="flex shrink-0 items-center gap-1.5 border-b border-white/[0.08] p-2"
          >
            <button
              type="button"
              disabled={!listing?.parent}
              onClick={() => listing && void openFolder(listing.parent)}
              title={t("Dossier parent")}
              aria-label={t("Dossier parent")}
              className={ICON_BUTTON_CLASS}
            >
              <ArrowUp className="h-4 w-4" />
            </button>
            <input
              type="text"
              value={typedPath}
              onChange={(e) => setTypedPath(e.target.value)}
              aria-label={t("Chemin du dossier")}
              spellCheck={false}
              className={FIELD_CLASS}
            />
            {listing && pinButton(listing.path)}
          </form>

          {error && (
            <p
              role="alert"
              className="shrink-0 border-b border-white/[0.08] px-4 py-2 text-xs text-rose-300"
            >
              {error}
            </p>
          )}

          <div ref={listRef} className="folder-list min-h-0 flex-1 overflow-y-auto">
            {listing?.folders.length === 0 && (
              <p className="p-4 text-xs text-zinc-500">
                {t("Aucun sous-dossier")}
              </p>
            )}
            <ul>
              {listing?.folders.map(({ name, path }) => (
                <li
                  key={path}
                  className="folder-row flex items-center border-b border-white/[0.08] pr-2"
                >
                  <button
                    type="button"
                    onClick={() => void openFolder(path)}
                    className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 py-1.5 pl-4 text-left text-xs text-zinc-100"
                  >
                    <FolderIcon className="h-4 w-4 shrink-0 text-zinc-400" />
                    <span className="truncate">{name}</span>
                  </button>
                  {pinButton(path)}
                </li>
              ))}
            </ul>
            {listing?.truncated && (
              <p className="p-4 text-small text-zinc-500">
                {t(
                  "Seuls les 1000 premiers dossiers sont affichés. Saisissez le chemin pour ouvrir les autres.",
                )}
              </p>
            )}
          </div>

          {newName !== null && (
            <form
              onSubmit={(e) => void createFolder(e)}
              className="flex shrink-0 gap-1.5 border-t border-white/[0.08] p-2"
            >
              <input
                type="text"
                autoFocus
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                placeholder={t("Nom du nouveau dossier")}
                aria-label={t("Nom du nouveau dossier")}
                className={FIELD_CLASS}
              />
              <button
                type="submit"
                disabled={!newName.trim()}
                className={BUTTON_CLASS}
              >
                {t("Créer")}
              </button>
            </form>
          )}
        </div>
      </div>

      <div className="folder-actions flex shrink-0 flex-wrap items-center gap-2 border-t border-white/[0.08] bg-panel px-4 py-2.5">
        <button
          type="button"
          disabled={!listing}
          aria-expanded={newName !== null}
          onClick={() => setNewName(newName === null ? "" : null)}
          className={BUTTON_CLASS}
        >
          {t("Nouveau dossier")}
        </button>
        <button
          type="button"
          onClick={() => void useSystemDialog()}
          className="cursor-pointer whitespace-nowrap px-1 text-xs text-zinc-400 underline hover:text-white"
        >
          {t("Fenêtre du système")}
        </button>
        <div className="ml-auto flex gap-2">
          <button
            type="button"
            onClick={() => finish(null)}
            className={BUTTON_CLASS}
          >
            {t("Annuler le choix")}
          </button>
          <button
            type="button"
            disabled={!listing}
            onClick={() => void chooseFolder()}
            className={`btn-primary ${BUTTON_CLASS}`}
          >
            {t("Choisir ce dossier")}
          </button>
        </div>
      </div>
    </dialog>
  );
}

/** Choix d'un dossier, dans le thème de l'application. S'ouvre avec `setFolderRequest`. */
export function FolderPicker() {
  const request = useRoomStore((s) => s.folderRequest);
  return request && <FolderDialog request={request} />;
}
