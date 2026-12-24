import * as Lucide from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useIsRetro } from "../lib/theme";

interface IconProps {
  className?: string;
  /** L'icône répète le libellé qu'elle accompagne : le thème rétro s'en passe. */
  decor?: boolean;
}

/**
 * Icônes de l'application : un dessin au trait fin dans le thème moderne, quelques caractères
 * dans le thème rétro. Un texte vide retire l'icône partout où elle passe.
 */
function themed(Modern: LucideIcon, ascii: string) {
  return function Icon({ className = "", decor = false }: IconProps) {
    const retro = useIsRetro();
    if (!retro) return <Modern className={className} strokeWidth={1.5} />;
    if (!ascii || decor) return null;
    return (
      <span aria-hidden="true" className={`ascii-icon ${className}`}>
        {ascii}
      </span>
    );
  };
}

// Boutons sans libellé
export const ArrowDown = themed(Lucide.ArrowDown, "dn");
export const ArrowUp = themed(Lucide.ArrowUp, "up");
export const Copy = themed(Lucide.Copy, "cp");
export const Download = themed(Lucide.Download, "dl");
export const Heart = themed(Lucide.Heart, "+");
export const HeartFilled = themed(Lucide.Heart, "<3");
export const LogOut = themed(Lucide.LogOut, "exit");
export const Pause = themed(Lucide.Pause, "||");
export const Play = themed(Lucide.Play, "|>");
export const Replay = themed(Lucide.RotateCcw, "play");
export const Send = themed(Lucide.Send, "<-'");
export const Shield = themed(Lucide.Shield, "[#]");
export const Sliders = themed(Lucide.Settings, "conf");
export const Trash2 = themed(Lucide.Trash2, "rm");
export const Volume2 = themed(Lucide.Volume2, "vol");
export const VolumeX = themed(Lucide.VolumeX, "off");
export const X = themed(Lucide.X, "[x]");

/** Dessiné dans tous les thèmes : aucun texte court ne dit « membres » clairement. */
export function Users({ className }: { className?: string }) {
  return (
    <Lucide.Users className={className} strokeWidth={useIsRetro() ? 2 : 1.5} />
  );
}

// Repères
export const Folder = themed(Lucide.Folder, "/");
export const Pin = themed(Lucide.Pin, "pin");
export const Unpin = themed(Lucide.PinOff, "[pin]");
export const Drive = themed(Lucide.HardDrive, "");
export const Home = themed(Lucide.House, "");
export const Check = themed(Lucide.Check, "ok");
export const ChevronDown = themed(Lucide.ChevronDown, "v");
export const Globe = themed(Lucide.Globe, "*");
export const Lock = themed(Lucide.Lock, "#");
export const SkipForward = themed(Lucide.SkipForward, ">>");
export const Mic = themed(Lucide.Mic, "in");
export const Speaker = themed(Lucide.Speaker, "out");

// Décor
export const Bookmark = themed(Lucide.Bookmark, "");
export const Disc3 = themed(Lucide.Disc3, "(o)");
export const FolderOpen = themed(Lucide.FolderOpen, "");
export const FolderPlus = themed(Lucide.FolderPlus, "+");
export const HelpCircle = themed(Lucide.HelpCircle, "");
export const History = themed(Lucide.History, "");
export const Info = themed(Lucide.Info, "");
export const Image = themed(Lucide.Image, "");
export const Languages = themed(Lucide.Languages, "");
export const Leaf = themed(Lucide.Leaf, "");
export const ListMusic = themed(Lucide.ListMusic, "");
export const MessageSquare = themed(Lucide.MessageSquare, "");
export const Music2 = themed(Lucide.Music2, "");
export const Palette = themed(Lucide.Palette, "");
export const Plus = themed(Lucide.Plus, "");
export const Radio = themed(Lucide.Radio, "");
export const Terminal = themed(Lucide.Terminal, "");
export const Ticket = themed(Lucide.Ticket, "");
export const UploadCloud = themed(Lucide.UploadCloud, "[+]");
export const User = themed(Lucide.User, "");
