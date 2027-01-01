# Serenade

A native YouTube Music player for Windows. Free, open source and without telemetry.

[![CI](https://github.com/inspectsoftware/serenade/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/inspectsoftware/serenade/actions/workflows/ci.yml)
[![Licence: GPL-3.0](https://img.shields.io/badge/licence-GPL--3.0-7a100f)](LICENSE)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white)](https://discord.gg/4AfG2uAczM)

![Home, with your playlists at the left and the queue at the right](docs/pictures/home.png)

Serenade is **not made by, connected to or endorsed by Google or YouTube**. YouTube and YouTube Music are trademarks of Google LLC. Serenade uses parts of YouTube that Google does not offer to other apps, so it can stop working at any time, and using it may be against YouTube's terms.

**[Download the newest version](https://github.com/inspectsoftware/serenade/releases/latest)**, or [build it yourself](docs/building.md). Serenade is young: if something breaks, tell us on [Discord](https://discord.gg/4AfG2uAczM) or [open an issue](https://github.com/inspectsoftware/serenade/issues/new/choose).

## What it does

- Plays YouTube Music with or without an account, and finds songs that are only on YouTube
- Keeps your playlists, the cover or the video, and the queue in sight in one window
- Starts fast and uses little memory: a native window, and a browser part only when YouTube's own player is needed
- Shows lyrics that move with the song, plays without gaps, and works offline inside the app
- Shapes the sound: equalizer, crossfade, speed, pitch and skipped silence, plus a sleep timer
- Keeps playing next to the clock when the window is closed, with media keys, the lock screen, buttons on the taskbar and your own shortcuts in every program
- Shows what plays on Discord, sends it to Last.fm and ListenBrainz, and lets OBS, a Stream Deck or your own scripts use it through a [local connection](docs/local-connection.md); all of it off until you turn it on
- Leaves out what you don't want to hear: artists and songs you never want, disliked songs, and parts of music videos without music
- Takes its look from you: dark or light, its own red or the colours of the cover, or a [theme file](docs/themes.md)
- Is as large or small as you like, from 80 % to 150 % (`Ctrl` with `+`, `−` and `0`), and grows with a large window
- Works with a keyboard alone, with screen readers, high contrast and large text
- Sends no telemetry and has a private mode that leaves no trace on your PC, see [PRIVACY.md](PRIVACY.md)

![A song in the large view, with lyrics beside the cover](docs/pictures/lyrics.png)

![A playlist, with the queue beside it](docs/pictures/playlist.png)

The covers in these pictures are drawn by Serenade. In the app you see the real ones.

## Install it

You need Windows 10 1903 or newer, or Windows 11, on a PC with a 64-bit Intel or AMD processor.

Get one of these from [Releases](https://github.com/inspectsoftware/serenade/releases/latest):

| File | For |
|---|---|
| `Serenade-…-setup.exe` | Most people. It installs for your Windows account only, needs no administrator, and keeps itself up to date |
| `Serenade-…-portable.zip` | A folder you can put anywhere, also on a USB stick. Everything stays inside it. It tells you about a new version, and you replace it yourself |

`Serenade-…-symbols.zip` is only for reading crash reports.

**Windows will warn you.** The files are not signed with a paid certificate, so Windows says "Windows protected your PC" for every new version. Press **More info**, then **Run anyway**. To be sure that the file is the one that GitHub built from this source, look before you run it:

```
gh attestation verify Serenade-0.10.1-setup.exe --repo inspectsoftware/serenade
```

This needs [GitHub's command line tool](https://cli.github.com). Without it, compare the SHA-256 that the release page shows beside the file with the answer of `Get-FileHash Serenade-0.10.1-setup.exe` in PowerShell.

Uninstall it in Windows' settings. It asks whether your settings and downloads should go too, and keeps them unless you say so.

## Known limits

- YouTube changes often. When playing breaks, Serenade first tries other ways, then YouTube's own player in a hidden window. That player shows ads, and Serenade says when it is in use.
- Sound at 256 kbit/s needs YouTube Premium. Without it songs play at about 130 kbit/s.
- Music videos play in YouTube's own player, inside Serenade or in a window of their own.
- Downloads play only inside Serenade, on the same PC and with the same Windows account.
- Without an account there are no playlists of your own, only the queue, liked songs and downloads.
- The language is English for now. Serenade can't cast to other devices, upload files or show comments.
- There is no version for ARM processors or other systems.
- Last.fm works only in builds that have a key for it.

## Fixes and updates

YouTube changes often. [`rules/rules.json`](rules/rules.json) says how Serenade introduces itself to YouTube and in which order it tries things. The app has a copy built in and reads a newer one from the `rules` branch, at most once a day and after failures. It accepts only a file that is signed, newer, at most 1 MB, and names no host outside the built-in list.

Once a day it also looks for a new version. It downloads one quietly, not over a metered connection, and installs it at its next start, or at once if you press "Restart to update". It accepts only a version whose signature is right.

Each of the two has its own switch in Settings.

## Take part

Something is wrong, or missing? [Open an issue](https://github.com/inspectsoftware/serenade/issues/new/choose). If Serenade crashed, Settings → Privacy → Crash reports opens one with the report filled in. It names no songs or accounts. Security problems go [here](SECURITY.md), and questions to [Discord](https://discord.gg/4AfG2uAczM).

[CONTRIBUTING.md](CONTRIBUTING.md) says how to change something, and [docs/building.md](docs/building.md) how to build Serenade and which checks it has.

## Licence

[GPL-3.0-only](LICENSE). Code from others is listed in [THIRD_PARTY.md](THIRD_PARTY.md).

"Skip parts without music" uses SponsorBlock data licensed under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) from https://sponsor.ajay.app/. Serenade asks for it while a video plays and neither stores nor passes it on. The licence of this data does not allow commercial use.
