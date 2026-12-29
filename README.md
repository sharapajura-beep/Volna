<div align="center">

<img src="assets/icon.svg" width="112" height="112" alt="Volna icon">

# Volna

**A native Spotify client in Rust, dressed in liquid glass.**

Your library, search and playback controls in a fast native window. No browser engine.

[![Download for macOS](https://img.shields.io/badge/Download-macOS-50f6bc?style=for-the-badge&logo=apple&logoColor=white&labelColor=041d20)](https://github.com/sharapajura-beep/Volna/releases/latest/download/Volna-macOS.dmg)
[![Download for Windows](https://img.shields.io/badge/Download-Windows-50f6bc?style=for-the-badge&labelColor=041d20)](https://github.com/sharapajura-beep/Volna/releases/latest/download/Volna-Windows-Setup.exe)

[All releases](https://github.com/sharapajura-beep/Volna/releases) · [Features](#features) · [Build from source](#build-from-source)

<img src="docs/home.jpg" width="840" alt="Volna home screen with album covers, liked songs and the player bar">

</div>

> [!WARNING]
> **Built-in playback does not work for many accounts, including Premium ones.** Spotify is phasing out the audio keys that librespot-based players need, so tracks load but stay silent (`error audio key 0 1`). Volna cannot fix this on its side. See [librespot issue #1649](https://github.com/librespot-org/librespot/issues/1649).

## Install

Playback requires a **Spotify Premium** account.

### macOS

macOS 11 or later, Apple Silicon and Intel.

1. Download [Volna-macOS.dmg](https://github.com/sharapajura-beep/Volna/releases/latest/download/Volna-macOS.dmg) and drag **Volna** to **Applications**.
2. Open it. The build is not notarized by Apple, so macOS blocks the first launch.
3. Go to **System Settings → Privacy & Security**, click **Open Anyway** next to Volna, and confirm. This is needed only once.

### Windows

Windows 10 or 11, 64-bit.

1. Download and run [Volna-Windows-Setup.exe](https://github.com/sharapajura-beep/Volna/releases/latest/download/Volna-Windows-Setup.exe). It installs for the current user and needs no administrator rights.
2. The installer is not code-signed. If SmartScreen appears, click **More info → Run anyway**.

Each release includes `SHA256SUMS.txt` for checking the downloads.

### First launch

Click the sign-in button. Spotify opens in your browser, and after you approve access Volna loads your library. The session is saved for the next launch.

The interface is currently in Russian.

## Features

- **Built-in playback.** Volna streams through [librespot](https://github.com/librespot-org/librespot) and appears in Spotify Connect as its own device, on accounts where Spotify still allows it.
- **Your library.** Liked songs, albums, playlists and recently played tracks, all with cover art.
- **Search that widens by itself.** Volna checks your library as you type. If nothing matches, it searches all of Spotify. Press <kbd>Enter</kbd> to search Spotify right away.
- **Spotify Connect.** Move playback to your phone, speaker or computer from the player bar.
- **Liquid glass.** GPU shaders refract and blur the window background, highlights follow the cursor, and colors come from the current album cover.
- **Keeps working under rate limits.** When the Spotify Web API asks clients to wait, liked songs, albums and search continue through the built-in player session.

| Shortcut | Action |
| --- | --- |
| <kbd>⌘ K</kbd> / <kbd>Ctrl K</kbd> | Focus search |
| <kbd>Enter</kbd> | Search all of Spotify |
| <kbd>Esc</kbd> | Close the device menu |

## Build from source

Install [Rust](https://rustup.rs), then run:

```sh
git clone https://github.com/sharapajura-beep/Volna.git
cd Volna
cargo run --release
```

Run the tests with `cargo test --workspace`.

To build the installers:

```sh
# macOS → dist/Volna-macOS.dmg
cargo build --release
packaging/macos/build-dmg.sh target/release/volna dist

# Windows, with Inno Setup 6 → dist\Volna-Windows-Setup.exe
cargo build --release
iscc /DVersion=0.1.0 packaging\windows\volna.iss
```

Pushing a `vX.Y.Z` tag that matches the version in `Cargo.toml` builds both installers and publishes a release.

### Project layout

| Path | Contents |
| --- | --- |
| `src/ui.rs`, `src/ui/` | Interface, glass surfaces and transitions |
| `src/backend.rs` | Commands and events between the interface and Spotify |
| `src/player.rs` | Built-in player and Spotify Connect |
| `src/library.rs` | Library and search through the player session |
| `src/spotify_api.rs` | Spotify Web API client |
| `packaging/` | Installers for macOS and Windows |

## Credits

- [egui](https://github.com/emilk/egui) for the interface and [librespot](https://github.com/librespot-org/librespot) for playback.
- [egui-glass](https://github.com/heonny/egui-glass) for the glass renderer, adapted in [`vendor/egui_glass`](vendor/egui_glass) under its [MIT license](vendor/egui_glass/LICENSE).
- [Psst](https://github.com/jpochyla/psst) and [Spot](https://github.com/xou816/spot) for layout ideas, and [Open UI](https://github.com/openui/open-ui) for component behavior.
- [Inter](https://github.com/rsms/inter) and [Manrope](https://github.com/google/fonts/tree/main/ofl/manrope), bundled under the [SIL Open Font License](assets/fonts).

## License

Volna is released under the [MIT license](LICENSE). Bundled fonts and the glass renderer keep their own licenses, linked above.

Volna is an unofficial client and is not affiliated with or endorsed by Spotify.
