# Vinyl P2P

**Application desktop cross-platform (Windows, Linux, macOS) d'écoute musicale P2P lossless sans serveur central.**  
**Cross-platform desktop app (Windows, Linux, macOS) for serverless, bit-exact P2P synchronized music listening.**

[🇫🇷 Version Française](#-version-française) · [🇬🇧 English Version](#-english-version)

---

## 🇫🇷 Version Française

### Présentation

**Vinyl P2P** permet à un petit groupe d'amis de créer un salon musical en **peer-to-peer pur** (sans VPS ni serveur à héberger) grâce à **Iroh** (`iroh-gossip` + `iroh-blobs`), avec un moteur audio natif en Rust (`symphonia` + `rubato` + `ringbuf` + `cpal`) qui contourne complètement le moteur audio du navigateur.

### Fonctionnalités principales

- **P2P sans serveur central (Iroh)** : Connexion directe entre amis via un simple ticket (`vinyl1:...`), avec relais publics Iroh automatiques en secours pour traverser les NAT/box internet.
- **Partage bit-exact (`iroh-blobs`)** : Glissez-déposez vos fichiers **FLAC, WAV, AIFF, ALAC, MP3, OGG, Opus ou AAC** dans la fenêtre — ils sont transférés au bit près sans recompression. Les badges reflètent toujours la vraie qualité (`LOSSLESS FLAC 44.1kHz`, `MP3 320k`, `YOUTUBE`, etc.).
- **YouTube, SoundCloud & Spotify sans pub** : Distribution unifiée par l'hôte via `yt-dlp` + `iroh-blobs` (tous les pairs lisent exactement le même fichier). Les liens Spotify sont automatiquement résolus via l'endpoint public oEmbed puis téléchargés via `yt-dlp`.
- **Moteur Audio Natif Rust** : Décodage `symphonia`, rééchantillonnage propre `rubato`, tampon circulaire lock-free `ringbuf`, sortie directe `cpal` (WASAPI / PipeWire-ALSA / CoreAudio) avec changement de carte son à chaud.
- **Synchronisation précise sur horloge monotone (`Instant`)** : Calibrage `Ping`/`Pong` au RTT minimal, **Ready Check** (timeout 5 s), démarrage planifié adapté au RTT maximal et **Heartbeat Sync** toutes les 5 s (recalage silencieux si dérive > 100 ms).
- **Vote-to-Skip rigoureux** : Skip immédiat pour l'auteur du morceau, sinon majorité stricte `(pairs / 2) + 1` liée au `track_id` actif, avec recalcul immédiat en cas de déconnexion d'un pair.

### Téléchargement & Installation

#### 1. Installer l'application (Windows, Linux, macOS)
Téléchargez l'installeur correspondant à votre système depuis l'onglet **[Releases](../../releases)** ou les artefacts **[GitHub Actions](../../actions)** :
- **Windows** : `Vinyl P2P_x.x.x_x64-setup.exe` (NSIS) ou `.msi`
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

1. **Créer un salon** : Entrez votre pseudo, donnez un nom au salon et cliquez sur **Ouvrir le salon**.
2. **Inviter vos amis** : Cliquez sur **Copier le ticket** dans la barre supérieure et envoyez le ticket `vinyl1:...` à vos amis.
3. **Rejoindre un salon** : Entrez votre pseudo, collez le ticket dans **Rejoindre avec un ticket** et cliquez sur **Rejoindre**.
4. **Choisir votre sortie audio** : Utilisez le sélecteur en haut à droite pour basculer à chaud entre vos cartes son / casques (WASAPI, PipeWire, CoreAudio).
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
git clone https://github.com/<votre-compte>/vinyl-p2p.git
cd vinyl-p2p
npm install

# Lancer en mode développement
npm run tauri dev

# Compiler l'installeur natif (Windows .exe/.msi, Linux .AppImage/.deb, macOS .dmg)
npm run tauri build
```

---

## 🇬🇧 English Version

### Overview

**Vinyl P2P** lets a small group of friends host and join a synchronized music room over **pure peer-to-peer** (no VPS or central server required) powered by **Iroh** (`iroh-gossip` + `iroh-blobs`), paired with a native Rust audio engine (`symphonia` + `rubato` + `ringbuf` + `cpal`) that completely bypasses browser audio.

### Key Features

- **Serverless P2P (Iroh)**: Direct peer-to-peer connections via a single room ticket (`vinyl1:...`), with automatic public Iroh relay fallback for seamless NAT traversal.
- **Bit-Exact File Sharing (`iroh-blobs`)**: Drag & drop **FLAC, WAV, AIFF, ALAC, MP3, OGG, Opus, or AAC** files directly into the window — transferred bit-for-bit with zero recompression. Quality badges always reflect the true format (`LOSSLESS FLAC 44.1kHz`, `MP3 320k`, `YOUTUBE`, etc.).
- **Ad-Free YouTube, SoundCloud & Spotify**: Unified host distribution via `yt-dlp` + `iroh-blobs` so every peer plays the exact same audio bytes. Spotify links are automatically resolved through the public oEmbed endpoint and fetched via `yt-dlp`.
- **Native Rust Audio Engine**: `symphonia` decoding, `rubato` high-quality resampling, lock-free `ringbuf` ring buffer, and direct `cpal` output (WASAPI / PipeWire-ALSA / CoreAudio) with hot device switching.
- **Monotonic Clock Sync (`Instant`)**: Min-RTT `Ping`/`Pong` clock offset calibration, 5-second **Ready Check**, RTT-aware scheduled start, and 5-second **Heartbeat Sync** (silent seek correction when drift > 100 ms).
- **Strict Vote-to-Skip**: Instant `OwnerSkip` for the track requester; otherwise strict majority `(peers / 2) + 1` bound to the active `track_id`, with immediate quorum recalculation when a peer disconnects.

### Download & Installation

#### 1. Install the Desktop App (Windows, Linux, macOS)
Download the installer for your OS from the **[Releases](../../releases)** page or **[GitHub Actions](../../actions)** build artifacts:
- **Windows**: `Vinyl P2P_x.x.x_x64-setup.exe` (NSIS) or `.msi`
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

1. **Create a room**: Enter your display name, type a room name, and click **Ouvrir le salon**.
2. **Invite friends**: Click **Copier le ticket** in the top bar and share the `vinyl1:...` ticket.
3. **Join a room**: Enter your display name, paste the ticket into **Rejoindre avec un ticket**, and click **Rejoindre**.
4. **Select audio output**: Use the top-right device picker to hot-switch your audio interface (WASAPI, PipeWire/ALSA, CoreAudio).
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
git clone https://github.com/<your-account>/vinyl-p2p.git
cd vinyl-p2p
npm install

# Run in development mode
npm run tauri dev

# Build native installer (Windows .exe/.msi, Linux .AppImage/.deb, macOS .dmg)
npm run tauri build
```

---

## Architecture

- `src/` — React 19 + TypeScript (strict) + Tailwind CSS v4 + Zustand (pure visual mirror of Rust state)
- `src-tauri/src/room.rs` — Authoritative `RoomState`, queue, `GossipMessage`, strict vote-skip & disconnect quorum
- `src-tauri/src/audio.rs` & `audio_decode.rs` — Lock-free real-time `cpal` + `ringbuf` + `symphonia` + `rubato` audio engine
- `src-tauri/src/ytdlp.rs` — Async `yt-dlp` wrapper & Spotify oEmbed resolver
- `src-tauri/src/p2p.rs`, `p2p_sync.rs`, `p2p_runtime.rs` — Iroh 1.7 (`iroh-gossip` + `iroh-blobs`), `RoomTicket`, monotonic `Instant` clock sync, Ready Check & Heartbeat Sync
- `src-tauri/src/commands.rs` — Tauri v2 command & event boundary
