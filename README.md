# SoundCloud Desktop Client

A lightweight, native desktop client for SoundCloud built with Rust, GTK4, Libadwaita, and MPV. Available for Linux and Windows.

---

## Why Use This Client

- **Low resource usage**: Native Rust binary using ~70–100 MB RAM — no Electron runtime or browser tab overhead.
- **Direct audio pipeline**: Hardware-accelerated playback through MPV (PipeWire/PulseAudio/ALSA on Linux, WASAPI on Windows) with frame-accurate seeking and optional dynamic audio normalization.
- **Native OS integration**: First-class support for hardware media keys, lock screen controls, Discord Rich Presence, and opening SoundCloud links directly in the running app.
- **Offline & stateful listening**: Save tracks locally for offline playback, place named bookmarks on any waveform, and resume your exact timestamp automatically across restarts.

---

## Key Features

### Playback & Audio
- **Interactive waveform**: Custom Cairo-rendered waveform with click-and-drag scrubbing, exact seeking, hover timestamp previews, and visual comment/bookmark markers.
- **Playback controls**: Pitch-preserving speed control (`0.5x` – `2.5x`), sleep timer (timed fade-out or stop at end of track), queue management (Up Next, shuffle, repeat off/all/one), and compact mini-player mode.
- **Persistent state**: Automatically restores your active track, exact playback timestamp, volume, shuffle/repeat settings, and window size across restarts.

### Library, Discovery & Tools
- **Two-way account sync**: Syncs liked tracks, playlists, and your personalized stream with SoundCloud, backed by a fast local SQLite cache.
- **Offline stash**: Download tracks locally for zero-latency offline playback.
- **Named timestamp bookmarks**: Press `B` to save labeled bookmarks on a track, view them on the waveform hover pill, and click to jump directly to that timestamp.
- **Full SoundCloud browsing**: Search tracks, playlists, and artists (or paste any SoundCloud URL directly into the search bar to open it); browse artist profiles, timed comments, notifications, direct messages, and upload tracks.

### Desktop Integration
- **System media controls**: Full MPRIS D-Bus integration on Linux and Windows System Media Transport Controls (SMTC) on Windows 10/11 for keyboard media shortcuts, flyout overlays, and lock screen playback controls.
- **Discord Rich Presence**: Displays `Listening to SoundCloud` with track title, artist, cover art, live timestamp progress bar, and a track link button (toggleable in Settings).
- **Background desktop notifications**: Optional native track-change notifications when playing in the background.
- **Open SoundCloud links in app**: Handles `soundcloud://` links on Linux and Windows, plus an optional Linux link router in Settings that intercepts `soundcloud.com` and `on.soundcloud.com` links when the app is running in the background while forwarding all other URLs to your default browser.
- **Automatic browser login**: Detects and decrypts active SoundCloud sessions across Firefox, Zen, LibreWolf, Floorp, Waterfox, Chrome, Chromium, Helium, Brave, Edge, Vivaldi, Opera/Opera GX, Thorium, and Arc (including Flatpak/Snap on Linux and DPAPI/AES-GCM on Windows), storing credentials securely in the system keyring. Manual `oauth_token` sign-in and guest streaming are also supported.
- **Clean interface**: Carbon Monochrome & Obsidian Dark themes, collapsible sidebar, and full English + Arabic (RTL) text rendering.

---

## Downloads (`v1.0.0`)

| Platform | Asset | Notes |
| :--- | :--- | :--- |
| **Windows (64-bit)** | [`soundcloud-v1.0.0-windows-x86_64.zip`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v1.0.0/soundcloud-v1.0.0-windows-x86_64.zip) | Portable bundle including `soundcloud.exe`, `mpv.exe`, GTK4/Libadwaita DLLs, bundled fonts, and `run.bat`. |
| **Windows (Exe Only)** | [`soundcloud.exe`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v1.0.0/soundcloud.exe) | Standalone update executable for existing portable installs. |
| **Linux (64-bit)** | [`soundcloud-v1.0.0-linux-x86_64.tar.gz`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v1.0.0/soundcloud-v1.0.0-linux-x86_64.tar.gz) | Pre-built `soundcloud` binary (automatically creates desktop entry, icon, and `soundcloud://` handler on first launch). |

---

## Installation

### Windows
1. Download [`soundcloud-v1.0.0-windows-x86_64.zip`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v1.0.0/soundcloud-v1.0.0-windows-x86_64.zip).
2. Extract the archive anywhere.
3. Launch `soundcloud.exe` (or `run.bat`).

### Linux (Pre-built)
Requires `gtk4`, `libadwaita`, and `mpv` installed on your system.

```bash
tar -xzf soundcloud-v1.0.0-linux-x86_64.tar.gz
install -Dm755 soundcloud ~/.local/bin/soundcloud
soundcloud
```

### Arch Linux / CachyOS (`PKGBUILD`)
```bash
git clone https://github.com/adamsolit/soundcloud-in-rust.git
cd soundcloud-in-rust
makepkg -si
```

### Build from Source
```bash
git clone https://github.com/adamsolit/soundcloud-in-rust.git
cd soundcloud-in-rust
cargo build --release
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `Left` / `Right` | Seek 5 seconds backward / forward |
| `Up` / `Down` | Volume up / down (±5%) |
| `M` | Mute / Unmute |
| `Shift + N` / `Shift + P` | Next / Previous track |
| `B` | Add named bookmark at current timestamp |
| `Ctrl + F` | Focus search |
| `Ctrl + B` / `F9` | Toggle sidebar |
| `Ctrl + M` | Toggle compact mini-player |
| `Ctrl + Shift + T` | Switch theme |
| `Ctrl + W` | Go back / close subview |
| `F1` / `Ctrl + ?` | Show keyboard shortcuts |
| `Ctrl + Q` | Quit |

---

## Contributors

- **adamsolit** ([@adamsolit](https://github.com/adamsolit)) — Project Creator & Maintainer
- **abodyfawaz** ([@abodyfawaz](https://github.com/abodyfawaz))
- **Antigravity** ([Google DeepMind](https://deepmind.google)) — AI Pair Programmer

---

## License

MIT
