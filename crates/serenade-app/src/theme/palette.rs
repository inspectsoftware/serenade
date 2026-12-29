use serde::{Deserialize, Serialize};

use super::colour::{Colour, Oklch};

pub const LEAST_CONTRAST: f32 = 4.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hues(Option<[f32; 2]>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub base: Colour,
    pub first_glow: Colour,
    pub second_glow: Colour,
    pub panel: Colour,
    pub raised: Colour,
    pub text: Colour,
    pub muted: Colour,
    pub accent: Colour,
    pub on_accent: Colour,
}

struct Tones {
    base: Tone,
    first_glow: Tone,
    second_glow: Tone,
    panel: Tone,
    raised: Tone,
    text: Tone,
    muted: Tone,
    accent: Tone,
    on_accent: Tone,
}

struct Tone(f32, f32);

const DARK: Tones = Tones {
    base: Tone(0.19, 0.03),
    first_glow: Tone(0.36, 0.085),
    second_glow: Tone(0.33, 0.07),
    panel: Tone(0.23, 0.03),
    raised: Tone(0.29, 0.035),
    text: Tone(0.96, 0.012),
    muted: Tone(0.80, 0.03),
    accent: Tone(0.84, 0.11),
    on_accent: Tone(0.20, 0.05),
};

const LIGHT: Tones = Tones {
    base: Tone(0.965, 0.012),
    first_glow: Tone(0.90, 0.05),
    second_glow: Tone(0.915, 0.04),
    panel: Tone(0.985, 0.006),
    raised: Tone(0.935, 0.02),
    text: Tone(0.23, 0.03),
    muted: Tone(0.44, 0.04),
    accent: Tone(0.46, 0.13),
    on_accent: Tone(0.99, 0.01),
};

impl Hues {
    pub const NEUTRAL: Self = Self(None);
    pub const SERENADE: Self = Self(Some([26.2, 26.2]));

    pub fn new(first: f32, second: f32) -> Self {
        Self(Some([first, second]))
    }
}

impl Palette {
    pub fn new(mode: Mode, hues: Hues, strength: f32) -> Self {
        let tones = match mode {
            Mode::Dark => DARK,
            Mode::Light => LIGHT,
        };
        let strength = hues.0.map_or(0.0, |_| strength);
        let [first, second] = hues.0.unwrap_or_default();
        let paint = |Tone(lightness, chroma): Tone, hue| {
            let chroma = chroma * strength;
            Oklch {
                lightness,
                chroma,
                hue,
            }
            .colour()
        };
        Self {
            base: paint(tones.base, first),
            first_glow: paint(tones.first_glow, first),
            second_glow: paint(tones.second_glow, second),
            panel: paint(tones.panel, first),
            raised: paint(tones.raised, first),
            text: paint(tones.text, first),
            muted: paint(tones.muted, first),
            accent: paint(tones.accent, first),
            on_accent: paint(tones.on_accent, first),
        }
    }

    pub fn grounds(&self) -> [Colour; 5] {
        [
            self.base,
            self.first_glow,
            self.second_glow,
            self.panel,
            self.raised,
        ]
    }
}

#[cfg(test)]
impl Hues {
    pub fn get(self) -> Option<[f32; 2]> {
        self.0
    }
}

#[cfg(test)]
impl Palette {
    pub fn is_readable(&self) -> bool {
        self.worst_contrast() >= LEAST_CONTRAST
    }

    fn worst_contrast(&self) -> f32 {
        let on_grounds = [self.text, self.muted, self.accent]
            .into_iter()
            .flat_map(|text| self.grounds().map(|ground| text.contrast(ground)));
        on_grounds.fold(self.on_accent.contrast(self.accent), f32::min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hue_is_readable_in_both_modes_and_at_every_strength() {
        let steps = || (0..360).step_by(15);
        for (mode, strength) in [
            (Mode::Dark, 0.0),
            (Mode::Dark, 0.5),
            (Mode::Dark, 1.0),
            (Mode::Light, 0.0),
            (Mode::Light, 0.5),
            (Mode::Light, 1.0),
        ] {
            let pairs = (0..360)
                .map(|hue| (hue, hue))
                .chain(steps().flat_map(|one| steps().map(move |two| (one, two))));
            for (first, second) in pairs {
                let palette = Palette::new(mode, Hues::new(first as f32, second as f32), strength);
                let worst = palette.worst_contrast();
                assert!(worst >= 4.8, "{mode:?} {first} {second}: {worst}");
            }
        }
    }

    #[test]
    fn a_neutral_palette_has_no_tint() {
        for mode in [Mode::Dark, Mode::Light] {
            let palette = Palette::new(mode, Hues::NEUTRAL, 1.0);
            for colour in palette.grounds().into_iter().chain([palette.accent]) {
                assert!(colour.oklch().chroma < 0.001, "{colour:?}");
            }
        }
    }
}
