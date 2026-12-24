# Your music sucks

[Français](README.md) · **English**

**Your music sucks** is a lightweight desktop app for listening to music together, at the same time, each from home, with no loss of quality.

Open a virtual room, public or private, and invite your friends with a ticket. Everyone adds tracks to the queue:

- **a file from your computer**, sent to everyone with no loss of quality;
- **a link** from YouTube or SoundCloud, **or a YouTube search**: the app downloads the track and sends it to the whole room;
- **a live set**: your guitar, your microphone or Ableton, as you play.

Playback is synchronized: everyone hears the same thing at the same moment. You talk in the chat and vote to skip other people's tracks.

Received tracks are deleted when you leave the room, unless you choose to keep them in a folder.

No account to create and no server to host: by default, chat and tracks go, encrypted, through [Iroh](https://www.iroh.computer)'s public relays.

Available for Linux, Windows and macOS, in French and English. Current version: 0.2.3.

> Everyone in a room must use the same version. 0.2.0 cannot read the short tickets of 0.2.1.

## Install

Download the file for your system and open it. Nothing else to install.

| System | File |
| :--- | :--- |
| Windows 10 and 11 | [`.exe`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-windows.exe) |
| macOS, Apple silicon (M1 and later) | [`.dmg`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-macos.dmg) |
| Fedora | [`.rpm`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-linux.rpm) |
| Debian, Ubuntu, Mint | [`.deb`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-linux.deb) |
| Arch and other Linux | [`.AppImage`](https://github.com/nujabesk-prog/Your-music-sucks/releases/latest/download/Your-music-sucks-linux.AppImage) |

### If your computer shows a warning

The app has no paid signature, so Windows and macOS warn that they don't know its author. Only go ahead if you downloaded it from here.

- **Windows**, “Windows protected your PC”: click **More info**, then **Run anyway**.
- **macOS**, the app won't open: close the warning without moving the app to the Trash. Within an hour, open **System Settings**, then **Privacy & Security**, and click **Open Anyway** at the bottom of the page. You only do this once.
- **AppImage**, nothing starts: allow it to run, in the file's properties or with this command.

```bash
chmod +x Your-music-sucks-linux.AppImage
```

### YouTube, SoundCloud and Spotify

On the first link, the host's app downloads [yt-dlp](https://github.com/yt-dlp/yt-dlp) (about 40 MB), then keeps it up to date. If yt-dlp is already installed on your computer, the app can use that one. Local files don't need it.

### Update

When a new version comes out, the app tells you on the home screen. Download the new file and install it over the old one.

To find out, it asks GitHub for the latest version number each time it starts. GitHub sees your IP address, as with any visit, and the app's name, nothing else. Nothing is downloaded or installed on its own.

### Uninstall

To leave nothing behind, first open **Settings** and click **Delete…** next to **Delete all data**. The app deletes yt-dlp and everything it keeps on the computer, then closes. Your downloaded tracks stay in your folder. Then remove the app like any other.

## Use

The interface comes in English and French. It follows your system language; to change it, open **Settings**, then **Langue / Language**.

1. **Create a room**: pick a nickname and a room name, leave **Private** selected, then click **Open as private**.
2. **Invite**: click **Copy ticket** and send it to your friends. It is a short code, like `K7QX2-M9RT0`, that you can also read out loud.
3. **Join**: paste or type the ticket under **Join with a ticket**, then click **Join**.
4. **Add music**: drop a file into the window (FLAC, WAV, AIFF, ALAC, MP3, OGG, AAC) or type `!play` in the chat.

In the **Queue** tab, the host picks the playing order: **Take turns** (one track per person, the default) or **Free** (order of addition, which the host can change). You can remove your own tracks, and the host can remove any.

On a modest computer, turn on **Plain mode** in **Settings**: it removes animations and decorative effects without touching the sound.

The **Theme** setting changes the look: **Modern**, or **Retro**, inspired by the Konsole terminal, with no graphic effects.

To add what you hear to your last.fm profile, open **Settings** and click **Connect** next to **last.fm**. Everyone links their own account. A track counts if it lasts more than 30 seconds and you listened to half of it, or 4 minutes.

| Command | Effect |
| :--- | :--- |
| `!play <link or search>` | Adds a track to the queue |
| `!live` / `!live --20` | Plays your audio input live when your turn comes, with 20 seconds to get ready |
| `!endlive` | Ends the live (host and performer) |
| `!skip` | Skips your own track, or votes to skip someone else's |
| `!pause` / `!resume` | Pauses or resumes for the whole room |
| `!queue` | Shows the queue |
| `!np` | Shows the current track and its format |
| `!help` | Shows the help |

### Play live

Type `!live` to take a turn in the queue. When it comes, the whole room hears your audio input: a guitar plugged into an audio interface, a microphone, Ableton... `!live --20` gives you 20 seconds to get ready, counted from the start of your turn (60 at most).

Get ready whenever you like, even during someone else's track: click **Input** at the top of the window, pick the input and check its level with **Test the level**. A device you plug in shows up in the list by itself. For a guitar or a microphone, pick its jack on the interface (**Jack 1** or **Jack 2**): it plays on both sides.

The live ends with `!endlive`, typed by you or the host, or after 60 seconds without sound. The input is only listened to during your live sets and your tests, and a red sign reminds you of it.

Turn on **Hear myself** to listen to yourself in the app, during the test and during your live sets. With a microphone, wear headphones to avoid feedback. The sound goes through the computer, so it comes with a slight delay: if your interface has direct monitoring (“Direct Monitor”), that stays faster.

To send what a program such as Ableton is playing:

- **Windows**: pick **Computer sound**. Everything your computer plays then goes to the room, notifications included. A program set to ASIO bypasses Windows: set it to **MME/DirectX** or **WASAPI**, or use a virtual audio cable such as [VB-CABLE](https://vb-audio.com/Cable/).
- **Linux**: pick **Computer sound**. You need PipeWire or PulseAudio, with the `pactl` and `parec` commands (package `pulseaudio-utils`, or `libpulse` on Arch).
- **macOS**: install a virtual audio cable such as [BlackHole](https://github.com/ExistentialAudio/BlackHole), send the program's sound to it, then pick it as the input.

The sound is sent as FLAC, lossless, straight to each listener: allow about 1 Mbit/s of upload per person. A 24-bit source needs close to 3 Mbit/s; a listener whose connection can't keep up gets a 16-bit version. The delay is about half a second, plus the travel time over the Internet.

## Build it yourself

Not needed to listen to music: these steps are for changing the app.

### 1. Install the tools

You need Git, Node.js 20 or later and Rust 1.95 or later.

**Arch Linux**

```bash
sudo pacman -S --needed base-devel git webkit2gtk-4.1 gtk3 alsa-lib nodejs npm
```

**Debian / Ubuntu**

```bash
sudo apt install build-essential curl git pkg-config libwebkit2gtk-4.1-dev libasound2-dev
```

Also install [Node.js](https://nodejs.org/en/download): the packaged version may be too old.

**Windows and macOS**: follow the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/), then install [Node.js](https://nodejs.org/en/download) and [Git](https://git-scm.com/downloads).

**Rust**, on Linux and macOS, if it is not installed yet:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Reopen the terminal, then check the version:

```bash
rustc --version
```

### 2. Get the code

```bash
git clone https://github.com/nujabesk-prog/Your-music-sucks.git
```

```bash
cd Your-music-sucks
```

### 3. Build

```bash
npm ci
```

```bash
npm run tauri build -- --no-bundle
```

The first build takes several minutes.

### 4. Run

Linux and macOS:

```bash
./src-tauri/target/release/your-music-sucks
```

Windows:

```powershell
.\src-tauri\target\release\your-music-sucks.exe
```

### last.fm (optional)

An app you build yourself sends nothing to last.fm, unless you give it an [API key](https://www.last.fm/api/account/create) through the `LASTFM_API_KEY` and `LASTFM_API_SECRET` variables at build time. In GitHub Actions, these are two repository secrets with the same names.

## Develop

Run the app in development mode:

```bash
npm run tauri dev
```

Run the tests, after `npm run build`:

```bash
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

The interface is in `src/` (React, TypeScript). The audio engine and networking are in `src-tauri/src/` (Rust, Iroh).

After adding or updating a dependency, rebuild the licenses file:

```bash
npm run licenses
```

## License

© 2026 [nujabesk-prog](https://github.com/nujabesk-prog) and [Jouldi](https://github.com/Jouldi).

Free software under the [GNU AGPL, version 3 or later](LICENSE), without any warranty. You can use it, change it and share it. If you distribute a modified version, or offer it online, you must also publish its code under this license.

The libraries and fonts shipped with the app keep their own licenses, gathered in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
