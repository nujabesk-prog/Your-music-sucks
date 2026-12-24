import { commandHelp } from "../lib/commands";
import { t } from "../lib/i18n";
import { Heading, InfoDialog, Paragraph } from "./InfoDialog";

/** Comment envoyer le son d'un logiciel, selon le système de cet ordinateur. */
function softwareInputHelp(): string {
  if (navigator.userAgent.includes("Windows")) {
    return t(
      "Ableton ou un autre logiciel : choisissez l'entrée « Son de l'ordinateur ». Tout ce que joue l'ordinateur part alors dans le salon, notifications comprises. Un logiciel réglé en ASIO n'est pas entendu : réglez-le sur MME/DirectX ou WASAPI.",
    );
  }
  if (navigator.userAgent.includes("Mac")) {
    return t(
      "Ableton ou un autre logiciel : installez un câble audio virtuel comme BlackHole, envoyez-y le son du logiciel, puis choisissez-le comme entrée.",
    );
  }
  return t(
    "Ableton ou un autre logiciel : choisissez l'entrée « Son de l'ordinateur ». Tout ce que joue l'ordinateur part alors dans le salon, notifications comprises. Si elle manque dans la liste, installez pulseaudio-utils (libpulse sous Arch).",
  );
}

/** Mode d'emploi court, à parcourir vite. Le détail est dans le README. */
export function HelpDialog({ onClose }: { onClose: () => void }) {
  return (
    <InfoDialog title={t("Aide")} onClose={onClose}>
      <Heading>{t("Créer ou rejoindre un salon")}</Heading>
      <p>
        {t(
          "À l'accueil, choisissez un pseudo et un nom de salon, puis cliquez sur « Ouvrir en Privé ». Dans le salon, « Copier le ticket » donne un code court à envoyer à vos amis.",
        )}
      </p>
      <p>
        {t(
          "Pour rejoindre un salon, collez son ticket dans « Rejoindre avec un ticket ». Tout le monde doit avoir la même version de l'app.",
        )}
      </p>

      <Heading>{t("Ajouter de la musique")}</Heading>
      <p>
        {t(
          "Glissez un fichier audio dans la fenêtre : il est envoyé sans perte de qualité. Ou tapez !play dans le chat, suivi d'un lien YouTube, SoundCloud ou Spotify, ou d'une recherche.",
        )}
      </p>
      <p>
        {t(
          "Les morceaux reçus sont effacés quand vous quittez le salon. Pour en garder un, cliquez sur « Enregistrer » ; pour tous les garder, activez « Garder les morceaux joués » dans les réglages.",
        )}
      </p>

      <Heading>{t("Queue")}</Heading>
      <p>
        {t(
          "L'hôte choisit l'ordre de passage dans l'onglet « Queue » : « Chacun son tour » (un morceau par personne) ou « Libre » (ordre d'ajout, que l'hôte peut changer). Vous pouvez retirer vos morceaux, et l'hôte tous.",
        )}
      </p>

      <Heading>{t("Commandes du chat")}</Heading>
      <dl className="space-y-1">
        {commandHelp().map((line) => {
          // Le glisser-déposer n'est pas une commande : il est expliqué plus haut.
          if (!line.startsWith("!")) return null;
          const [command, effect] = line.split(" — ", 2);
          return (
            <div key={command}>
              <dt className="inline font-mono text-xs text-white">{command}</dt>
              <dd className="inline"> — {effect}</dd>
            </div>
          );
        })}
      </dl>

      <Heading>{t("Entrée et sortie son")}</Heading>
      <p>
        {t(
          "Dans un salon, les boutons « Entrée » et « Sortie », en haut, ouvrent ces réglages. La sortie est ce que vous entendez. L'entrée est ce que le salon entend pendant vos lives, et seulement à ce moment-là.",
        )}
      </p>
      <p>
        {t(
          "Guitare ou micro : choisissez la prise où il est branché, « Prise 1 » ou « Prise 2 », et le son sortira des deux côtés. Synthé en stéréo : « Prises 1 et 2 ».",
        )}
      </p>
      <p>{softwareInputHelp()}</p>
      <p>
        {t(
          "« M'entendre » vous fait entendre votre entrée pendant un test ou un live. Avec un micro, mettez un casque pour éviter le sifflement.",
        )}
      </p>

      <Heading>{t("Jouer en live")}</Heading>
      <p>
        {t(
          "Réglez votre entrée et vérifiez-la avec « Tester le niveau » : le salon n'entend rien. Tapez ensuite !live pour prendre un tour dans la queue, ou !live --20 pour avoir 20 secondes de préparation quand il arrive.",
        )}
      </p>
      <p>
        {t(
          "Tapez !endlive pour finir. Le live s'arrête aussi après 60 secondes sans son.",
        )}
      </p>
      <Paragraph
        text={t("Le mode d'emploi complet est [sur GitHub](repository).")}
      />
    </InfoDialog>
  );
}
