/**
 * Traductions anglaises. La clé est le texte français, qui reste la langue du code.
 * Une clé absente s'affiche en français ; `{x}` marque une valeur insérée.
 */

/** Textes écrits dans l'interface : `t()` refuse à la compilation une clé absente d'ici. */
export const interfaceEn = {
  // Aide
  "Aide":
    "Help",
  "Créer ou rejoindre un salon":
    "Create or join a room",
  "À l'accueil, choisissez un pseudo et un nom de salon, puis cliquez sur « Ouvrir en Privé ». Dans le salon, « Copier le ticket » donne un code court à envoyer à vos amis.":
    "On the home screen, pick a nickname and a room name, then click “Open as private”. In the room, “Copy ticket” gives you a short code to send to your friends.",
  "Pour rejoindre un salon, collez son ticket dans « Rejoindre avec un ticket ». Tout le monde doit avoir la même version de l'app.":
    "To join a room, paste its ticket under “Join with a ticket”. Everyone needs the same version of the app.",
  "Ajouter de la musique":
    "Add music",
  "Glissez un fichier audio dans la fenêtre : il est envoyé sans perte de qualité. Ou tapez !play dans le chat, suivi d'un lien YouTube, SoundCloud ou Spotify, ou d'une recherche.":
    "Drop an audio file into the window: it is sent without any loss of quality. Or type !play in the chat, followed by a YouTube, SoundCloud or Spotify link, or by a search.",
  "Les morceaux reçus sont effacés quand vous quittez le salon. Pour en garder un, cliquez sur « Enregistrer » ; pour tous les garder, activez « Garder les morceaux joués » dans les réglages.":
    "Received tracks are deleted when you leave the room. To keep one, click “Save”; to keep them all, turn on “Keep played tracks” in the settings.",
  "L'hôte choisit l'ordre de passage dans l'onglet « Queue » : « Chacun son tour » (un morceau par personne) ou « Libre » (ordre d'ajout, que l'hôte peut changer). Vous pouvez retirer vos morceaux, et l'hôte tous.":
    "The host picks the playing order in the “Queue” tab: “Take turns” (one track per person) or “Free” (order of addition, which the host can change). You can remove your own tracks, and the host can remove any.",
  "Commandes du chat":
    "Chat commands",
  "Dans un salon, les boutons « Entrée » et « Sortie », en haut, ouvrent ces réglages. La sortie est ce que vous entendez. L'entrée est ce que le salon entend pendant vos lives, et seulement à ce moment-là.":
    "In a room, the “Input” and “Output” buttons at the top open these settings. The output is what you hear. The input is what the room hears during your live sets, and only then.",
  "Guitare ou micro : choisissez la prise où il est branché, « Prise 1 » ou « Prise 2 », et le son sortira des deux côtés. Synthé en stéréo : « Prises 1 et 2 ».":
    "Guitar or microphone: pick the jack it is plugged into, “Jack 1” or “Jack 2”, and it plays on both sides. Stereo synth: “Jacks 1 and 2”.",
  "Ableton ou un autre logiciel : choisissez l'entrée « Son de l'ordinateur ». Tout ce que joue l'ordinateur part alors dans le salon, notifications comprises. Un logiciel réglé en ASIO n'est pas entendu : réglez-le sur MME/DirectX ou WASAPI.":
    "Ableton or another program: pick the “Computer sound” input. Everything the computer plays then goes to the room, notifications included. A program set to ASIO is not heard: set it to MME/DirectX or WASAPI.",
  "Ableton ou un autre logiciel : installez un câble audio virtuel comme BlackHole, envoyez-y le son du logiciel, puis choisissez-le comme entrée.":
    "Ableton or another program: install a virtual audio cable such as BlackHole, send the program's sound to it, then pick it as the input.",
  "Ableton ou un autre logiciel : choisissez l'entrée « Son de l'ordinateur ». Tout ce que joue l'ordinateur part alors dans le salon, notifications comprises. Si elle manque dans la liste, installez pulseaudio-utils (libpulse sous Arch).":
    "Ableton or another program: pick the “Computer sound” input. Everything the computer plays then goes to the room, notifications included. If it is missing from the list, install pulseaudio-utils (libpulse on Arch).",
  "« M'entendre » vous fait entendre votre entrée pendant un test ou un live. Avec un micro, mettez un casque pour éviter le sifflement.":
    "“Hear myself” lets you hear your input during a test or a live set. With a microphone, wear headphones to avoid feedback.",
  "Jouer en live":
    "Play live",
  "Réglez votre entrée et vérifiez-la avec « Tester le niveau » : le salon n'entend rien. Tapez ensuite !live pour prendre un tour dans la queue, ou !live --20 pour avoir 20 secondes de préparation quand il arrive.":
    "Set up your input and check it with “Test the level”: the room hears nothing. Then type !live to take a turn in the queue, or !live --20 to get 20 seconds to prepare when it comes.",
  "Tapez !endlive pour finir. Le live s'arrête aussi après 60 secondes sans son.":
    "Type !endlive to finish. The live also stops after 60 seconds without sound.",
  "Le mode d'emploi complet est [sur GitHub](repository).":
    "The full guide is [on GitHub](repository).",

  // Crédits
  "Crédits":
    "Credits",
  "À propos de cette app":
    "About this app",
  "Cette app est « vibe-codée » : nous ne sommes pas développeurs professionnels, et elle a été construite avec l'aide de l'IA. Attendez-vous à quelques imperfections !":
    "This app is vibe-coded: we are not professional developers, and it was built with the help of AI. Expect a few rough edges!",
  "Un bug, une idée ?":
    "Found a bug, or have an idea?",
  "[Ouvrez une issue sur GitHub](issues) (un compte gratuit suffit). Vérifiez d'abord que personne ne l'a déjà signalé, puis dites-nous ce que vous avez fait, ce qui s'est passé, votre système (Windows, macOS ou Linux) et la version de l'app.":
    "[Open an issue on GitHub](issues) (you'll need a free account). Check first that nobody has reported it yet, then tell us what you did, what happened, your system (Windows, macOS or Linux) and the app version.",
  "Envie de corriger vous-même ?":
    "Want to fix it yourself?",
  "Faites un fork du [dépôt](repository), votre modification sur une nouvelle branche, puis ouvrez une [pull request](pull_requests) vers « main » en expliquant ce qu'elle change.":
    "Fork the [repository](repository), make your change on a new branch, then open a [pull request](pull_requests) to “main” and explain what it does.",
  "Le thème Moderne s'inspire de près de KDE Plasma, et le thème Rétro de Konsole, son terminal. Tout le mérite des designs d'origine revient à la communauté KDE, qui en fait des logiciels libres. Si l'allure de cette app vous plaît, essayez les originaux sur [kde.org](kde), et soutenez-les si vous le pouvez.":
    "The Modern theme is closely inspired by KDE Plasma, and the Retro theme by Konsole, its terminal. All credit for the original designs goes to the KDE community, which makes them as free software. If you like how this app looks, go and try the real thing at [kde.org](kde), and support them if you can.",
  "Ce projet n'est ni affilié à KDE, ni approuvé par KDE.":
    "This project is not affiliated with or endorsed by KDE.",
  Licences: "Licenses",
  "[Logiciel libre](license) sous licence AGPL-3.0, sans aucune garantie. © 2026 nujabesk-prog et Jouldi. L'app contient aussi [des bibliothèques et des polices](third_party_licenses) publiées sous leurs propres licences.":
    "[Free software](license) under the AGPL-3.0 license, without any warranty. © 2026 nujabesk-prog and Jouldi. The app also contains [libraries and fonts](third_party_licenses) published under their own licenses.",

  // last.fm
  "last.fm : {name}":
    "last.fm: {name}",
  "Se connecter":
    "Connect",
  "Déconnecter":
    "Disconnect",
  "Annuler":
    "Cancel",
  "Cette version de l'app a été compilée sans clé last.fm.":
    "This version of the app was built without a last.fm key.",
  "Autorisez l'app dans votre navigateur, puis revenez ici.":
    "Allow the app in your browser, then come back here.",
  "last.fm n'accepte plus la connexion de {name}. Reconnectez-vous pour envoyer vos écoutes.":
    "last.fm no longer accepts {name}'s connection. Reconnect to send your listens.",
  "Ajoute à votre profil les morceaux que vous écoutez ici. En cas de doute, l'artiste et le titre sont vérifiés auprès de MusicBrainz.":
    "Adds the tracks you listen to here to your profile. When in doubt, the artist and title are checked with MusicBrainz.",
  "Rien ne s'est ouvert ? Copier le lien":
    "Nothing opened? Copy the link",
  "En cours : {artist} — {title}":
    "Now playing: {artist} — {title}",
  "Non reconnu, donc pas envoyé : {title}":
    "Not recognized, so not sent: {title}",
  "Écoutes en attente d'envoi : {count}":
    "Listens waiting to be sent: {count}",

  // Réglages
  Réglages: "Settings",
  "Réglages — Your music sucks": "Settings — Your music sucks",
  "Fermer les réglages": "Close settings",
  "Connexion protégée": "Protected connection",
  "Masque votre adresse IP en passant par une connexion chiffrée avec les autres auditeurs du salon.":
    "Hides your IP address by using an encrypted connection with the other listeners in the room.",
  "Connexion protégée activée (effectif au prochain salon)":
    "Protected connection on (applies to the next room)",
  "Connexion directe autorisée (effectif au prochain salon)":
    "Direct connection allowed (applies to the next room)",
  "Normalisation audio": "Audio normalization",
  "Baisse d'environ 3 dB le volume des fichiers locaux (FLAC/WAV), souvent plus forts que les flux YouTube / SoundCloud. Le signal est donc modifié.":
    "Lowers the volume of local files (FLAC/WAV) by about 3 dB, as they are often louder than YouTube / SoundCloud streams. The signal is therefore modified.",
  "Normalisation audio activée": "Audio normalization on",
  "Normalisation audio désactivée": "Audio normalization off",
  "Rechercher les pochettes manquantes": "Look up missing cover art",
  "Complète automatiquement la pochette des fichiers locaux qui n'en contiennent pas.":
    "Automatically finds cover art for local files that have none.",
  "Recherche de pochettes activée": "Cover art lookup on",
  "Recherche de pochettes désactivée": "Cover art lookup off",
  "Garder les morceaux joués": "Keep played tracks",
  "Activé : chaque morceau joué est copié dans votre dossier. Désactivé : les morceaux reçus sont effacés à la sortie du salon, sauf ceux que vous enregistrez vous-même.":
    "On: every played track is copied to your folder. Off: received tracks are deleted when you leave the room, except the ones you save yourself.",
  "Les prochains morceaux joués seront gardés":
    "Tracks played from now on will be kept",
  "Les morceaux seront effacés à la sortie du salon":
    "Tracks will be deleted when you leave the room",
  "Dossier : {folder}": "Folder: {folder}",
  "Choisir un dossier…": "Choose a folder…",

  Thème: "Theme",
  Moderne: "Modern",
  Rétro: "Retro",

  "Mode sobre": "Plain mode",
  "Retire les animations et les effets décoratifs pour ménager le processeur. Le son ne change pas.":
    "Removes animations and decorative effects to go easy on the processor. The sound stays the same.",
  "Mode sobre activé": "Plain mode on",
  "Mode sobre désactivé": "Plain mode off",

  // Effacer les données
  "Effacer toutes les données": "Delete all data",
  "Supprime yt-dlp et tout ce que l'app garde sur cet ordinateur, puis ferme l'app. Vos morceaux téléchargés restent.":
    "Deletes yt-dlp and everything the app keeps on this computer, then closes the app. Your downloaded tracks stay.",
  "Effacer…": "Delete…",
  "Effacer toutes les données ?": "Delete all data?",
  "Supprimé :": "Deleted:",
  "yt-dlp téléchargé par l'app": "yt-dlp, as downloaded by the app",
  "réglages, pseudo, salons, favoris et connexion last.fm":
    "settings, nickname, rooms, favorites and last.fm connection",
  "pochettes et copies temporaires des morceaux":
    "cover art and temporary copies of tracks",
  "Gardé :": "Kept:",
  "vos morceaux téléchargés, dans {folder}":
    "your downloaded tracks, in {folder}",
  "vos morceaux téléchargés et vos fichiers":
    "your downloaded tracks and your files",
  "L'app se ferme ensuite. Cette action est définitive.":
    "The app then closes. This can't be undone.",
  "Vous quittez le salon et l'app se ferme. Cette action est définitive.":
    "You leave the room and the app closes. This can't be undone.",
  "Tout effacer et fermer": "Delete all and close",

  // Choix de dossier
  "Choisir un dossier": "Choose a folder",
  "Annuler le choix": "Cancel",
  Épinglés: "Pinned",
  "Aucun dossier épinglé": "No pinned folders",
  Emplacements: "Places",
  "Dossier personnel": "Home",
  Musique: "Music",
  Téléchargements: "Downloads",
  Documents: "Documents",
  Bureau: "Desktop",
  "Dossier parent": "Parent folder",
  "Chemin du dossier": "Folder path",
  "Épingler {folder}": "Pin {folder}",
  "Détacher {folder}": "Unpin {folder}",
  "Aucun sous-dossier": "No subfolders",
  "Seuls les 1000 premiers dossiers sont affichés. Saisissez le chemin pour ouvrir les autres.":
    "Only the first 1000 folders are shown. Type the path to open the others.",
  "Nouveau dossier": "New folder",
  "Nom du nouveau dossier": "New folder name",
  Créer: "Create",
  "Fenêtre du système": "System dialog",
  "Choisir ce dossier": "Choose this folder",

  // Question du premier lancement
  "Garder les morceaux écoutés ?": "Keep the tracks you listen to?",
  "Oui, choisir un dossier": "Yes, choose a folder",
  "Chaque morceau joué y est copié automatiquement.":
    "Every played track is copied there automatically.",
  "Non, les effacer": "No, delete them",
  "Les morceaux reçus sont effacés à la sortie du salon. Le bouton « Enregistrer » permet de garder ceux qui vous plaisent.":
    "Received tracks are deleted when you leave the room. Use the “Save” button to keep the ones you like.",
  "Vous pourrez changer d'avis dans les réglages.":
    "You can change your mind later in the settings.",

  // Accueil
  "Veuillez renseigner votre pseudo et le nom du salon.":
    "Please enter your nickname and the room name.",
  "Veuillez renseigner votre pseudo et un ticket valide.":
    "Please enter your nickname and a valid ticket.",
  "Veuillez renseigner votre pseudo.": "Please enter your nickname.",
  "Salon « {room} » ouvert": "Room “{room}” is open",
  "Salon retiré du carnet": "Room removed from your list",
  "Au premier lien YouTube, SoundCloud ou Spotify, l'app téléchargera yt-dlp (environ 40 Mo), une seule fois.":
    "The first YouTube, SoundCloud or Spotify link makes the app download yt-dlp (about 40 MB), once.",
  "La version {version} est disponible. Dans un salon, tout le monde doit avoir la même.":
    "Version {version} is available. Everyone in a room needs the same one.",
  Télécharger: "Download",
  "Fermer ce message": "Close this message",
  "Votre pseudo": "Your nickname",
  "Ex: nomaiden": "E.g. nomaiden",
  "Créer un salon": "Create a room",
  Privé: "Private",
  Public: "Public",
  "Nom du salon": "Room name",
  "Mot de passe (optionnel)": "Password (optional)",
  "Initialisation...": "Starting...",
  "Ouvrir en Public": "Open as public",
  "Ouvrir en Privé": "Open as private",
  "Rejoindre avec un ticket": "Join with a ticket",
  "Collez le ticket reçu": "Paste the ticket you received",
  "Mot de passe du salon (si privé protégé)": "Room password (if it has one)",
  "Connexion...": "Connecting...",
  "Mot de passe du salon": "Room password",
  Rejoindre: "Join",
  Relancer: "Reopen",
  "Salons Publics en direct": "Live public rooms",
  "Mes Salons": "My rooms",
  "Recherche de salons publics en cours… Aucun salon public détecté pour l'instant.":
    "Looking for public rooms… None found yet.",
  "En attente de lecture": "Nothing playing yet",
  "Aucun salon enregistré dans votre carnet. Créez ou rejoignez un salon pour le retrouver ici.":
    "No saved rooms yet. Create or join a room to find it here.",
  PUBLIC: "PUBLIC",
  PRIVÉ: "PRIVATE",
  HÔTE: "HOST",
  INVITÉ: "GUEST",
  "Supprimer du carnet": "Remove from list",
  "Basculé vers « {room} »": "Switched to “{room}”",

  // Barre du haut
  Connecté: "Connected",
  "En attente": "Waiting",
  "Aucun ticket disponible pour ce salon": "No ticket available for this room",
  "Ticket de salon copié dans le presse-papiers":
    "Room ticket copied to clipboard",
  "Impossible d'accéder au presse-papiers": "Can't access the clipboard",
  "Sortie audio : {device}": "Audio output: {device}",
  "Salon public": "Public room",
  "Salon privé": "Private room",
  Copié: "Copied",
  "Copier le ticket": "Copy ticket",
  "Périphérique de sortie audio": "Audio output device",
  "Quitter le salon": "Leave the room",

  // Platine
  "Synchronisation…": "Syncing…",
  Vous: "You",
  "Réception du morceau : {members}": "Receiving the track: {members}",
  "Lancer sans attendre": "Start now",
  "Lecture synchronisée": "Playing in sync",
  "En pause": "Paused",
  "Platine en attente": "Turntable idle",
  "Ajouter un fichier": "Add a file",
  "Aucun morceau en lecture": "Nothing playing",
  "{artist} · ajouté par {name}": "{artist} · added by {name}",
  "Glissez un fichier FLAC/WAV/MP3 ou tapez !play <titre> dans le chat":
    "Drop a FLAC/WAV/MP3 file or type !play <title> in the chat",
  "Enregistrer ce morceau sur cet ordinateur":
    "Save this track to this computer",
  Enregistrer: "Save",
  "Enregistrer {title}": "Save {title}",
  "Enregistré : {file}": "Saved: {file}",
  "Position de lecture": "Playback position",
  "Réactiver le son": "Unmute",
  "Couper le son": "Mute",
  "Volume local": "Local volume",
  "Mettre en pause": "Pause",
  Lire: "Play",
  "Voter pour passer (!skip)": "Vote to skip (!skip)",

  // Panneau de droite
  Chat: "Chat",
  Queue: "Queue",
  Historique: "History",
  "Fermer le panneau": "Close panel",
  "Tapez un message ou une commande.": "Type a message or a command.",
  "Message ou !play, !skip, !help...": "Message or !play, !skip, !help...",
  Envoyer: "Send",
  "Membres du salon": "Room members",
  "Membres du salon ({count})": "Room members ({count})",
  "Afficher les membres": "Show members",
  "Masquer les membres": "Hide members",
  "(vous)": "(you)",
  hôte: "host",
  "La queue est vide.": "The queue is empty.",
  "Ordre de passage": "Playing order",
  "Chacun son tour": "Take turns",
  "Un morceau par personne, dans l'ordre d'arrivée dans le salon.":
    "One track per person, in the order they joined the room.",
  Libre: "Free",
  "Les morceaux passent dans l'ordre d'ajout. L'hôte peut tous les déplacer.":
    "Tracks play in the order they were added. The host can move any of them.",
  "Mode choisi par l'hôte : {mode}": "Mode chosen by the host: {mode}",
  "Faire passer plus tôt": "Play earlier",
  "Faire passer {title} plus tôt": "Play {title} earlier",
  "Faire passer plus tard": "Play later",
  "Faire passer {title} plus tard": "Play {title} later",
  "Retirer de la queue": "Remove from the queue",
  "Retirer {title} de la queue": "Remove {title} from the queue",
  "Glissez un fichier audio ou utilisez !play":
    "Drop an audio file or use !play",
  "Session ({count})": "Session ({count})",
  "Favoris ({count})": "Favorites ({count})",
  "Aucun morceau joué dans cette session.": "No tracks played in this session.",
  "Copier la liste": "Copy list",
  "Copier les morceaux joués, avec leurs liens":
    "Copy the tracks played, with their links",
  "Enregistrer la liste en .txt, lisible par yt-dlp":
    "Save the list as .txt, readable by yt-dlp",
  "Enregistrer la liste en .json": "Save the list as .json",
  "ajouté par {name}": "added by {name}",
  "Liste copiée ({count})": "List copied ({count})",
  "Copier le titre": "Copy title",
  Copier: "Copy",
  "Remettre dans la queue": "Add to the queue again",
  "Remettre {title} dans la queue": "Add {title} to the queue again",
  "Nouveau message": "New message",
  "Retirer des favoris": "Remove from favorites",
  "Sauvegarder en favoris": "Add to favorites",
  "Aucun favori enregistré.": "No favorites yet.",
  "Cliquez sur le cœur dans l'historique": "Click the heart in the history",
  "Ajouté aux favoris locaux": "Added to local favorites",
  "Retiré des favoris": "Removed from favorites",
  "Copié dans le presse-papiers": "Copied to clipboard",

  // Ajout de fichiers
  "Aucun fichier audio pris en charge détecté": "No supported audio file found",
  "Déposez vos fichiers audio": "Drop your audio files",
  "FLAC · WAV · AIFF · MP3 · OGG · OPUS · AAC — Qualité d'origine préservée":
    "FLAC · WAV · AIFF · MP3 · OGG · OPUS · AAC — Original quality preserved",
  "Ajouter des fichiers audio au salon": "Add audio files to the room",
  "Choisir le dossier où enregistrer les morceaux":
    "Choose the folder to save tracks in",

  // Live
  "Préparation du live…": "Getting the live ready…",
  "Votre live commence dans {count} s": "Your live starts in {count} s",
  "{name} en live dans {count} s": "{name}'s live starts in {count} s",
  "Vous êtes en direct": "You're live",
  "En direct : {name}": "Live: {name}",
  "En direct": "Live",
  "Terminer le live": "End live",
  "Terminer le live (!endlive)": "End the live (!endlive)",

  // Entrée et sortie son
  Entrée: "Input",
  Sortie: "Output",
  "Régler l'entrée son": "Set up the audio input",
  Régler: "Set up",
  Fermer: "Close",
  "Entrée et sortie son": "Audio input and output",
  "Entrée, pour vos lives": "Input, for your live sets",
  "Sortie, ce que vous entendez": "Output, what you hear",
  "Entrée son": "Audio input",
  "Où est branché l'instrument": "Where the instrument is plugged in",
  "Prises 1 et 2": "Jacks 1 and 2",
  "Prise 1": "Jack 1",
  "Prise 2": "Jack 2",
  "M'entendre": "Hear myself",
  "Tester le niveau": "Test the level",
  "Arrêter le test": "Stop the test",
  "Aucun son": "No sound",
  "Trop fort": "Too loud",
  "Son reçu": "Sound OK",
  "Par défaut": "Default",
  "{device} (débranchée)": "{device} (unplugged)",
  "Guitare ou micro : choisissez sa prise sur votre carte son, le son sortira des deux côtés. Synthé en stéréo : prises 1 et 2. Ableton : prenez « Son de l'ordinateur » dans la liste.":
    "Guitar or microphone: pick its jack on your audio interface, and it plays on both sides. Stereo synth: jacks 1 and 2. Ableton: pick “Computer sound” in the list.",
  "Tout ce que joue cet ordinateur partira dans le salon : Ableton, mais aussi les notifications.":
    "Everything this computer plays will go to the room: Ableton, but also notifications.",
  "Pendant le test et vos lives, sur votre sortie. Avec un micro, mettez un casque pour éviter le sifflement.":
    "During the test and your live sets, on your output. With a microphone, wear headphones to avoid feedback.",
  "Vous entendez déjà le son de l'ordinateur.":
    "You already hear the computer's sound.",
  "Préparez-vous quand vous voulez : le salon n'entend rien avant votre live.":
    "Get ready whenever you like: the room hears nothing before your live.",

  // Commandes du chat
  "Commandes disponibles (préfixes ! ou m!)":
    "Available commands (prefix ! or m!)",
  "!play <URL ou recherche> — Ajoute YouTube, SoundCloud ou lien Spotify":
    "!play <URL or search> — Adds a YouTube, SoundCloud or Spotify link",
  "!live — Votre tour venu, tout le monde entend votre entrée son (instrument, Ableton...)":
    "!live — When your turn comes, everyone hears your audio input (instrument, Ableton...)",
  "!live --20 — Pareil, avec 20 secondes pour vous préparer (60 au maximum)":
    "!live --20 — Same, with 20 seconds to get ready (60 at most)",
  "!endlive — Termine le live (hôte et personne en live), sinon il s'arrête après 60 secondes sans son":
    "!endlive — Ends the live (host and performer); otherwise it stops after 60 seconds without sound",
  "Usage : !live, ou !live --20 (60 secondes au maximum)":
    "Usage: !live, or !live --20 (60 seconds at most)",
  "!skip — Passe votre morceau ou lance un vote de majorité stricte":
    "!skip — Skips your own track or starts a majority vote",
  "!pause / !resume — Met en pause ou reprend pour tout le salon":
    "!pause / !resume — Pauses or resumes for the whole room",
  "!queue — Affiche la queue (local)":
    "!queue — Shows the queue (only to you)",
  "!np — Affiche le morceau en cours et son format réel (local)":
    "!np — Shows the current track and its actual format (only to you)",
  "!help — Affiche cette aide (local uniquement)":
    "!help — Shows this help (only to you)",
  "Glisser-déposer — Partage un fichier audio dans le salon":
    "Drag and drop — Shares an audio file in the room",
  "▶ En cours : {track}": "▶ Now playing: {track}",
  "Aucun morceau en attente dans la queue.": "No tracks waiting in the queue.",
  "Queue ({count} à venir)": "Queue ({count} up next)",
  "À suivre": "Up next",
  Artiste: "Artist",
  "Ajouté par": "Added by",
  Durée: "Length",
  Format: "Format",
  Source: "Source",
  "sans perte": "lossless",
  "1 morceau, {duration}": "1 track, {duration}",
  "{count} morceaux, {duration}": "{count} tracks, {duration}",
  "Aucun morceau en cours de lecture.": "Nothing is playing.",
  "Format : {format} · Source : {source} · Ajouté par {name}":
    "Format: {format} · Source: {source} · Added by {name}",
  "Usage : !play <URL ou recherche>": "Usage: !play <URL or search>",
  "Commande inconnue : !{name}": "Unknown command: !{name}",
  "Tapez !help pour voir la liste des commandes.":
    "Type !help to see the list of commands.",
};

