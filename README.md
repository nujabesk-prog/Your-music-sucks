# Your music sucks

**Français** · [English](README.en.md)

**Your music sucks** est une application de bureau légère pour écouter de la musique à plusieurs, en même temps, chacun chez soi et sans perte de qualité.

Ouvrez un salon virtuel, public ou privé, et invitez vos amis avec un ticket. Chacun ajoute ses morceaux à la queue :

- **un fichier de votre ordinateur**, envoyé à tous sans perte de qualité ;
- **un lien** YouTube ou SoundCloud, **ou une recherche** YouTube : l'app télécharge le morceau et l'envoie à tout le salon ;
- **un live** : votre guitare, votre micro ou Ableton, en direct.

La lecture est synchronisée : tout le monde entend la même chose au même moment. Vous discutez dans le chat et votez pour passer les morceaux des autres.

Les morceaux reçus sont effacés à la sortie du salon, sauf si vous choisissez de les garder dans un dossier.

Aucun compte à créer ni serveur à héberger : par défaut, le chat et les morceaux passent, chiffrés, par les relais publics d'[Iroh](https://www.iroh.computer).

Disponible pour Linux, Windows et macOS, en français et en anglais. Version actuelle : 0.2.1.

> Tous les membres d'un salon doivent utiliser la même version. La 0.2.0 ne lit pas les tickets courts de la 0.2.1.

## Installer

Téléchargez le fichier de votre système et ouvrez-le. Rien d'autre à installer.

| Système | Fichier |
| :--- | :--- |
| Windows 10 et 11 | [`.exe`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-windows.exe) |
| macOS, puce Apple (M1 et suivantes) | [`.dmg`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-macos.dmg) |
| Fedora | [`.rpm`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-linux.rpm) |
| Debian, Ubuntu, Mint | [`.deb`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-linux.deb) |
| Arch et autres Linux | [`.AppImage`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-linux.AppImage) |

### Si votre ordinateur affiche une alerte

L'app n'a pas de signature payante : Windows et macOS préviennent donc qu'ils n'en connaissent pas l'auteur. Ne passez outre que si vous l'avez téléchargée ici.

- **Windows**, « Windows a protégé votre ordinateur » : cliquez sur **Informations complémentaires**, puis sur **Exécuter quand même**.
- **macOS**, l'app refuse de s'ouvrir : fermez l'alerte sans mettre l'app à la corbeille. Dans l'heure qui suit, ouvrez **Réglages Système**, puis **Confidentialité et sécurité**, et cliquez sur **Ouvrir quand même** en bas de la page. C'est à faire une seule fois.
- **AppImage**, rien ne se lance : autorisez son exécution, dans les propriétés du fichier ou avec cette commande.

```bash
chmod +x Your-music-sucks-linux.AppImage
```

### YouTube, SoundCloud et Spotify

