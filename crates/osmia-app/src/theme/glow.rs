use std::sync::Arc;

use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};

use super::{colour::Colour, palette::Palette};

const WIDTH: u32 = 480;
const HEIGHT: u32 = 320;

struct Spot {
    colour: Colour,
    centre: [f32; 2],
    reach: [f32; 2],
}

pub fn paint(palette: &Palette) -> Arc<RenderImage> {
    let spots = [
        Spot {
            colour: palette.first_glow,
            centre: [0.12, 0.08],
            reach: [0.62, 0.68],
        },
        Spot {
            colour: palette.second_glow,
            centre: [0.96, 0.92],
            reach: [0.64, 0.70],
        },
    ];
    let mut noise = Noise(0x9e37_79b9);
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let place = [x as f32 / WIDTH as f32, y as f32 / HEIGHT as f32];
            let mut colour = palette.base.parts();
            for spot in &spots {
                let share = spot.share_at(place);
                for (part, wanted) in colour.iter_mut().zip(spot.colour.parts()) {
                    *part += (wanted - *part) * share;
                }
            }
            let [red, green, blue] = colour.map(|part| (part * 255.0 + noise.next()) as u8);
            pixels.extend([blue, green, red, u8::MAX]);
        }
    }
    let picture = RgbaImage::from_raw(WIDTH, HEIGHT, pixels).expect("the size fits the pixels");
    Arc::new(RenderImage::new([Frame::new(picture)]))
}

impl Spot {
    fn share_at(&self, place: [f32; 2]) -> f32 {
        let [across, down] =
            [0, 1].map(|axis| (place[axis] - self.centre[axis]) / self.reach[axis]);
        let near = (1.0 - across.hypot(down)).max(0.0);
        near * near * (3.0 - 2.0 * near)
    }
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::palette::{Hues, Mode};

    #[test]
    fn the_glow_goes_from_the_first_to_the_second_colour() {
        let palette = Palette::new(Mode::Dark, Hues::new(30.0, 240.0), 1.0);
        let picture = paint(&palette);
        let bytes = picture.as_bytes(0).unwrap();
        let pixel = |x: u32, y: u32| {
            let at = ((y * WIDTH + x) * 4) as usize;
            [bytes[at + 2], bytes[at + 1], bytes[at]].map(f32::from)
        };
        let near = |pixel: [f32; 3], colour: Colour| {
            let wanted = colour.parts().map(|part| part * 255.0);
            pixel
                .iter()
                .zip(wanted)
                .all(|(one, two)| (one - two).abs() < 3.0)
        };
        assert!(near(pixel(58, 26), palette.first_glow));
        assert!(near(pixel(461, 294), palette.second_glow));
        assert!(near(pixel(470, 5), palette.base));
    }
}