/**
 * Textes envoyés en français par Rust, ou reçus d'un autre membre du salon.
 * À compléter quand Rust affiche un nouveau message. Le premier modèle qui
 * correspond l'emporte : ceux qui commencent par une valeur insérée vont à la fin.
 */
export const backendEn: Record<string, string> = {
  "Le navigateur ne s'ouvre pas. Adresse de la page : {url}":
    "The browser won't open. Page address: {url}",
  // last.fm
  "Impossible de joindre last.fm. Réessayez dans un instant.":
    "Couldn't reach last.fm. Try again in a moment.",
  "last.fm n'est pas disponible dans cette version.":
    "last.fm isn't available in this version.",

  // Salon
  "Le nom du salon et le pseudo sont requis.":
    "A room name and a nickname are required.",
  "Le ticket de salon et le pseudo sont requis.":
    "A room ticket and a nickname are required.",
  "Impossible de sécuriser le mot de passe du salon.":
    "Couldn't secure the room password.",
  "Impossible d'initialiser le profil local.":
    "Couldn't set up the local profile.",
  "Impossible d'initialiser la connexion.": "Couldn't set up the connection.",
  "Impossible d'ouvrir le stockage local.": "Couldn't open local storage.",
  "Impossible de rejoindre les échanges du salon.":
    "Couldn't connect to the room.",
  "Impossible de joindre l'hôte du salon.": "Couldn't reach the room's host.",
  "L'hôte du salon ne répond pas.": "The room's host isn't responding.",
  "Impossible de générer le ticket du salon.":
    "Couldn't create the room ticket.",
  "Ticket de salon invalide.": "Invalid room ticket.",
  "Salon introuvable : vérifiez le ticket, votre connexion, et que le salon est ouvert.":
    "Room not found: check the ticket, your connection, and that the room is open.",
  "Ce salon est protégé par un mot de passe.":
    "This room is password protected.",
  "Ce ticket est celui d'un autre salon de cet hôte.":
    "This ticket is for another of this host's rooms.",
  "Mettez l'app à jour pour entrer dans ce salon.":
    "Update the app to join this room.",
  "Mot de passe incorrect.": "Wrong password.",
  "Trop d'essais, réessayez dans une minute.":
    "Too many attempts, try again in a minute.",
  "Salon occupé, réessayez dans un instant.":
    "The room is busy, try again in a moment.",
  "Salon fermé.": "The room is closed.",
  "Le salon n'est pas encore prêt, réessayez.":
    "The room isn't ready yet, try again.",
  "Ce salon est le vôtre : relancez-le depuis « Mes Salons ».":
    "This room is yours: reopen it from “My rooms”.",
  "Ce salon n'est plus dans votre carnet.":
    "This room is no longer in your list.",
  "Impossible de supprimer le salon.": "Couldn't remove the room.",
  "Impossible de mettre à jour les favoris.": "Couldn't update your favorites.",
  "Impossible d'enregistrer les réglages.": "Couldn't save the settings.",
  "Aucune session active.": "No active session.",
  "Salon « {room} » ouvert — Public.": "Room “{room}” is open — public.",
  "Salon « {room} » ouvert — Privé.": "Room “{room}” is open — private.",
  "Salon « {room} » ouvert — Privé (protégé par mot de passe).":
    "Room “{room}” is open — private (password protected).",
  "Copiez le ticket en haut à gauche pour inviter vos amis.":
    "Copy the ticket at the top left to invite your friends.",
  "Connexion au salon « {room} »…": "Connecting to room “{room}”…",
  "Migration d'hôte : {name} reprend le contrôle du salon.":
    "Host change: {name} is now hosting the room.",

  // Morceaux
  "Indiquez une URL ou un titre à rechercher.":
    "Enter a URL or a title to search for.",
  "Lien ou recherche non pris en charge.": "Unsupported link or search.",
  "La queue est pleine.": "The queue is full.",
  "Patiente un instant avant d'ajouter un autre titre.":
    "Wait a moment before adding another track.",
  "Demande envoyée à l'hôte : {query}…": "Request sent to the host: {query}…",
  "Résolution média (hôte) : {query}…": "Fetching track (host): {query}…",
  "Impossible de charger « {query} » : {err}": "Couldn't load “{query}”: {err}",
  "Impossible de récupérer les informations du titre.":
    "Couldn't get the track's details.",
  "Impossible de lire les informations de ce titre.":
    "Couldn't read this track's details.",
  "L'outil de téléchargement audio est indisponible.":
    "The audio download tool is unavailable.",
  "Premier lien : téléchargement de yt-dlp (environ 40 Mo), une seule fois…":
    "First link: downloading yt-dlp (about 40 MB), only once…",
  "Impossible de télécharger ce titre.": "Couldn't download this track.",
  "Fichier audio téléchargé invalide.": "The downloaded audio file is invalid.",
  "Format audio non pris en charge.": "Unsupported audio format.",
  "Fichier audio non pris en charge.": "Unsupported audio file.",
  "Fichier introuvable.": "File not found.",
  "Impossible d'analyser le fichier audio.": "Couldn't analyze the audio file.",
  "Format audio non reconnu ou fichier illisible.":
    "Unrecognized audio format or unreadable file.",
  "Fichier trop volumineux.": "The file is too large.",
  "Fichier reçu refusé et supprimé : ce n'est pas de l'audio.":
    "Received file rejected and deleted: it isn't audio.",
  "Impossible de récupérer le fichier audio.": "Couldn't get the audio file.",
  "Ce morceau n'est plus disponible : il a été effacé pour libérer de la place.":
    "This track is no longer available: it was deleted to free up space.",
  "Ce morceau n'est plus dans vos favoris.":
    "This track is no longer in your favorites.",
  "Ce fichier a été déplacé ou supprimé de votre ordinateur.":
    "This file was moved or deleted from your computer.",
  "Ce favori n'a ni lien ni fichier sur votre ordinateur : ajoutez le morceau vous-même.":
    "This favorite has no link and no file on your computer: add the track yourself.",
  "Ce morceau vient déjà de votre ordinateur.":
    "This track already comes from your computer.",
  "Choisissez d'abord un dossier d'enregistrement dans les réglages.":
    "Choose a save folder in the settings first.",
  "Dossier d'enregistrement introuvable. Choisissez-en un autre dans les réglages.":
    "Save folder not found. Choose another one in the settings.",
  "Impossible d'enregistrer ce morceau.": "Couldn't save this track.",
  "Un téléchargement est en cours. Attendez qu'il se termine.":
    "A download is in progress. Wait for it to finish.",
  "Impossible d'effacer les données.": "Couldn't delete the data.",
  "Impossible d'enregistrer la liste.": "Couldn't save the list.",
  "Ajouté : {title} — {artist}": "Added: {title} — {artist}",
  "Fichier local": "Local file",
  "Spotify (résolu via yt-dlp)": "Spotify (resolved via yt-dlp)",
  "Artiste inconnu": "Unknown artist",
  "Source Web": "Web source",

  // Choix de dossier
  "Dossier introuvable.": "Folder not found.",
  "Accès à ce dossier refusé.": "Access to this folder was denied.",
  "Impossible d'ouvrir ce dossier.": "Couldn't open this folder.",
  "Indiquez le chemin complet du dossier.": "Enter the folder's full path.",
  "Ce nom de dossier n'est pas valide.": "This folder name isn't valid.",
  "Ce nom est déjà pris.": "This name is already taken.",
  "Impossible de créer un dossier ici.": "Couldn't create a folder here.",

  // Votes
  "Morceau passé par son auteur : {title}":
    "Skipped by the person who added it: {title}",
  "Vote pour passer : {votes}": "Vote to skip: {votes}",
  "Vote adopté ({votes}) — {title} passé.":
    "Vote passed ({votes}) — {title} skipped.",
  "Vous avez déjà voté pour passer ({votes}).":
    "You already voted to skip ({votes}).",

  // Lives
  "Impossible d'ouvrir l'entrée son. Choisissez-en une autre dans les réglages audio.":
    "Couldn't open the audio input. Pick another one in the audio settings.",
  "Aucun son depuis une minute : votre live est terminé.":
    "No sound for a minute: your live has ended.",
  "Live terminé, plus aucun son : {name}.":
    "No more sound from {name}: the live has ended.",
  "Live terminé : {name}.": "{name}'s live has ended.",
  "Un live ne se met pas en pause. Tapez !endlive pour l'arrêter.":
    "A live can't be paused. Type !endlive to end it.",
  "Un live commence au plus tard 60 secondes après votre tour.":
    "A live starts at most 60 seconds after your turn comes.",
  "Vous avez déjà un live dans la queue.":
    "You already have a live in the queue.",
  "Aucune entrée son trouvée sur cet ordinateur.":
    "No audio input found on this computer.",
  "Aucun live en cours.": "Nobody is live.",
  "Seuls l'hôte et la personne en live peuvent l'arrêter.":
    "Only the host and the performer can end it.",
  "Son de l'ordinateur": "Computer sound",

  // Sorties audio
  "Aucun son : la sortie audio ne répond pas. Vérifiez les réglages de son de l'ordinateur, l'application réessaie toute seule.":
    "No sound: the audio output isn't responding. Check this computer's sound settings; the app keeps retrying.",
  "Sortie audio rétablie.": "Audio output is back.",
  "Par défaut ({device})": "Default ({device})",
  "Sortie système par défaut": "System default output",

  // Modèles qui commencent par une valeur insérée
  "{name} a quitté — nouveau quorum atteint ({votes}), {title} passé.":
    "{name} left — enough votes now ({votes}), {title} skipped.",
  "{name} a quitté le salon.": "{name} left the room.",
  "{name} a rejoint le salon.": "{name} joined the room.",
  "{format} · par {name}": "{format} · by {name}",
};
