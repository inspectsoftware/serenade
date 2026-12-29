use gpui_kit::{Hsla, Rgba};

const CHROMA_STEP: f32 = 0.004;
const ROUNDING: f32 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub lightness: f32,
    pub chroma: f32,
    pub hue: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour([f32; 3]);

impl Oklch {
    pub fn colour(mut self) -> Colour {
        loop {
            let linear = self.linear();
            let fits = linear
                .iter()
                .all(|part| (-ROUNDING..=1.0 + ROUNDING).contains(part));
            if fits || self.chroma <= 0.0 {
                return Colour(linear.map(|part| to_gamma(part.clamp(0.0, 1.0))));
            }
            self.chroma = (self.chroma - CHROMA_STEP).max(0.0);
        }
    }

    fn linear(self) -> [f32; 3] {
        let (sine, cosine) = self.hue.to_radians().sin_cos();
        let (a, b) = (self.chroma * cosine, self.chroma * sine);
        let l = (self.lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (self.lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (self.lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }
}

impl Colour {
    pub const BLACK: Self = Self([0.0; 3]);
    pub const WHITE: Self = Self([1.0; 3]);

    pub fn from_bytes(bytes: [u8; 3]) -> Self {
        Self(bytes.map(|byte| f32::from(byte) / 255.0))
    }

    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
        Some(Self::from_bytes([red, green, blue]))
    }

    pub fn parts(self) -> [f32; 3] {
        self.0
    }

    pub fn oklch(self) -> Oklch {
        let [red, green, blue] = self.0.map(to_linear);
        let l = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
        let m = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
        let s = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        Oklch {
            lightness: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            chroma: a.hypot(b),
            hue: b.atan2(a).to_degrees().rem_euclid(360.0),
        }
    }

    pub fn towards(self, other: Self, part: f32) -> Self {
        Self(std::array::from_fn(|at| {
            self.0[at] + (other.0[at] - self.0[at]) * part
        }))
    }

    pub fn contrast(self, other: Self) -> f32 {
        let (one, two) = (self.luminance(), other.luminance());
        (one.max(two) + 0.05) / (one.min(two) + 0.05)
    }

    fn luminance(self) -> f32 {
        let [red, green, blue] = self.0.map(to_linear);
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }
}

impl From<Colour> for Hsla {
    fn from(Colour([r, g, b]): Colour) -> Self {
        Rgba { r, g, b, a: 1.0 }.into()
    }
}

fn to_gamma(part: f32) -> f32 {
    if part <= 0.003_130_8 {
        12.92 * part
    } else {
        1.055 * part.powf(1.0 / 2.4) - 0.055
    }
}

fn to_linear(part: f32) -> f32 {
    if part <= 0.040_45 {
        part / 12.92
    } else {
        ((part + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn black_and_white_have_the_largest_contrast() {
        assert!((Colour::BLACK.contrast(Colour::WHITE) - 21.0).abs() < 0.01);
        assert!((Colour::WHITE.contrast(Colour::WHITE) - 1.0).abs() < 0.01);
    }

    #[test]
    fn only_six_hex_digits_are_a_colour() {
        assert_eq!(
            Colour::from_hex("#ff8000"),
            Some(Colour::from_bytes([255, 128, 0]))
        );
        for wrong in [
            "", "#", "ff8000", "#ff800", "#ff80000", "#gg8000", "#+f8000",
        ] {
            assert_eq!(Colour::from_hex(wrong), None, "{wrong}");
        }
    }

    proptest! {
        #[test]
        fn a_colour_survives_the_way_there_and_back(bytes: [u8; 3]) {
            let there = Colour::from_bytes(bytes);
            let back = there.oklch().colour();
            for (one, two) in there.parts().into_iter().zip(back.parts()) {
                prop_assert!((one - two).abs() < 0.03, "{there:?} became {back:?}");
            }
        }
    }
}
