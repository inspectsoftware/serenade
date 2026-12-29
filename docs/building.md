# Build Serenade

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

## Checks

`cargo xtask check` runs formatting, lints, tests and the licence check.

`cargo xtask icons` draws the app's icon again after a change to the pictures in `assets/icon`.

`cargo xtask access` reads every view the way a screen reader does and walks through it with Tab. Leave the mouse and keyboard alone while it runs.

`cargo xtask measure` plays about 30 songs without sound and prints how long starting, scrolling and a click take, how exactly lyrics follow a song, and how much memory and processor time the app uses, each beside its limit. `cargo xtask soak --hours 12` lets the app play for hours and writes down what it uses.

## The real YouTube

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

## Installer

This needs [Inno Setup 7](https://jrsoftware.org/isinfo.php) and `cargo install cargo-about --version 0.9.3 --locked --features cli`.

`cargo xtask package` builds the installer, the portable zip and the symbols for crash reports into `target/package/ready`. It stops when a program needs a file that a new Windows lacks, or when something is larger than it may be.

`cargo xtask rehearse` installs version 0.9.9, plays a song without sound, refuses a damaged update, updates to 1.0.0, uninstalls it, and tries the portable copy. These versions are called "Serenade Rehearsal", have folders of their own and never touch a real copy.

`cargo xtask serve-update` serves the rehearsal version as an update on this PC, to look at it by hand.

[releasing.md](releasing.md) describes how a real version is made.

## Crash reports

A report names places in the program. The symbols zip of the same version turns them into functions and lines:

```
cargo xtask explain report.txt --symbols Serenade-1.0.0-symbols.zip
```
