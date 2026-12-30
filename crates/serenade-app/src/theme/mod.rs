mod colour;
mod cover_hues;
mod file;
mod glow;
mod kit;
mod palette;

use std::sync::Arc;

use gpui_kit::{App, Global, Hsla, RenderImage, SharedString, Window, WindowAppearance, px};
use serenade_core::settings::{ColourChoice, InterfaceSize, ThemeChoice};
use serenade_win::ContrastColours;

use self::{
    colour::Colour,
    palette::{Mode, Palette},
};
pub use self::{cover_hues::hues_of, file::ThemeFile, palette::Hues};

pub const FONT: &str = "Onest";
pub const FONT_FILE: &[u8] = include_bytes!("../../../../assets/fonts/Onest.ttf");
const USUAL_CORNERS: f32 = 8.0;
pub const SMALLEST_SCALE: f32 = 0.8;
pub const LARGEST_SCALE: f32 = 1.5;
const GROWS_FROM: [f32; 2] = [1360.0, 850.0];
const LARGEST_GROWTH: f32 = 1.3;
const STEPS_IN_GROWTH: f32 = 40.0;
const RAISED_IN_CONTRAST: f32 = 0.12;

#[derive(Clone, Debug)]
pub struct Wishes {
    pub choice: ThemeChoice,
    pub colours: ColourChoice,
    pub tint_percent: u8,
    pub interface_size: InterfaceSize,
    pub file_name: Option<String>,
    pub file: Option<ThemeFile>,
    pub hues: Hues,
    pub windows: WindowsLook,
    pub growth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowsLook {
    pub is_dark: bool,
    pub contrast: Option<ContrastColours>,
    pub text_scale: f32,
}

pub struct Look {
    pub base: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub is_dark: bool,
    pub is_high_contrast: bool,
    pub scale: f32,
    pub font: SharedString,
    pub glow: Option<Glow>,
    corners: f32,
    palette: Palette,
    wishes: Wishes,
}

#[derive(Clone)]
pub struct Glow {
    pub number: usize,
    pub now: Arc<RenderImage>,
    pub before: Option<Arc<RenderImage>>,
}

impl Global for Look {}

impl WindowsLook {
    pub fn ask(cx: &App) -> Self {
        let look = Self {
            is_dark: matches!(
                cx.window_appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            contrast: serenade_win::contrast_colours(),
            text_scale: serenade_win::text_scale() as f32,
        };
        #[cfg(feature = "workbench")]
        let look = crate::workbench::pretended(look);
        look
    }
}

impl Look {
    pub fn of(cx: &App) -> &Self {
        cx.global()
    }

    pub fn start(wishes: Wishes, cx: &mut App) {
        let look = Self::new(wishes, None, cx);
        kit::dress(&look, cx);
        cx.set_global(look);
    }

    pub fn change(cx: &mut App, change: impl FnOnce(&mut Wishes)) {
        let before = Self::of(cx);
        let mut wishes = before.wishes.clone();
        change(&mut wishes);
        let (palette, glow) = (before.palette, before.glow.clone());
        let look = Self::new(wishes, Some((palette, glow)), cx);
        kit::dress(&look, cx);
        cx.set_global(look);
        cx.refresh_windows();
    }

    pub fn wishes(&self) -> &Wishes {
        &self.wishes
    }

    /// Shows everything larger in a large window, instead of leaving most of it empty.
    pub fn grow_with(window: &Window, cx: &mut App) {
        let size = window.viewport_size();
        Self::grow(growth_for(size.width / px(1.0), size.height / px(1.0)), cx);
    }

    pub fn stop_growing(cx: &mut App) {
        Self::grow(1.0, cx);
    }

    fn grow(growth: f32, cx: &mut App) {
        if Self::of(cx).wishes.growth != growth {
            Self::change(cx, |wishes| wishes.growth = growth);
        }
    }

    pub fn corners(&self, usual: f32) -> f32 {
        usual * self.corners
    }

    /// The colour of thin lines between and around things.
    pub fn line(&self) -> Hsla {
        if self.is_high_contrast {
            self.text
        } else {
            self.text.opacity(0.12)
        }
    }

    /// The colour of the part of a slider or switch that is not filled.
    pub fn groove(&self) -> Hsla {
        self.text
            .opacity(if self.is_high_contrast { 0.55 } else { 0.22 })
    }

