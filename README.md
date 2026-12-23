# Your music sucks

[English version](README.en.md)

Écoutez de la musique à plusieurs, en même temps et sans perte de qualité. Partagez vos fichiers ou un lien YouTube, SoundCloud... et votez pour passer les morceaux des autres. Pas de serveur à héberger.

Application de bureau pour Linux, Windows et macOS. Version actuelle : 0.2.0, à compiler soi-même.

> Tous les membres d'un salon doivent utiliser la même version. La 0.1.0 ne peut pas rejoindre un salon ouvert avec la 0.2.0.

## Installer

### 1. Installer les outils

Il faut Git, Node.js 20 ou plus et Rust 1.95 ou plus.

**Arch Linux**

```bash
sudo pacman -S --needed base-devel git webkit2gtk-4.1 gtk3 alsa-lib nodejs npm yt-dlp deno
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

### YouTube, SoundCloud et Spotify (facultatif)

`!play` a besoin de [yt-dlp](https://github.com/yt-dlp/yt-dlp/wiki/Installation), et de [Deno](https://docs.deno.com/runtime/getting_started/installation/) pour bien fonctionner avec YouTube. Les fichiers locaux marchent sans.

## Mettre à jour

Dans le dossier du projet :

```bash
git pull
```

Puis reprenez à l'étape 3.

## Utiliser

L'interface existe en français et en anglais. Elle suit la langue de votre système ; pour en changer, ouvrez les **Réglages**, puis **Langue / Language**.

1. **Créer un salon** : choisissez un pseudo et un nom de salon, laissez **Privé**, puis cliquez sur **Ouvrir en Privé**.
2. **Inviter** : cliquez sur **Copier le ticket** et envoyez-le à vos amis.
3. **Rejoindre** : collez le ticket dans **Rejoindre avec un ticket**, puis cliquez sur **Rejoindre**.
4. **Ajouter de la musique** : glissez un fichier dans la fenêtre (FLAC, WAV, AIFF, ALAC, MP3, OGG, AAC) ou tapez `!play` dans le chat.

Dans l'onglet **File**, l'hôte choisit l'ordre de passage : **Chacun son tour** (un morceau par personne, par défaut) ou **Libre** (ordre d'ajout, que l'hôte peut changer). Chacun peut retirer ses morceaux, et l'hôte tous.

Les morceaux reçus sont effacés à la sortie du salon, sauf si vous choisissez de les garder.

Sur un ordinateur modeste, activez **Mode sobre** dans les **Réglages** : il retire les animations et les effets décoratifs, sans toucher au son.

Le réglage **Thème** change l'apparence : **Moderne**, ou **Rétro**, inspiré du terminal Konsole, sans effet graphique.

| Commande | Effet |
| :--- | :--- |
| `!play <lien ou recherche>` | Ajoute un morceau à la file |
| `!skip` | Passe votre morceau, ou vote pour passer celui d'un autre |
| `!pause` / `!resume` | Met en pause ou reprend pour tout le salon |
| `!queue` | Affiche la file d'attente |
| `!np` | Affiche le morceau en cours et son format |
| `!help` | Affiche l'aide |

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
