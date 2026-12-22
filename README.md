# Your music sucks

**Application desktop cross-platform (Windows, Linux, macOS) pour écouter de la musique ensemble en qualité d'origine, juger les goûts de vos amis en temps réel et vote-skip leurs morceaux — sans serveur à héberger.**  
**Cross-platform desktop app (Windows, Linux, macOS) for synchronized, lossless-ready music listening with friends — share tracks and vote-skip questionable taste with zero server setup.**

[🇫🇷 Version Française](#-version-française) · [🇬🇧 English Version](#-english-version)

---

## 🇫🇷 Version Française

### Présentation

**Your music sucks** permet d'écouter de la musique ensemble en temps réel, en qualité d'origine, sans serveur central ni abonnement — histoire de pouvoir critiquer la playlist de vos amis en lossless et de passer au morceau suivant à la majorité. L'application embarque un moteur audio natif en Rust (`symphonia` + `rubato` + `ringbuf` + `cpal`) qui contourne complètement le moteur audio du navigateur.

### Fonctionnalités principales

- **Salons Privés & Publics** : Créez un salon privé (avec mot de passe optionnel et invitation par ticket `vinyl1:...`) ou ouvrez un salon public visible en direct dans l'annuaire du Lobby.
- **Connexion protégée par défaut** : Votre adresse IP est masquée par défaut grâce au mode chiffré activé dans les réglages (commutable à tout moment).
- **Fichiers locaux en qualité d'origine** : Glissez-déposez vos fichiers **FLAC, WAV, AIFF, ALAC, MP3, OGG, Opus ou AAC** dans la fenêtre — ils sont partagés sans recompression. Les badges reflètent toujours le vrai format (`LOSSLESS FLAC 44.1kHz`, `MP3 320k`, `YOUTUBE`, etc.).
- **YouTube, SoundCloud & Spotify sans pub** : Ajoutez n'importe quel lien ou recherche via `!play` (résolution automatique via `yt-dlp` et diffusion unifiée à tous les auditeurs du salon).
- **Moteur Audio Natif Rust** : Décodage `symphonia`, rééchantillonnage `rubato`, tampon circulaire temps réel `ringbuf`, normalisation audio optionnelle, préchargement automatique de la file (cache local LRU 2 Go), touches multimédia système et changement de sortie audio à chaud (WASAPI / PipeWire-ALSA / CoreAudio).
- **Garder ou effacer les morceaux** : Les morceaux reçus sont effacés à la sortie du salon, ou avant si la musique du salon dépasse 2 Go. Au premier lancement, choisissez de les garder pour les copier dans le dossier de votre choix, ou enregistrez-les un par un avec le bouton « Enregistrer ».
- **Synchronisation précise & continuité du salon** : Synchronisation horloge monotone, recalage automatique en cas de dérive, vote-to-skip à majorité stricte (ou skip immédiat pour l'auteur du morceau) et reprise automatique si l'hôte se déconnecte.
- **Mes Salons, Historique & Favoris** : Retrouvez vos salons récents dans le carnet dédié, consultez l'historique de session et sauvegardez vos morceaux favoris en un clic.

### Téléchargement & Installation

#### 1. Installer l'application (Windows, Linux, macOS)
Téléchargez l'installeur correspondant à votre système depuis l'onglet **[Releases](../../releases)** ou les artefacts **[GitHub Actions](../../actions)** :
- **Windows** : installeur `.exe` (NSIS) ou `.msi`
- **Linux** : `.AppImage` ou `.deb`
- **macOS** : `.dmg` (Apple Silicon)

#### 2. Prérequis optionnel pour YouTube / SoundCloud / Spotify : `yt-dlp`
L'application fonctionne sans `yt-dlp` pour les fichiers locaux, mais nécessite `yt-dlp` dans votre `PATH` pour `!play` (une bannière vous prévient au démarrage s'il est absent) :

- **Windows (PowerShell / Terminal)** :
  ```powershell
  winget install yt-dlp.yt-dlp
  ```
- **Linux (Arch / Debian / Fedora)** :
  ```bash
  # Arch Linux
  sudo pacman -S yt-dlp
  # Debian / Ubuntu
  sudo apt install yt-dlp
  # Fedora
  sudo dnf install yt-dlp
  ```
- **macOS (Homebrew)** :
  ```bash
  brew install yt-dlp
  ```

### Guide d'utilisation

1. **Créer un salon** : Renseignez votre pseudo, choisissez **Privé** (avec mot de passe optionnel) ou **Public**, donnez un nom au salon et cliquez sur **Ouvrir en Privé** / **Ouvrir en Public**.
2. **Inviter vos amis** : Cliquez sur **Copier le ticket** dans la barre supérieure et envoyez-le à vos amis.
3. **Rejoindre un salon** : Collez un ticket dans **Rejoindre avec un ticket** (et le mot de passe si le salon est protégé) ou rejoignez directement un salon dans **Salons Publics en direct** / **Mes Salons**.
4. **Choisir votre sortie audio & réglages** : Utilisez le sélecteur de périphérique en haut à droite pour basculer à chaud entre vos cartes son / casques, et l'icône **Réglages** pour activer/désactiver la connexion protégée ou la normalisation audio.
5. **Ajouter de la musique** :
   - Glissez-déposez un fichier audio directement dans la fenêtre (ou cliquez sur **Ajouter un fichier**).
   - Ou utilisez les commandes dans le chat (préfixes `!` et `m!` acceptés).

### Commandes du Chat

| Commande | Action | Portée |
| :--- | :--- | :--- |
| `!play <URL ou recherche>` | Résout YouTube, SoundCloud, lien Spotify ou recherche et ajoute à la file | Salon (via hôte) |
| `!skip` | Passe immédiatement si vous êtes l'auteur, sinon enregistre un vote de majorité stricte | Salon |
| `!pause` / `!resume` | Met en pause ou reprend la lecture synchronisée | Salon |
| `!queue` | Affiche la file d'attente | Local uniquement |
| `!np` | Affiche le morceau en cours, la source et le format audio réel | Local uniquement |
| `!help` | Affiche la carte d'aide des commandes | Local uniquement |

*(Toutes les commandes acceptent également le préfixe `m!`, par exemple `m!play` ou `m!skip`.)*

### Compiler depuis les sources

Prérequis : **Rust (stable)**, **Node.js 20+**, et sous Linux `webkit2gtk-4.1`, `gtk3`, `alsa-lib`.

```bash
git clone https://github.com/nujabesk-prog/Your-music-sucks.git
cd Your-music-sucks
npm install

# Lancer en mode développement
npm run tauri dev

# Compiler l'installeur natif (Windows .exe/.msi, Linux .AppImage/.deb, macOS .dmg)
npm run tauri build
```

---

## 🇬🇧 English Version

### Overview

**Your music sucks** lets friends listen to music together in real time, preserving original audio quality with zero central server to host — so you can judge your friends' taste in lossless audio and vote-skip tracks as a group. It pairs a minimal React interface with a native Rust audio engine (`symphonia` + `rubato` + `ringbuf` + `cpal`) that completely bypasses browser audio.

### Key Features

- **Private & Public Rooms**: Create a private room (with optional password and ticket invite `vinyl1:...`) or open a public room visible live in the Lobby directory.
- **Protected Connection by Default**: Your IP address is masked by default via encrypted routing, configurable anytime in Settings.
- **Original-Quality Local Files**: Drag & drop **FLAC, WAV, AIFF, ALAC, MP3, OGG, Opus, or AAC** files directly into the window — shared with zero recompression. Quality badges always reflect the true format (`LOSSLESS FLAC 44.1kHz`, `MP3 320k`, `YOUTUBE`, etc.).
- **Ad-Free YouTube, SoundCloud & Spotify**: Queue any link or search query via `!play` (resolved via `yt-dlp` and distributed identically to every listener in the room).
- **Native Rust Audio Engine**: `symphonia` decoding, `rubato` resampling, lock-free `ringbuf` ring buffer, optional audio normalization, automatic queue prefetching (2 GB local LRU cache), OS media keys, and hot audio device switching (WASAPI / PipeWire-ALSA / CoreAudio).
- **Keep or Discard Tracks**: Received tracks are erased when you leave the room, or earlier if the room's music exceeds 2 GB. Choose to keep them on first launch to copy them to a folder of your choice, or save them one by one with the "Enregistrer" button.
- **Tight Sync & Host Failover**: Monotonic clock synchronization, automatic drift correction, strict majority vote-to-skip (or instant skip for the track owner), and automatic host failover if the host disconnects.
- **Saved Channels, History & Favorites**: Jump back into recent rooms from **Mes Salons**, browse session history, and bookmark favorite tracks locally.

### Download & Installation

#### 1. Install the Desktop App (Windows, Linux, macOS)
Download the installer for your OS from the **[Releases](../../releases)** page or **[GitHub Actions](../../actions)** build artifacts:
- **Windows**: `.exe` (NSIS) or `.msi` installer
- **Linux**: `.AppImage` or `.deb`
- **macOS**: `.dmg` (Apple Silicon)

#### 2. Optional Dependency for YouTube / SoundCloud / Spotify: `yt-dlp`
Local file sharing works without `yt-dlp`, while `!play` requires `yt-dlp` in your `PATH` (a startup banner alerts you if it is missing):

- **Windows (PowerShell / Terminal)**:
  ```powershell
  winget install yt-dlp.yt-dlp
  ```
- **Linux**:
  ```bash
  # Arch Linux
  sudo pacman -S yt-dlp
  # Debian / Ubuntu
  sudo apt install yt-dlp
  # Fedora
  sudo dnf install yt-dlp
  ```
- **macOS (Homebrew)**:
  ```bash
  brew install yt-dlp
  ```

### How to Use

1. **Create a room**: Enter your display name, pick **Privé** (with optional password) or **Public**, type a room name, and click **Ouvrir en Privé** / **Ouvrir en Public**.
2. **Invite friends**: Click **Copier le ticket** in the top bar and share it with your friends.
3. **Join a room**: Paste a ticket in **Rejoindre avec un ticket** (plus password if protected), or join directly from **Salons Publics en direct** / **Mes Salons**.
4. **Audio output & settings**: Use the top-right device picker to hot-switch your audio interface (WASAPI, PipeWire/ALSA, CoreAudio), and open **Réglages** to toggle protected connection or audio normalization.
5. **Queue music**:
   - Drag & drop audio files anywhere in the window (or use **Ajouter un fichier**).
   - Or run chat commands (both `!` and `m!` prefixes are supported).

### Chat Commands

| Command | Action | Scope |
| :--- | :--- | :--- |
| `!play <URL or search>` | Resolves YouTube, SoundCloud, Spotify link, or search query and adds to queue | Room (via host) |
| `!skip` | Instant skip for track owner, or casts a strict-majority skip vote | Room |
| `!pause` / `!resume` | Pauses or resumes synchronized playback for everyone | Room |
| `!queue` | Displays the upcoming queue | Local only |
| `!np` | Shows the current track, source, and true audio format | Local only |
| `!help` | Displays the command reference card | Local only |

*(All commands also accept the `m!` prefix, e.g. `m!play`, `m!skip`.)*

### Build from Source

Requirements: **Rust (stable)**, **Node.js 20+**, and on Linux `webkit2gtk-4.1`, `gtk3`, `alsa-lib`.

```bash
git clone https://github.com/nujabesk-prog/Your-music-sucks.git
cd Your-music-sucks
npm install

# Run in development mode
npm run tauri dev

# Build native installer (Windows .exe/.msi, Linux .AppImage/.deb, macOS .dmg)
npm run tauri build
```

---

## Architecture

- `src/` — React 19 + TypeScript (strict) + Tailwind CSS v4 + Zustand (`Lobby`, `TopBar`, `ChannelsRail`, `VinylStage`, `RightPanel`, `SettingsModal`, `DropOverlay`)
- `src-tauri/src/room.rs` — Authoritative `RoomState`, queue, `GossipMessage`, strict vote-skip & host failover
- `src-tauri/src/audio.rs` & `audio_decode.rs` — Lock-free real-time `cpal` + `ringbuf` + `symphonia` + `rubato` audio engine with normalization
- `src-tauri/src/media_keys.rs` — OS media key integration (`souvlaki`)
- `src-tauri/src/storage.rs` — Persistent local identity, saved channels, favorites, user settings & 2 GB LRU blob cache
- `src-tauri/src/ytdlp.rs` — Async `yt-dlp` wrapper & Spotify oEmbed resolver
- `src-tauri/src/p2p.rs`, `p2p_sync.rs`, `p2p_runtime.rs`, `p2p_directory.rs` — Decentralized networking (`iroh-gossip` + `iroh-blobs`), public room directory, monotonic `Instant` clock sync & heartbeat sync
- `src-tauri/src/commands.rs` — Tauri v2 command & event boundary