    fn new(wishes: Wishes, before: Option<(Palette, Option<Glow>)>, cx: &App) -> Self {
        let mode = wishes.mode();
        let palette = wishes.palette(mode);
        let is_high_contrast = wishes.windows.contrast.is_some();
        let glow = (!is_high_contrast).then(|| match before {
            Some((same, Some(glow))) if same == palette => glow,
            Some((_, Some(glow))) => Glow {
                number: glow.number + 1,
                now: glow::paint(&palette),
                before: Some(glow.now),
            },
            _ => Glow {
                number: 0,
                now: glow::paint(&palette),
                before: None,
            },
        });
        let file = wishes.file.as_ref();
        let font = file
            .and_then(|file| file.font.as_deref())
            .and_then(|font| installed_font(font, cx));
        let corners = file.and_then(|file| file.corners);
        Self {
            base: palette.base.into(),
            panel: palette.panel.into(),
            raised: palette.raised.into(),
            text: palette.text.into(),
            muted: palette.muted.into(),
            accent: palette.accent.into(),
            on_accent: palette.on_accent.into(),
            is_dark: mode == Mode::Dark,
            is_high_contrast,
            scale: wishes.scale(),
            font: font.unwrap_or_else(|| FONT.into()),
            glow,
            corners: corners.unwrap_or(USUAL_CORNERS) / USUAL_CORNERS,
            palette,
            wishes,
        }
    }
}

fn growth_for(width: f32, height: f32) -> f32 {
    let part = (width / GROWS_FROM[0]).min(height / GROWS_FROM[1]);
    let growth = part.clamp(1.0, LARGEST_GROWTH);
    (growth * STEPS_IN_GROWTH).floor() / STEPS_IN_GROWTH
}

impl Wishes {
    fn scale(&self) -> f32 {
        let chosen = f32::from(self.interface_size.percent()) / 100.0;
        (self.windows.text_scale * chosen).clamp(SMALLEST_SCALE, LARGEST_SCALE) * self.growth
    }

    fn mode(&self) -> Mode {
        if let Some(contrast) = &self.windows.contrast {
            let ground = Colour::from_bytes(contrast.ground);
            return if ground.contrast(Colour::WHITE) > ground.contrast(Colour::BLACK) {
                Mode::Dark
            } else {
                Mode::Light
            };
        }
        match self.choice {
            ThemeChoice::Dark => Mode::Dark,
            ThemeChoice::Light => Mode::Light,
            ThemeChoice::System if self.windows.is_dark => Mode::Dark,
            ThemeChoice::System => Mode::Light,
        }
    }

    fn palette(&self, mode: Mode) -> Palette {
        if let Some(contrast) = &self.windows.contrast {
            return Palette::from_windows(contrast);
        }
        let hues = match self.colours {
            ColourChoice::Serenade => Hues::SERENADE,
            ColourChoice::Cover => self.hues,
        };
        let plain = Palette::new(mode, hues, f32::from(self.tint_percent) / 100.0);
        match &self.file {
            Some(file) => file.dress(plain, mode),
            None => plain,
        }
    }
}

impl Palette {
    fn from_windows(contrast: &ContrastColours) -> Self {
        let ground = Colour::from_bytes(contrast.ground);
        let text = Colour::from_bytes(contrast.text);
        let raised = ground.towards(text, RAISED_IN_CONTRAST);
        Self {
            base: ground,
            first_glow: ground,
            second_glow: ground,
            panel: ground,
            raised,
            text,
            muted: text,
            accent: Colour::from_bytes(contrast.accent),
            on_accent: Colour::from_bytes(contrast.on_accent),
        }
    }
}

fn installed_font(wanted: &str, cx: &App) -> Option<SharedString> {
    let fonts = cx.text_system().all_font_names();
    let font = fonts
        .into_iter()
        .find(|font| font.eq_ignore_ascii_case(wanted))?;
    Some(font.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [u8; 3] = [255, 255, 255];
    const BLACK: [u8; 3] = [0, 0, 0];

    #[test]
    fn a_large_window_shows_everything_larger_in_small_steps() {
        assert_eq!(growth_for(760.0, 520.0), 1.0);
        assert_eq!(growth_for(1360.0, 850.0), 1.0);
        assert_eq!(growth_for(1920.0, 1040.0), 1.2);
        assert_eq!(growth_for(2560.0, 700.0), 1.0);
        assert_eq!(growth_for(3840.0, 2160.0), LARGEST_GROWTH);
        let sizes = (850..1200).map(|height| growth_for(3840.0, height as f32));
        let steps: std::collections::BTreeSet<_> = sizes.map(|size| size.to_bits()).collect();
        assert_eq!(steps.len(), 13);
    }

    #[test]
    fn everything_is_readable_with_the_contrast_themes_of_windows() {
        for (name, ground, text, accent, on_accent) in [
            ("black", BLACK, WHITE, [26, 235, 255], BLACK),
            ("white", WHITE, BLACK, [55, 0, 110], WHITE),
            (
                "aquatic",
                [32, 32, 32],
                WHITE,
                [142, 227, 240],
                [38, 58, 80],
            ),
            (
                "desert",
                [255, 250, 239],
                [61, 61, 61],
                [144, 57, 9],
                [255, 245, 227],
            ),
            ("dusk", [45, 50, 54], WHITE, [161, 191, 222], [33, 45, 59]),
            ("night sky", BLACK, WHITE, [214, 180, 253], [43, 43, 43]),
        ] {
            let palette = Palette::from_windows(&ContrastColours {
                ground,
                text,
                accent,
                on_accent,
            });
            assert!(palette.is_readable(), "{name}");
        }
    }
}
