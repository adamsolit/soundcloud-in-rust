# SoundCloud Desktop Client

A native SoundCloud desktop client for **Linux** and **Windows**, written in **Rust** with **GTK4**, **Libadwaita**, and **MPV**. Built as a fast, low-memory alternative to running SoundCloud in a browser tab or an Electron wrapper.

---

## Highlights

- **Native performance**: Compiled Rust binary using ~70–100 MB RAM with instant startup — no bundled browser engine.
- **MPV audio pipeline**: Direct playback through PipeWire, PulseAudio, or ALSA on Linux and WASAPI on Windows, with frame-accurate seeking and optional dynamic loudness normalization.
- **OS media controls**: Full **MPRIS** support on Linux and **Windows SMTC** on Windows 10/11 for hardware media keys, system overlays, and lock screen playback controls.
- **Discord Rich Presence**: Displays `Listening to SoundCloud` with track title, artist, cover art, live progress bar, and a direct track link (toggleable in Settings).
- **Open SoundCloud links in app**: Handles `soundcloud://` links on Linux and Windows, pastes SoundCloud URLs directly into Search, and includes an optional Linux link router in Settings to open `soundcloud.com` / `on.soundcloud.com` links in the running app while forwarding other links to your browser.
- **One-click browser sign-in**: Finds an active SoundCloud session across major Chromium and Firefox-based browsers on Linux and Windows, storing credentials in the OS keyring. Browser cookies are only read when you click Auto-Detect. Manual `oauth_token` login and guest streaming are also supported.

---

## Features

### Playback & Waveform
- **Interactive Cairo waveform** that grows under the pointer, with click-and-drag scrubbing, exact seeking, hover timestamp previews, and visual comment/bookmark markers.
- **Playback controls**: Pitch-preserving speed (`0.5x`–`2.5x`), sleep timer (timed fade-out or stop after current track), queue management (Up Next, shuffle, repeat off/all/one), and compact mini-player (`Ctrl + M`).
- **Full state persistence**: Automatically restores your active track, exact timestamp, volume, shuffle/repeat settings, and window size/maximized state across restarts.

### Library & Browsing
- **Picks up where you left off**: The queue survives a restart, and tracks over 15 minutes continue from where you stopped.
- **Find and arrange**: Filter and sort likes, history, downloads and playlists, and drag to reorder the queue or your own playlists.
- **Keeps playing**: Optionally continues with similar tracks when the queue ends, and stays in the system tray when you close the window.
- **Two-way SoundCloud sync**: Keeps likes, playlists, and your personalized stream synchronized with a local SQLite cache for fast loading.
- **Offline downloads**: Save tracks as regular audio files (progressive or HLS, no extra tools needed) and play them without a connection.
- **Updates from the app**: Settings looks for a new version and installs it, on Windows and Linux.
- **Named waveform bookmarks**: Press `B` to drop labeled timestamps on any track and click to jump straight back to them.
- **Full browsing & social**: Search tracks, playlists, and artists (or paste any SoundCloud URL directly into the search bar), view artist profiles, read timed comments, check notifications and direct messages, and upload tracks.

### Interface & Desktop
- **Background notifications**: Optional native track-change notifications when playing in the background.
- **Interface & layout**: Carbon Monochrome dark interface, collapsible sidebar (`Ctrl + B`), and clean mixed English + Arabic (RTL) metadata rendering.

---

## Downloads (`v2.0.1`)

| Platform | Package | Details |
| :--- | :--- | :--- |
| **Windows (64-bit)** | [`soundcloud-v2.0.1-windows-x86_64.zip`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v2.0.1/soundcloud-v2.0.1-windows-x86_64.zip) | Self-contained portable folder (`soundcloud.exe`, `mpv.exe`, GTK4/Libadwaita DLLs, fonts, `run.bat`). |
| **Windows (Executable)** | [`soundcloud.exe`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v2.0.1/soundcloud.exe) | Standalone update binary to replace `soundcloud.exe` inside an existing portable folder. |
| **Linux (64-bit)** | [`soundcloud-v2.0.1-linux-x86_64.tar.gz`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v2.0.1/soundcloud-v2.0.1-linux-x86_64.tar.gz) | Pre-built `soundcloud` binary (auto-installs desktop entry, icon, and `soundcloud://` handler on first launch). |

---

## Installation

### Windows
1. Download and extract [`soundcloud-v2.0.1-windows-x86_64.zip`](https://github.com/adamsolit/soundcloud-in-rust/releases/download/v2.0.1/soundcloud-v2.0.1-windows-x86_64.zip).
2. Launch `soundcloud.exe` (or `run.bat`).

### Linux (Pre-built Binary)
Requires system `gtk4`, `libadwaita`, and `mpv`:

```bash
tar -xzf soundcloud-v2.0.1-linux-x86_64.tar.gz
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
| `Ctrl + W` | Go back / close subview |
| `F1` / `Ctrl + ?` | Open keyboard shortcuts reference |
| `Ctrl + Q` | Quit |

---

## Contributors

- **adamsolit** ([@adamsolit](https://github.com/adamsolit)) — Creator & Maintainer
- **abodyfawaz** ([@abodyfawaz](https://github.com/abodyfawaz)) - Bug Tester
- **Antigravity** ([Google DeepMind](https://deepmind.google)) — AI Pair Programmer

---

## License

MIT
