# Release a version

GitHub builds a release from a tag, and the maintainer signs it on their own PC. A stolen GitHub account alone can't send an update to anyone, because the app only believes signatures of keys that are not on GitHub.

## Once

1. Make the keys, and choose a good password for each:

   ```
   cargo xtask keys --to <folder outside the repository>
   ```

   `--password-file <file>` reads the password instead of asking for it, here and when signing.

2. Keep `serenade-spare.key` on another medium, such as a USB stick in a drawer. It can replace either of the others when one is lost or stolen.
3. Commit the three `.pub` files in `assets/keys`. Until then a build neither looks for fixes nor for updates.
4. For Last.fm, put the key and the secret of the app into the secrets `SERENADE_LASTFM_KEY` and `SERENADE_LASTFM_SECRET` of the repository. Without them Last.fm is not offered.

## Every version

1. Set the new version in the `[workspace.package]` part of `Cargo.toml`, run `cargo xtask check`, and commit.
2. Push the commit to the branch `before-release`. It reads every view on Windows 11 and rehearses install, update and uninstall on Windows Server 2022 and 2025.
3. When this and `main` are green, tag the commit and push the tag:

   ```
   git tag v1.2.3
   git push origin v1.2.3
   ```

4. `release.yml` tests, builds and attests the files and puts them into a draft. Look through its notes.
5. Sign it:

   ```
   cargo xtask sign-release v1.2.3 --key <folder>\serenade-release.key
   ```

   This downloads the installer, checks that GitHub built it from this tag, and adds `latest.json` and its signature to the draft. Without these two files no copy of Serenade learns about the version.
6. Publish the draft. Running copies download it within a day and install it at their next start.

Published files are never replaced. A mistake gets a new version.

## A repair without a version

When YouTube changes something that [`rules/rules.json`](../rules/rules.json) describes:

1. Change the file, raise its `serial` and set `issued_at` to the present time.
2. Sign it: `cargo xtask sign-rules --key <folder>\serenade-fixes.key`
3. Commit `rules/rules.json` and `rules/rules.json.minisig` to `main`, and push the same commit to the branch `rules`. Copies that can't play ask for it at once, all others within a day.

`watch-upstream.yml` compares the file with yt-dlp every day and opens an issue when something there has changed.

## A stolen or lost key

Sign with the spare key: the app accepts it for both purposes. Then empty the `.pub` file of the old key, run `cargo xtask keys` again and release a version with the new keys.
