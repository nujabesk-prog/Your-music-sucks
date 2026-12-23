import { useRoomStore } from "../store/useRoomStore";
import type { Language } from "../types/room";
import { backendEn, interfaceEn } from "./en";

/** Langue choisie dans les réglages, sinon celle du système. */
export function currentLanguage(): Language {
  return (
    useRoomStore.getState().settings.language ??
    (navigator.language.toLowerCase().startsWith("fr") ? "fr" : "en")
  );
}

function fill(
  template: string,
  values: Record<string, string | number>,
): string {
  return template.replace(/\{(\w+)\}/g, (raw, name: string) =>
    String(values[name] ?? raw),
  );
}

/** Traduit un texte de l'interface, désigné par sa version française. */
export function t(
  text: keyof typeof interfaceEn,
  values: Record<string, string | number> = {},
): string {
  return fill(currentLanguage() === "en" ? interfaceEn[text] : text, values);
}

// « Ajouté : {title} » devient une expression régulière qui retrouve les valeurs insérées.
const backendPatterns = Object.entries(backendEn)
  .filter(([source]) => source.includes("{"))
  .map(([source, target]) => {
    const pattern = source
      .replace(/[.*+?^$()|[\]\\]/g, "\\$&")
      .replace(/\{(\w+)\}/g, "(?<$1>.+)");
    return { regex: new RegExp(`^${pattern}$`, "su"), target };
  });

/** Valeurs insérées qui sont elles-mêmes des textes de Rust ; les autres sont des données. */
const TRANSLATED_VALUES = ["err", "artist"];

/** Traduit un texte venu de Rust. Un texte inconnu est rendu tel quel. */
export function tBackend(text: string): string {
  if (currentLanguage() !== "en") return text;
  if (Object.hasOwn(backendEn, text)) return backendEn[text];
  for (const { regex, target } of backendPatterns) {
    const values = regex.exec(text)?.groups;
    if (!values) continue;
    for (const name of TRANSLATED_VALUES) {
      if (values[name]) values[name] = tExact(values[name]);
    }
    return fill(target, values);
  }
  return text;
}

/** Comme `tBackend`, sans les modèles : pour une donnée qui peut contenir n'importe quoi. */
export function tExact(text: string): string {
  return currentLanguage() === "en" && Object.hasOwn(backendEn, text)
    ? backendEn[text]
    : text;
}

/** Message d'une erreur à montrer à l'utilisateur. */
export function errorText(err: unknown): string {
  return tBackend(err instanceof Error ? err.message : String(err));
}
