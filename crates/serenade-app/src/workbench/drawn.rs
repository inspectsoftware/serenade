use std::{
    f32::consts::PI,
    hash::{DefaultHasher, Hash, Hasher},
    io::Cursor,
};

use bytes::Bytes;
use image::{ImageFormat, Rgb, RgbImage};

const PALETTES: [[u32; 4]; 10] = [
    [0x1b2a41, 0xe94f37, 0xf6bd60, 0xf7ede2],
    [0x0f4c5c, 0xe36414, 0xfb8b24, 0xf4d9b8],
    [0x2d1e2f, 0xa41623, 0xf85e00, 0xffb563],
    [0x22333b, 0x5e503f, 0xc6ac8f, 0xeae0d5],
    [0x10002b, 0x5a189a, 0xc77dff, 0xf3d9ff],
    [0x081c15, 0x2d6a4f, 0x74c69d, 0xe9f5db],
    [0x14213d, 0x3a86ff, 0x8ecae6, 0xffffff],
    [0x3d0814, 0xb5179e, 0xff8fa3, 0xffe5ec],
    [0x1a1a1d, 0x4e4e50, 0xc3073f, 0xf2f2f2],
    [0x33272a, 0x8c5e58, 0xf4a261, 0xe9f1f7],
];
const ARTISTS: [fn(&Sheet, f32, f32) -> usize; 5] = [sun, arcs, tiles, waves, dots];
const LOOKS_IN_PIXEL: u32 = 3;

struct Sheet([f32; 6]);

pub fn cover(address: &str, pixels: u32) -> Bytes {
    let mut hasher = DefaultHasher::new();
    address.hash(&mut hasher);
    let mut left = hasher.finish();
    let mut choose = |from: u64| {
        let chosen = left % from;
        left /= from;
        chosen
    };
    let palette = PALETTES[choose(PALETTES.len() as u64) as usize];
    let artist = ARTISTS[choose(ARTISTS.len() as u64) as usize];
    let sheet = Sheet([(); 6].map(|()| choose(100) as f32 / 100.0));
    let colours = palette.map(|colour| colour.to_be_bytes().map(f32::from));
    let step = 1.0 / LOOKS_IN_PIXEL as f32;
    let picture = RgbImage::from_fn(pixels, pixels, |x, y| {
        let mut sum = [0.0; 3];
        for look in 0..LOOKS_IN_PIXEL * LOOKS_IN_PIXEL {
            let (right, down) = (look % LOOKS_IN_PIXEL, look / LOOKS_IN_PIXEL);
            let at =
                |pixel: u32, part: u32| (pixel as f32 + (part as f32 + 0.5) * step) / pixels as f32;
            let [_, seen @ ..] = colours[artist(&sheet, at(x, right), at(y, down))];
            for (sum, seen) in sum.iter_mut().zip(seen) {
                *sum += seen * step * step;
            }
        }
        Rgb(sum.map(|part| part.round() as u8))
    });
    let mut file = Cursor::new(Vec::new());
    let written = picture.write_to(&mut file, ImageFormat::Png);
    written.expect("a picture fits into memory");
    file.into_inner().into()
}

fn sun(Sheet([size, height, bands, ..]): &Sheet, x: f32, y: f32) -> usize {
    let centre = 0.4 + height * 0.2;
    let is_inside = (x - 0.5).hypot(y - centre) < 0.22 + size * 0.12;
    let band = (y - centre) * (14.0 + bands * 10.0);
    match (is_inside, y > centre && band.fract() > 0.62) {
        (true, false) => 2,
        (true, true) => 1,
        (false, _) if y > 0.78 => 1,
        (false, _) => 0,
    }
}

fn arcs(Sheet([across, down, rings, ..]): &Sheet, x: f32, y: f32) -> usize {
    let corner = |side: &f32| if *side < 0.5 { 0.0 } else { 1.0 };
    let far = (x - corner(across)).hypot(y - corner(down));
    let ring = (far * (4.0 + rings * 4.0)) as usize;
    [0, 1, 0, 2, 3, 2][ring % 6]
}

fn tiles(Sheet(chosen): &Sheet, x: f32, y: f32) -> usize {
    let (column, row) = ((x * 3.0) as usize, (y * 3.0) as usize);
    let turn = (chosen[(column + row * 2) % 6] * 40.0) as usize + column * 7 + row * 5;
    let (inner_x, inner_y) = ((x * 3.0).fract(), (y * 3.0).fract());
    let (corner_x, corner_y) = ((turn % 2) as f32, (turn / 2 % 2) as f32);
    let is_round = (inner_x - corner_x).hypot(inner_y - corner_y) < 1.0;
    let ground = turn % 4;
    if is_round {
        (ground + 1 + turn % 3) % 4
    } else {
        ground
    }
}

fn waves(Sheet([speed, start, depth, ..]): &Sheet, x: f32, y: f32) -> usize {
    let hills = [0.32, 0.52, 0.74].map(|height: f32| {
        let wave = (x * PI * (1.0 + speed * 2.0) + start * 7.0 + height * 9.0).sin();
        height + wave * (0.05 + depth * 0.07)
    });
    [0, 3, 2, 1][hills.iter().filter(|hill| y > **hill).count()]
}

fn dots(Sheet([lean, size, ..]): &Sheet, x: f32, y: f32) -> usize {
    let (across, down) = ((x * 9.0).fract() - 0.5, (y * 9.0).fract() - 0.5);
    let (column, row) = ((x * 9.0).floor() / 8.0, (y * 9.0).floor() / 8.0);
    let part = column * lean + row * (1.0 - lean);
    if across.hypot(down) < 0.08 + part * (0.3 + size * 0.12) {
        3
    } else {
        usize::from(part > 0.55)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_always_has_the_same_picture_of_its_own() {
        let one = cover("https://example.com/one", 48);
        assert_eq!(one, cover("https://example.com/one", 48));
        assert_ne!(one, cover("https://example.com/two", 48));
        let picture = image::load_from_memory(&one).unwrap();
        assert_eq!((picture.width(), picture.height()), (48, 48));
    }
}
