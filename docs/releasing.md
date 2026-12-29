# Release a version

A push with a new version number is a release. GitHub builds and tests it, and one command on the maintainer's PC signs and publishes it. From then on every installed copy updates itself. A stolen GitHub account alone can't send an update to anyone, because the app only believes signatures of keys that are not on GitHub.

## Once

1. Make the keys, and choose a good password for each:

   ```
   cargo xtask keys --to <folder outside the repository>
   ```

   `--password-file <file>` reads the password instead of asking for it, here and when signing. The folder is remembered in the settings of this copy of the repository (`git config serenade.keys`), so the commands below find the keys.

2. Keep `serenade-spare.key` on another medium, such as a USB stick in a drawer. It can replace either of the others when one is lost or stolen.
3. Commit the three `.pub` files in `assets/keys`. Until then a build neither looks for fixes nor for updates.
4. For Last.fm, put the key and the secret of the app into the secrets `SERENADE_LASTFM_KEY` and `SERENADE_LASTFM_SECRET` of the repository. Without them Last.fm is not offered.

## Every version

1. Raise the version in the `[workspace.package]` part of `Cargo.toml`, run `cargo xtask check`, commit, and push to `main`.
2. Run this. It asks for the password, waits about half an hour for GitHub, and publishes:

   ```
   cargo xtask publish
   ```

3. Running copies download the version within a day and install it at their next start.

A push that keeps the version number releases nothing.

What happens in between: `release.yml` sees a version without a tag. It reads every view like a screen reader, rehearses install, update and uninstall on Windows Server 2022 and 2025, runs all checks, and builds and attests the files. If all of this is green, they become a draft whose notes are the subjects of the commits since the last version. `publish` makes sure that GitHub built the installer from the newest commit on this PC, adds `latest.json` with its signature, and publishes the draft, which also makes the tag. Another push before that replaces the draft.

Published files are never replaced. A mistake gets a new version.

## A repair without a version

When YouTube changes something that [`rules/rules.json`](../rules/rules.json) describes:

1. Change the file, raise its `serial` and set `issued_at` to the present time.
2. Sign it: `cargo xtask sign-rules`
3. Commit `rules/rules.json` and `rules/rules.json.minisig` to `main`, and push the same commit to the branch `rules`. Copies that can't play ask for it at once, all others within a day.

`watch-upstream.yml` compares the file with yt-dlp every day and opens an issue when something there has changed.

## A stolen or lost key

Sign with the spare key, `--key <file>`: the app accepts it for both purposes. Then empty the `.pub` file of the old key, run `cargo xtask keys` again and release a version with the new keys.
