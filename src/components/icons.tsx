import * as Octicons from "@primer/octicons-react";
import * as Lucide from "lucide-react";
import type { ComponentType } from "react";
import { useIsRetro } from "../lib/theme";

interface IconProps {
  className?: string;
  /** L'icône répète le libellé qu'elle accompagne : le thème rétro s'en passe. */
  decor?: boolean;
}

/**
 * Icônes de l'application : un dessin dans le thème moderne (Octicons, ou Lucide
 * quand Octicons n'a pas d'équivalent), quelques caractères
 * dans le thème rétro. Un texte vide retire l'icône partout où elle passe.
 */
function themed(Modern: ComponentType<{ className?: string }>, ascii: string) {
  return function Icon({ className = "", decor = false }: IconProps) {
    const retro = useIsRetro();
    if (!retro) return <Modern className={className} />;
    if (!ascii || decor) return null;
    return (
      <span aria-hidden="true" className={`ascii-icon ${className}`}>
        {ascii}
      </span>
    );
  };
}

// Boutons sans libellé
export const ArrowDown = themed(Octicons.ArrowDownIcon, "dn");
export const ArrowUp = themed(Octicons.ArrowUpIcon, "up");
export const Copy = themed(Octicons.CopyIcon, "cp");
export const Download = themed(Octicons.DownloadIcon, "dl");
export const Heart = themed(Octicons.HeartIcon, "+");
export const HeartFilled = themed(Octicons.HeartFillIcon, "<3");
export const LogOut = themed(Octicons.SignOutIcon, "exit");
export const Pause = themed(Lucide.Pause, "||");
export const Play = themed(Lucide.Play, "|>");
export const Replay = themed(Octicons.SyncIcon, "play");
export const Send = themed(Octicons.PaperAirplaneIcon, "<-'");
export const Shield = themed(Octicons.ShieldLockIcon, "[#]");
export const Sliders = themed(Octicons.GearIcon, "conf");
export const Trash2 = themed(Octicons.TrashIcon, "rm");
export const Volume2 = themed(Octicons.UnmuteIcon, "vol");
export const VolumeX = themed(Octicons.MuteIcon, "off");
export const X = themed(Octicons.XIcon, "[x]");

/** Dessiné dans tous les thèmes : aucun texte court ne dit « membres » clairement. */
export function Users({ className }: { className?: string }) {
  const Icon = useIsRetro() ? Lucide.Users : Octicons.PeopleIcon;
  return <Icon className={className} />;
}

// Repères
export const Folder = themed(Octicons.FileDirectoryFillIcon, "/");
export const Pin = themed(Octicons.PinIcon, "pin");
export const Unpin = themed(Octicons.PinSlashIcon, "[pin]");
export const Drive = themed(Lucide.HardDrive, "");
export const Home = themed(Octicons.HomeIcon, "");
export const Check = themed(Octicons.CheckIcon, "ok");
export const ChevronDown = themed(Octicons.ChevronDownIcon, "v");
export const Globe = themed(Octicons.GlobeIcon, "*");
export const Lock = themed(Octicons.LockIcon, "#");
export const SkipForward = themed(Lucide.SkipForward, ">>");
export const Speaker = themed(Lucide.Speaker, "out:");

// Décor
export const Bookmark = themed(Octicons.BookmarkIcon, "");
export const Disc3 = themed(Lucide.Disc3, "(o)");
export const FolderOpen = themed(Octicons.FileDirectoryOpenFillIcon, "");
export const FolderPlus = themed(Octicons.PlusIcon, "+");
export const HelpCircle = themed(Octicons.QuestionIcon, "");
export const History = themed(Octicons.HistoryIcon, "");
export const Info = themed(Octicons.InfoIcon, "");
export const Image = themed(Octicons.ImageIcon, "");
export const Languages = themed(Lucide.Languages, "");
export const Leaf = themed(Lucide.Leaf, "");
export const ListMusic = themed(Octicons.ListUnorderedIcon, "");
export const MessageSquare = themed(Octicons.CommentIcon, "");
export const Music2 = themed(Lucide.Music2, "");
export const Palette = themed(Octicons.PaintbrushIcon, "");
export const Plus = themed(Octicons.PlusIcon, "");
export const Radio = themed(Octicons.BroadcastIcon, "");
export const Terminal = themed(Octicons.TerminalIcon, "");
export const Ticket = themed(Octicons.KeyIcon, "");
export const UploadCloud = themed(Octicons.UploadIcon, "[+]");
export const User = themed(Octicons.PersonIcon, "");
