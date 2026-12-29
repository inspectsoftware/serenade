# Serenade

A native YouTube Music player for Windows. Free, open source and without telemetry.

Serenade is **not made by, connected to or endorsed by Google or YouTube**. YouTube and YouTube Music are trademarks of Google LLC. Serenade uses parts of YouTube that Google does not offer to other apps, so it can stop working at any time, and using it may be against YouTube's terms.

> Serenade is being built. There is no download yet, but it already plays music, with your account or without one, when you [build it](#build-it).

## What it will do

- Play YouTube Music with or without an account
- Start fast and use little memory: a native window, and a browser part only when YouTube's own player is needed
- Show synced lyrics, play without gaps, and work offline inside the app
- Shape the sound: equalizer, crossfade, speed, pitch and skipped silence, plus a sleep timer
- Keep playing next to the clock when the window is closed, with media keys, the lock screen, buttons on the taskbar and your own shortcuts in every program
- Show what plays on Discord, send it to Last.fm and ListenBrainz, and let OBS, a Stream Deck or your own scripts use it through a [local connection](docs/local-connection.md); all of it off until you turn it on
- Leave out what you don't want to hear: artists and songs you never want, disliked songs, and parts of music videos without music
- Send no telemetry and have a private mode that leaves no trace on your PC, see [PRIVACY.md](PRIVACY.md)

## Build it

You need Windows 10 1903 or newer (x64), [Rust](https://rustup.rs), Visual Studio Build Tools with the C++ workload, and the Windows SDK. Rustup installs the right Rust version by itself.

```
cargo install cargo-nextest --version 0.9.154 --locked
cargo install cargo-deny --version 0.22.3 --locked
cargo xtask check
```

```
cargo build --release -p serenade-app -p serenade-web
target\release\serenade.exe
```

The first build takes several minutes. `serenade-web.exe` has to be in the same folder as `serenade.exe`: it holds YouTube's own player, which Serenade uses when it can't get a song directly, and the window for music videos.

`cargo xtask check` runs formatting, lints, tests and the licence check.

`cargo xtask icons` draws the app's icon again after a change to the pictures in `assets/icon`.

`cargo xtask measure` plays about 30 songs without sound and prints how long starting, scrolling and a click take, how exactly lyrics follow a song, and how much memory and processor time the app uses, each beside its limit.

`cargo xtask probe browse` opens every kind of page on the real YouTube Music and loads one song, without an account. `cargo xtask fixtures` records the answers for the tests again.

`cargo xtask play` plays video ids, playlist ids and links. Without any of them it goes on with the last queue. `--hls` uses the segments that Serenade falls back to, `--official` uses YouTube's own player in the helper process, and `--volume 40` sets the loudness. Its queue, kept songs and log are in `target/play`. With `--folder target/probe` it plays with the account that `probe signin` keeps there.

`cargo xtask probe solver` asks the real YouTube whether its player script still works with Serenade, and `cargo xtask probe backup` whether two songs play in YouTube's own player, without sound.

The other questions of `probe` need an account. Use a test account for them, never your main one: some of them like songs and make playlists, and undo it afterwards.

| Question | What it checks |
|---|---|
| `signin` | Opens Google's sign-in window and keeps the account in `target/probe`, encrypted for your Windows account |
| `accounts` | Whether the kept sign-ins still work |
| `library` | Whether every page of the library opens, and every playlist to its end |
| `changes` | Whether likes, saved albums, followed artists and playlist edits arrive |
| `history` | Whether a play reaches the account's history and leaves it again |
| `premium`, `free-account` | Which streams the account gets |

`--account 2` asks with the second kept account.

## Fixes without an update

YouTube changes often. [`rules/rules.json`](rules/rules.json) says how Serenade introduces itself to YouTube and in which order it tries things. The app has a copy built in and reads a newer one from the `rules` branch, at most once a day and after failures. It accepts only a file that is signed, newer, at most 1 MB, and names no host outside the built-in list. A switch turns this off.

The maintainer makes the keys once with `cargo xtask keys --to <folder outside the repository>`, and signs a changed file with `cargo xtask sign-rules --key <private key>`.

## Licence

[GPL-3.0-only](LICENSE). Code from others is listed in [THIRD_PARTY.md](THIRD_PARTY.md).

"Skip parts without music" uses SponsorBlock data licensed under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) from https://sponsor.ajay.app/. Serenade asks for it while a video plays and neither stores nor passes it on. The licence of this data does not allow commercial use.
