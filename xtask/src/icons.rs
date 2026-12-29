use std::{fs, io::Cursor, path::Path};

use image::{ImageFormat, RgbaImage};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree},
};

use crate::{Failure, app::repository};

const FOLDER: &str = "assets/icon";
const ICON: &str = "serenade.ico";
const LARGE: &str = "serenade.svg";
const MEDIUM: &str = "serenade-medium.svg";
const SMALL: &str = "serenade-small.svg";
const INSTALLER: &str = "installer.svg";
const INSTALLER_HEIGHT: u32 = 1022;
const INSTALLER_SIDE: u32 = 192;
const LARGEST_SMALL_SIDE: u32 = 24;
const LARGEST_MEDIUM_SIDE: u32 = 40;
const SIDES: [u32; 14] = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256];
const FIRST_SIDE_AS_PNG: u32 = 256;
const DIRECTORY_START: usize = 6;
const DIRECTORY_ENTRY: usize = 16;

pub fn draw() -> Result<(), Failure> {
    let folder = Path::new(FOLDER);
    let large = picture(&folder.join(LARGE))?;
    let medium = picture(&folder.join(MEDIUM))?;
    let small = picture(&folder.join(SMALL))?;
    let mut drawn = Vec::new();
    for side in SIDES {
        let tree = if side <= LARGEST_SMALL_SIDE {
            &small
        } else if side <= LARGEST_MEDIUM_SIDE {
            &medium
        } else {
            &large
        };
        let image = drawn_at(tree, side)?;
        let stored = if side < FIRST_SIDE_AS_PNG {
            as_bitmap(&image)?
        } else {
            as_png(&image)?
        };
        drawn.push((side, stored));
    }
    let to = folder.join(ICON);
    fs::write(&to, icon_file(&drawn)?)?;
    println!("drew {}", to.display());
    Ok(())
}

/// The pictures of the installer, large enough for a screen at 250 %.
pub fn draw_for_installer(into: &Path) -> Result<(), Failure> {
    let folder = repository().join(FOLDER);
    let (large, side) = (
        picture(&folder.join(INSTALLER))?,
        picture(&folder.join(LARGE))?,
    );
    let width = INSTALLER_HEIGHT as f32 * large.size().width() / large.size().height();
    let large = drawn_with(&large, [width.round() as u32, INSTALLER_HEIGHT])?;
    fs::write(into.join("wizard.png"), as_png(&large)?)?;
    let small = drawn_at(&side, INSTALLER_SIDE)?;
    fs::write(into.join("wizard-small.png"), as_png(&small)?)?;
    fs::copy(folder.join(ICON), into.join(ICON))?;
    Ok(())
}

fn picture(from: &Path) -> Result<Tree, Failure> {
    let text = fs::read_to_string(from).map_err(|error| format!("{}: {error}", from.display()))?;
    Ok(Tree::from_str(&text, &Options::default())?)
}

fn drawn_at(tree: &Tree, side: u32) -> Result<RgbaImage, Failure> {
    drawn_with(tree, [side, side])
}

fn drawn_with(tree: &Tree, [width, height]: [u32; 2]) -> Result<RgbaImage, Failure> {
    let mut canvas = Pixmap::new(width, height).ok_or("the icon has no size")?;
    let size = tree.size();
    let scale = Transform::from_scale(width as f32 / size.width(), height as f32 / size.height());
    resvg::render(tree, scale, &mut canvas.as_mut());
    let pixels = canvas
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let plain = pixel.demultiply();
            [plain.red(), plain.green(), plain.blue(), plain.alpha()]
        })
        .collect();
    Ok(RgbaImage::from_raw(width, height, pixels).ok_or("the icon has missing pixels")?)
}

fn as_png(image: &RgbaImage) -> Result<Vec<u8>, Failure> {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

fn as_bitmap(image: &RgbaImage) -> Result<Vec<u8>, Failure> {
    let (width, height) = image.dimensions();
    let mask_row = width.div_ceil(32) * 4;
    let mut bitmap = Vec::new();
    bitmap.extend(40_u32.to_le_bytes());
    bitmap.extend(width.to_le_bytes());
    bitmap.extend((height * 2).to_le_bytes());
    bitmap.extend(1_u16.to_le_bytes());
    bitmap.extend(32_u16.to_le_bytes());
    bitmap.extend([0; 24]);
    for row in image.rows().rev() {
        for pixel in row {
            let [red, green, blue, alpha] = pixel.0;
            bitmap.extend([blue, green, red, alpha]);
        }
    }
    bitmap.resize(bitmap.len() + usize::try_from(mask_row * height)?, 0);
    Ok(bitmap)
}

fn icon_file(drawn: &[(u32, Vec<u8>)]) -> Result<Vec<u8>, Failure> {
    let mut file = Vec::new();
    file.extend([0, 0, 1, 0]);
    file.extend(u16::try_from(drawn.len())?.to_le_bytes());
    let mut start = DIRECTORY_START + DIRECTORY_ENTRY * drawn.len();
    for (side, stored) in drawn {
        let side = u8::try_from(*side).unwrap_or(0);
        file.extend([side, side, 0, 0]);
        file.extend(1_u16.to_le_bytes());
        file.extend(32_u16.to_le_bytes());
        file.extend(u32::try_from(stored.len())?.to_le_bytes());
        file.extend(u32::try_from(start)?.to_le_bytes());
        start += stored.len();
    }
    for (_, stored) in drawn {
        file.extend(stored);
    }
    Ok(file)
}