Au premier lien, l'app de l'hôte télécharge [yt-dlp](https://github.com/yt-dlp/yt-dlp) (environ 40 Mo) et le garde ensuite à jour. Si yt-dlp est déjà installé sur votre ordinateur, elle peut utiliser celui-là. Les fichiers locaux n'en ont pas besoin.

### Mettre à jour

Quand une nouvelle version sort, l'app vous prévient à l'accueil. Téléchargez le nouveau fichier et installez-le par-dessus l'ancien.

Pour le savoir, elle demande à GitHub le numéro de la dernière version à chaque démarrage. GitHub voit votre adresse IP, comme pour toute visite, et le nom de l'app, rien d'autre. Rien ne se télécharge ni ne s'installe tout seul.

### Désinstaller

Pour ne rien laisser derrière vous, ouvrez d'abord les **Réglages** et cliquez sur **Effacer…** à côté de **Effacer toutes les données**. L'app supprime yt-dlp et tout ce qu'elle garde sur l'ordinateur, puis se ferme. Vos morceaux téléchargés restent dans votre dossier. Supprimez ensuite l'app comme n'importe quelle autre.

## Utiliser

L'interface existe en français et en anglais. Elle suit la langue de votre système ; pour en changer, ouvrez les **Réglages**, puis **Langue / Language**.

1. **Créer un salon** : choisissez un pseudo et un nom de salon, laissez **Privé**, puis cliquez sur **Ouvrir en Privé**.
2. **Inviter** : cliquez sur **Copier le ticket** et envoyez-le à vos amis. C'est un code court, comme `K7QX2-M9RT0`, que vous pouvez aussi dicter.
3. **Rejoindre** : collez ou tapez le ticket dans **Rejoindre avec un ticket**, puis cliquez sur **Rejoindre**.
4. **Ajouter de la musique** : glissez un fichier dans la fenêtre (FLAC, WAV, AIFF, ALAC, MP3, OGG, AAC) ou tapez `!play` dans le chat.

Dans l'onglet **Queue**, l'hôte choisit l'ordre de passage : **Chacun son tour** (un morceau par personne, par défaut) ou **Libre** (ordre d'ajout, que l'hôte peut changer). Chacun peut retirer ses morceaux, et l'hôte tous.

Sur un ordinateur modeste, activez **Mode sobre** dans les **Réglages** : il retire les animations et les effets décoratifs, sans toucher au son.

Le réglage **Thème** change l'apparence : **Moderne**, ou **Rétro**, inspiré du terminal Konsole, sans effet graphique.

Pour ajouter vos écoutes à votre profil last.fm, ouvrez les **Réglages** et cliquez sur **Se connecter** à côté de **last.fm**. Chacun relie son propre compte. Un morceau compte s'il dure plus de 30 secondes et que vous en avez écouté la moitié, ou 4 minutes.

| Commande | Effet |
| :--- | :--- |
| `!play <lien ou recherche>` | Ajoute un morceau à la queue |
| `!live` / `!live --20` | Joue votre entrée son en direct à votre tour, avec 20 secondes pour vous préparer |
| `!endlive` | Termine le live (hôte et personne en live) |
| `!skip` | Passe votre morceau, ou vote pour passer celui d'un autre |
| `!pause` / `!resume` | Met en pause ou reprend pour tout le salon |
| `!queue` | Affiche la queue |
| `!np` | Affiche le morceau en cours et son format |
| `!help` | Affiche l'aide |

### Jouer en live

Tapez `!live` pour prendre un tour dans la queue. Quand il arrive, tout le salon entend votre entrée son : une guitare branchée à une carte son, un micro, Ableton... `!live --20` vous laisse 20 secondes pour vous préparer, à partir du début de votre tour (60 au maximum).

Préparez-vous quand vous voulez, même pendant le morceau de quelqu'un d'autre : cliquez sur **Entrée**, en haut de la fenêtre, choisissez l'entrée et vérifiez son niveau avec **Tester le niveau**. Un appareil branché apparaît tout seul dans la liste. Pour une guitare ou un micro, choisissez sa prise sur la carte son (**Prise 1** ou **Prise 2**) : le son sortira des deux côtés.

Le live s'arrête avec `!endlive`, tapé par vous ou par l'hôte, ou après 60 secondes sans son. L'entrée n'est écoutée que pendant vos lives et vos tests, et un signe rouge vous le rappelle.

Activez **M'entendre** pour vous écouter dans l'app, pendant le test et pendant vos lives. Avec un micro, mettez un casque pour éviter le sifflement. Le son passe par l'ordinateur, donc avec un léger retard : si votre carte son a une écoute directe (« Direct Monitor »), elle restera plus rapide.

Pour envoyer ce que joue un logiciel, comme Ableton :

- **Windows** : choisissez **Son de l'ordinateur**. Tout ce que joue votre ordinateur part alors dans le salon, notifications comprises. Un logiciel réglé en ASIO contourne Windows : réglez-le sur **MME/DirectX** ou **WASAPI**, ou passez par un câble audio virtuel comme [VB-CABLE](https://vb-audio.com/Cable/).
- **Linux** : choisissez **Son de l'ordinateur**. Il faut PipeWire ou PulseAudio, avec les commandes `pactl` et `parec` (paquet `pulseaudio-utils`, ou `libpulse` sous Arch).
- **macOS** : installez un câble audio virtuel comme [BlackHole](https://github.com/ExistentialAudio/BlackHole), envoyez-y le son du logiciel, puis choisissez-le comme entrée.

Le son part en FLAC, sans perte, directement vers chaque auditeur : comptez environ 1 Mbit/s d'envoi par personne. Une source de 24 bits demande près de 3 Mbit/s ; si la connexion d'un auditeur ne suit pas, il reçoit une version 16 bits. Le retard est d'environ une demi-seconde, plus le temps de trajet par Internet.

## Compiler soi-même

Inutile pour écouter de la musique : ces étapes servent à modifier l'app.

### 1. Installer les outils

Il faut Git, Node.js 20 ou plus et Rust 1.95 ou plus.

**Arch Linux**

```bash
sudo pacman -S --needed base-devel git webkit2gtk-4.1 gtk3 alsa-lib nodejs npm
```

**Debian / Ubuntu**

```bash
sudo apt install build-essential curl git pkg-config libwebkit2gtk-4.1-dev libasound2-dev
```

Installez aussi [Node.js](https://nodejs.org/fr/download) : la version des dépôts peut être trop ancienne.

**Windows et macOS** : suivez les [prérequis de Tauri](https://v2.tauri.app/fr/start/prerequisites/), puis installez [Node.js](https://nodejs.org/fr/download) et [Git](https://git-scm.com/downloads).

**Rust**, sous Linux et macOS, s'il n'est pas déjà installé :

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Rouvrez le terminal, puis vérifiez la version :

```bash
rustc --version
```

### 2. Récupérer le code

```bash
git clone https://github.com/nujabesk-prog/Your-music-sucks.git
```

```bash
cd Your-music-sucks
```

### 3. Compiler

```bash
npm ci
```

```bash
npm run tauri build -- --no-bundle
```

La première compilation prend plusieurs minutes.

### 4. Lancer

Linux et macOS :

```bash
./src-tauri/target/release/your-music-sucks
```

Windows :

```powershell
.\src-tauri\target\release\your-music-sucks.exe
```

### last.fm (facultatif)

Une app compilée soi-même n'envoie rien à last.fm, sauf si vous lui donnez une [clé d'API](https://www.last.fm/api/account/create) avec les variables `LASTFM_API_KEY` et `LASTFM_API_SECRET` au moment de compiler. Dans GitHub Actions, ce sont deux secrets du dépôt, aux mêmes noms.

## Développer

Lancer l'application en mode développement :

```bash
npm run tauri dev
```

Lancer les tests, après `npm run build` :

```bash
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

L'interface est dans `src/` (React, TypeScript). Le moteur audio et le réseau sont dans `src-tauri/src/` (Rust, Iroh).

Après avoir ajouté ou mis à jour une dépendance, refaire le fichier des licences :

```bash
npm run licenses
```

## Licence

© 2026 [nujabesk-prog](https://github.com/nujabesk-prog) et [Jouldi](https://github.com/Jouldi).

Logiciel libre sous licence [GNU AGPL, version 3 ou ultérieure](LICENSE), sans aucune garantie. Vous pouvez l'utiliser, le modifier et le partager. Si vous distribuez une version modifiée, ou si vous la proposez en ligne, vous devez aussi en publier le code sous cette licence.

Les bibliothèques et les polices fournies avec l'app gardent leurs propres licences, réunies dans [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
