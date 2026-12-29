# Code from others

| What | Where | Version | Licence |
|---|---|---|---|
| [yt-dlp EJS](https://github.com/yt-dlp/ejs) solver files | `assets/solver` | 0.9.0 | [Unlicense](assets/solver/LICENSE) |
| [meriyah](https://github.com/meriyah/meriyah), inside `yt.solver.lib.min.js` | `assets/solver` | as shipped with EJS 0.9.0 | ISC |
| [astring](https://github.com/davidbonnet/astring), inside `yt.solver.lib.min.js` | `assets/solver` | as shipped with EJS 0.9.0 | MIT |
| [Onest](https://github.com/googlefonts/onest) font | `assets/fonts` | variable font from Google Fonts | [OFL-1.1](assets/fonts/Onest-OFL.txt) |
| [Lucide](https://lucide.dev) icons | inside the Rust package `gpui-kit-assets` | 1.2.0 of the package | ISC |
| [gpui_platform_windows](https://github.com/zed-industries/gpui), changed as [described](vendor/README.md) | `vendor/gpui_platform_windows` | 0.3.0 | [Apache-2.0](vendor/gpui_platform_windows/LICENSE-APACHE) |

Rust packages are listed in `Cargo.lock`. `cargo deny check licenses` proves that all of them fit the GPL-3.0. Every release carries the texts of all these licences in `licences.html` beside the program; Settings → About opens it.

The installer is made with [Inno Setup](https://jrsoftware.org/isinfo.php), which has [its own licence](https://jrsoftware.org/files/is/license.txt).
