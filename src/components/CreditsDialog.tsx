import { getVersion } from "@tauri-apps/api/app";
import { useEffect, useState } from "react";
import { t } from "../lib/i18n";
import { Heading, InfoDialog, Paragraph } from "./InfoDialog";

/** Présentation de l'app, signalement des bugs et crédits. */
export function CreditsDialog({ onClose }: { onClose: () => void }) {
  const [version, setVersion] = useState("");

  useEffect(() => {
    void getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);

  return (
    <InfoDialog title={`Your music sucks ${version}`} onClose={onClose}>
      <Heading>{t("À propos de cette app")}</Heading>
      <p>
        {t(
          "Cette app est « vibe-codée » : nous ne sommes pas développeurs professionnels, et elle a été construite avec l'aide de l'IA. Attendez-vous à quelques imperfections !",
        )}
      </p>

      <Heading>{t("Un bug, une idée ?")}</Heading>
      <Paragraph
        text={t(
          "[Ouvrez une issue sur GitHub](issues) (un compte gratuit suffit). Vérifiez d'abord que personne ne l'a déjà signalé, puis dites-nous ce que vous avez fait, ce qui s'est passé, votre système (Windows, macOS ou Linux) et la version de l'app.",
        )}
      />

      <Heading>{t("Envie de corriger vous-même ?")}</Heading>
      <Paragraph
        text={t(
          "Faites un fork du [dépôt](repository), votre modification sur une nouvelle branche, puis ouvrez une [pull request](pull_requests) vers « main » en expliquant ce qu'elle change.",
        )}
      />

      <Heading>{t("Crédits")}</Heading>
      <Paragraph
        text={t(
          "Le thème Moderne s'inspire de près de KDE Plasma, et le thème Rétro de Konsole, son terminal. Tout le mérite des designs d'origine revient à la communauté KDE, qui en fait des logiciels libres. Si l'allure de cette app vous plaît, essayez les originaux sur [kde.org](kde), et soutenez-les si vous le pouvez.",
        )}
      />
      <p>{t("Ce projet n'est ni affilié à KDE, ni approuvé par KDE.")}</p>

      <Heading>{t("Licences")}</Heading>
      <Paragraph
        text={t(
          "[Logiciel libre](license) sous licence AGPL-3.0, sans aucune garantie. © 2026 nujabesk-prog et Jouldi. L'app contient aussi [des bibliothèques et des polices](third_party_licenses) publiées sous leurs propres licences.",
        )}
      />
    </InfoDialog>
  );
}
