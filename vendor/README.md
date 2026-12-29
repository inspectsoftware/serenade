# Changed copies of Rust packages

| Package | Version | Licence |
|---|---|---|
| [gpui_platform_windows](https://github.com/zed-industries/gpui) | 0.3.0 from crates.io | [Apache-2.0](gpui_platform_windows/LICENSE-APACHE) |

**Why**: version 0.3.0 redraws every window on every screen refresh, also when nothing changed. That costs about 0.7 % of a core on a 144 Hz screen. GPUI has fixed it since ([#757](https://github.com/zed-industries/gpui/pull/757)), but no fixed version is published.

**What is changed**: `vsync.rs`, `platform.rs`, `window.rs`, `events.rs` and `direct_manipulation.rs`. A window says when it wants a frame, and the vsync thread sleeps while none does. It still looks after the windows four times a second. `window.rs` also tells screen readers about menu items without a selected state, because Windows then offers a way to press them.

**When it goes away**: as soon as a published version of GPUI has the fix and `gpui-kit` uses it. Then delete this folder and `[patch.crates-io]` in `Cargo.toml`.
