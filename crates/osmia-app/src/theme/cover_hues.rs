use image::{RgbaImage, imageops};

use super::{colour::Colour, palette::Hues};

const SIDE: u32 = 64;
const BINS: usize = 24;
const DEGREES_IN_BIN: f32 = 360.0 / BINS as f32;
const LEAST_DISTANCE: f32 = 40.0;
const LEAST_CHROMA: f32 = 0.035;
const LEAST_COLOURFUL_PART: f32 = 0.04;

#[derive(Clone, Copy, Default)]
struct Bin {
    weight: f32,
    sine: f32,
    cosine: f32,
}

impl Bin {
    fn hue(self) -> f32 {
        self.sine.atan2(self.cosine).to_degrees().rem_euclid(360.0)
    }
}

pub fn hues_of(cover: &RgbaImage) -> Hues {
    let small = imageops::thumbnail(cover, SIDE, SIDE);
    let mut bins = [Bin::default(); BINS];
    let mut colourful = 0;
    for pixel in small.pixels() {
        let [red, green, blue, _] = pixel.0;
        let colour = Colour::from_bytes([red, green, blue]).oklch();
        if colour.chroma < LEAST_CHROMA {
            continue;
        }
        colourful += 1;
        let bin = &mut bins[(colour.hue / DEGREES_IN_BIN) as usize % BINS];
        let (sine, cosine) = colour.hue.to_radians().sin_cos();
        bin.weight += colour.chroma;
        bin.sine += colour.chroma * sine;
        bin.cosine += colour.chroma * cosine;
    }
    if (colourful as f32) < LEAST_COLOURFUL_PART * small.pixels().len() as f32 {
        return Hues::NEUTRAL;
    }
    let strongest = |bins: &mut dyn Iterator<Item = Bin>| {
        bins.filter(|bin| bin.weight > 0.0)
            .max_by(|one, two| one.weight.total_cmp(&two.weight))
            .map(Bin::hue)
    };
    let Some(first) = strongest(&mut bins.into_iter()) else {
        return Hues::NEUTRAL;
    };
    let mut others = bins
        .into_iter()
        .filter(|bin| distance(bin.hue(), first) >= LEAST_DISTANCE);
    Hues::new(first, strongest(&mut others).unwrap_or(first))
}

fn distance(one: f32, two: f32) -> f32 {
    let apart = (one - two).abs();
    apart.min(360.0 - apart)
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    fn cover(colours: &[[u8; 3]]) -> RgbaImage {
        RgbaImage::from_fn(200, 200, |_, y| {
            let [red, green, blue] = colours[y as usize * colours.len() / 200];
            Rgba([red, green, blue, 255])
        })
    }

    #[test]
    fn grey_and_nearly_white_covers_are_neutral() {
        for colours in [
            &[[128, 128, 128]][..],
            &[[0, 0, 0], [255, 255, 255]],
            &[[250, 250, 246]],
        ] {
            assert_eq!(hues_of(&cover(colours)), Hues::NEUTRAL, "{colours:?}");
        }
        assert_eq!(hues_of(&RgbaImage::new(1, 1)), Hues::NEUTRAL);
    }

    #[test]
    fn the_two_strongest_colours_give_the_hues() {
        let hues = hues_of(&cover(&[[220, 30, 30], [220, 30, 30], [30, 60, 200]]));
        let [first, second] = hues.get().unwrap();
        assert!(distance(first, 27.0) < 8.0, "{first}");
        assert!(distance(second, 265.0) < 8.0, "{second}");
    }

    #[test]
    fn a_small_bright_part_on_black_is_enough() {
        let mut colours = [[4, 4, 4]; 12];
        colours[5] = [200, 60, 20];
        assert_ne!(hues_of(&cover(&colours)), Hues::NEUTRAL);
    }

    #[test]
    fn one_colour_gives_the_same_hue_twice() {
        let [first, second] = hues_of(&cover(&[[20, 160, 60]])).get().unwrap();
        assert_eq!(first, second);
    }
}
