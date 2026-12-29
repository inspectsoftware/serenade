# Take part

## Report something

[Open an issue](https://github.com/inspectsoftware/serenade/issues/new/choose) for a bug, a crash or an idea. Look first whether there already is one. For questions there is [Discord](https://discord.gg/4AfG2uAczM). Security problems go [here](SECURITY.md), not into an issue.

Issues are public. Never paste cookies, tokens or addresses of audio streams: an address contains your IP address, and a cookie gives access to your Google account.

## Change something

Open an issue before you start with something large, so that nobody works for nothing. Small repairs can come as a pull request right away.

1. [docs/building.md](docs/building.md) says what you need and how to build.
2. Make one change per pull request, with a test that fails without it.
3. Run `cargo xtask check`. GitHub runs the same checks.

Good to know:

- Every text of the app is in [`assets/locales/en/main.ftl`](assets/locales/en/main.ftl).
- Tests never ask the real YouTube. They read recorded answers in `crates/serenade-testkit/fixtures`, and `cargo xtask fixtures` records them again without an account. Never add an answer that was recorded with an account.
- `unsafe` is allowed only in `serenade-win`, which holds the calls to Windows, and in one file of `serenade-web`.
- Names and types explain the code. Comments are only for what Windows, YouTube or a library forces on it.
- Serenade sends no telemetry, and it stays that way. A new connection to any server needs a switch and a place in [PRIVACY.md](PRIVACY.md).

What you add is licensed under [GPL-3.0-only](LICENSE), like the rest.
