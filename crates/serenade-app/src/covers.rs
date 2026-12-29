use std::{collections::HashMap, io::Cursor, sync::Arc};

use bytes::Bytes;
use gpui_kit::{App, AppContext, AsyncApp, Context, RenderImage, Task, WeakEntity, Window};
use image::{
    DynamicImage, Frame, ImageError, ImageFormat, ImageReader, Limits, RgbaImage,
    imageops::{self, FilterType},
};
use serenade_core::catalogue::Cover;
use url::Url;

use crate::catalogue::{Catalogue, Trouble};

const LARGEST_SIDE: u32 = 4096;
const LARGEST_PICTURE: u64 = 80 << 20;
const USUAL_LIMIT: usize = 16 << 20;
const LARGE: u32 = 544;
const AT_ONCE: usize = 12;
const DRAWS_WAITED: u64 = 2;

pub struct Covers {
    catalogue: Arc<dyn Catalogue>,
    known: HashMap<Key, State>,
    waiting: Vec<(Key, Cover)>,
    loading: usize,
    bytes: usize,
    limit: usize,
    draw: u64,
    full_draw: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Square,
    Wide,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    url: Url,
    pixels: u32,
    shape: Shape,
}

enum State {
    Waiting {
        wanted_in: u64,
    },
    Loading(#[expect(dead_code, reason = "its drop stops the load")] Task<()>),
    Ready {
        picture: Arc<RenderImage>,
        used_in: u64,
        bytes: usize,
    },
    Missing,
}

impl Covers {
    pub fn new(catalogue: Arc<dyn Catalogue>) -> Self {
        Self {
            catalogue,
            known: HashMap::new(),
            waiting: Vec::new(),
            loading: 0,
            bytes: 0,
            limit: USUAL_LIMIT,
            draw: 0,
            full_draw: None,
        }
    }

    pub fn begin_draw(&mut self, window: &mut Window, cx: &mut App) {
        self.draw += 1;
        if let Some(full_draw) = self.full_draw.filter(|full_draw| self.draw > *full_draw) {
            self.full_draw = None;
            self.let_go_of_unseen(full_draw, window, cx);
        }
    }

    pub fn picture(
        &mut self,
        cover: &Cover,
        pixels: u32,
        shape: Shape,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let key = Key {
            url: cover.sized(pixels),
            pixels,
            shape,
        };
        let draw = self.draw;
        match self.known.get_mut(&key) {
            Some(State::Ready {
                picture, used_in, ..
            }) => {
                *used_in = draw;
                return Some(picture.clone());
            }
            Some(State::Waiting { wanted_in }) => *wanted_in = draw,
            Some(State::Loading(_) | State::Missing) => {}
            None => {
                self.known
                    .insert(key.clone(), State::Waiting { wanted_in: draw });
                self.waiting.push((key, cover.clone()));
                self.load_next(cx);
            }
        }
        None
    }

    pub fn ask(&self, cover: &Cover, pixels: u32, cx: &App) -> Task<Option<RgbaImage>> {
        let answer = self.catalogue.cover(cover, pixels);
        cx.background_spawn(async move { read(&answer.await.ok()?).ok() })
    }

    /// A small square picture as a PNG file.
    pub fn file(&self, cover: &Cover, pixels: u32, cx: &App) -> Task<Option<Vec<u8>>> {
        let answer = self.catalogue.cover(cover, pixels);
        cx.background_spawn(async move {
            let picture = fitted(read(&answer.await.ok()?).ok()?, pixels, Shape::Square);
            let mut file = Cursor::new(Vec::new());
            picture.write_to(&mut file, ImageFormat::Png).ok()?;
            Some(file.into_inner())
        })
    }

    pub fn try_missing_again(&mut self, cx: &mut Context<Self>) {
        self.known
            .retain(|_, state| !matches!(state, State::Missing));
        cx.notify();
    }

    /// For an app without windows. The pictures come back from the disk.
    pub fn let_go_of_all(&mut self) {
        self.full_draw = None;
        self.bytes = 0;
        self.known
            .retain(|_, state| !matches!(state, State::Ready { .. }));
    }

    fn load_next(&mut self, cx: &mut Context<Self>) {
        while self.loading < AT_ONCE
            && let Some((key, cover)) = self.waiting.pop()
        {
            let draw = self.draw;
            let is_still_wanted = matches!(
                self.known.get(&key),
                Some(State::Waiting { wanted_in }) if wanted_in + DRAWS_WAITED >= draw
            );
            if is_still_wanted {
                self.loading += 1;
                let task = self.load(key.clone(), &cover, cx);
                self.known.insert(key, State::Loading(task));
            } else {
                self.known.remove(&key);
            }
        }
    }

    fn load(&self, key: Key, cover: &Cover, cx: &mut Context<Self>) -> Task<()> {
        let answer = self.catalogue.cover(cover, key.pixels);
        let (pixels, shape) = (key.pixels, key.shape);
        let drawn = cx.background_spawn(async move {
            let bytes = answer.await?;
            let picture = read(&bytes).map_err(|error| Trouble::Other(error.to_string()))?;
            Ok(ready_to_draw(&fitted(picture, pixels, shape)))
        });
        cx.spawn(async move |covers: WeakEntity<Self>, cx: &mut AsyncApp| {
            let drawn: Result<RenderImage, Trouble> = drawn.await;
            let _ = covers.update(cx, |covers, cx| covers.loaded(key, drawn, cx));
        })
    }

    fn loaded(&mut self, key: Key, drawn: Result<RenderImage, Trouble>, cx: &mut Context<Self>) {
        self.loading -= 1;
        let state = match drawn {
            Ok(picture) => {
                let bytes = picture.as_bytes(0).map_or(0, <[u8]>::len);
                self.bytes += bytes;
                State::Ready {
                    picture: Arc::new(picture),
                    used_in: self.draw,
                    bytes,
                }
            }
            Err(_) => State::Missing,
        };
        let is_large = key.pixels >= LARGE;
        self.known.insert(key, state);
        self.make_room(is_large, cx);
        self.load_next(cx);
        cx.notify();
    }

    fn make_room(&mut self, has_new_large: bool, cx: &mut App) {
        if (has_new_large || self.bytes > self.limit) && self.full_draw.is_none() {
            self.full_draw = Some(self.draw + 1);
            cx.refresh_windows();
        }
    }

    fn bytes_seen_since(&self, draw: u64) -> usize {
        let states = self.known.values();
        states
            .filter_map(|state| match state {
                State::Ready { used_in, bytes, .. } if *used_in >= draw => Some(*bytes),
                _ => None,
            })
            .sum()
    }

    fn let_go_of_unseen(&mut self, full_draw: u64, window: &mut Window, cx: &mut App) {
        let mut unseen: Vec<_> = self
            .known
            .iter()
            .filter_map(|(key, state)| match state {
                State::Ready { used_in, .. } if *used_in < full_draw => {
                    Some((*used_in, key.clone()))
                }
                _ => None,
            })
            .collect();
        unseen.sort_by_key(|(used_in, _)| *used_in);
        self.limit = limit_for(self.bytes_seen_since(full_draw));
        let wanted = if self.bytes > self.limit {
            self.limit / 10 * 7
        } else {
            self.limit
        };
        for (_, key) in unseen {
            if self.bytes <= wanted && key.pixels < LARGE {
                continue;
            }
            if let Some(State::Ready { picture, bytes, .. }) = self.known.remove(&key) {
                self.bytes -= bytes;
                cx.drop_image(picture, Some(window));
            }
        }
    }
}

/// A large screen shows more than the usual limit at once and has to scroll back smoothly too.
fn limit_for(seen: usize) -> usize {
    USUAL_LIMIT.max(seen * 2)
}

fn read(bytes: &Bytes) -> Result<RgbaImage, ImageError> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST_SIDE);
    limits.max_image_height = Some(LARGEST_SIDE);
    limits.max_alloc = Some(LARGEST_PICTURE);
    reader.limits(limits);
    Ok(reader.decode()?.into_rgba8())
}

impl Shape {
    fn largest_in(self, width: u32, height: u32) -> (u32, u32) {
        match self {
            Self::Square => (width.min(height), width.min(height)),
            Self::Wide => (width.min(height * 16 / 9), height.min(width * 9 / 16)),
        }
    }
}

fn fitted(picture: RgbaImage, pixels: u32, shape: Shape) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let has_black_bars = width * 3 == height * 4;
    let inner = if has_black_bars {
        height * 3 / 4
    } else {
        height
    };
    let (wide, high) = shape.largest_in(width, inner);
    let cut = if (wide, high) == (width, height) {
        picture
    } else {
        let corner = ((width - wide) / 2, (height - high) / 2);
        imageops::crop_imm(&picture, corner.0, corner.1, wide, high).to_image()
    };
    if wide <= pixels {
        return cut;
    }
    let smaller = (pixels * high / wide).max(1);
    DynamicImage::ImageRgba8(cut)
        .resize_exact(pixels, smaller, FilterType::Triangle)
        .into_rgba8()
}

fn ready_to_draw(picture: &RgbaImage) -> RenderImage {
    let mut picture = picture.clone();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    RenderImage::new([Frame::new(picture)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Bytes {
        let picture = RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]));
        let mut bytes = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes.into()
    }

    #[test]
    fn pictures_are_cut_to_their_shape_and_never_enlarged() {
        let cut = |width, height, pixels, shape| {
            fitted(read(&png(width, height)).unwrap(), pixels, shape).dimensions()
        };
        assert_eq!(cut(1280, 720, 64, Shape::Square), (64, 64));
        assert_eq!(cut(40, 40, 64, Shape::Square), (40, 40));
        assert_eq!(cut(480, 360, 544, Shape::Square), (270, 270));
        assert_eq!(cut(480, 360, 544, Shape::Wide), (480, 270));
        assert_eq!(cut(1280, 720, 384, Shape::Wide), (384, 216));
        assert_eq!(cut(544, 544, 384, Shape::Wide), (384, 216));
        assert_eq!(cut(4, 1, 1, Shape::Wide), (1, 1));
    }

    #[test]
    fn the_screen_gets_blue_green_red() {
        let drawn = ready_to_draw(&read(&png(1, 1)).unwrap());
        assert_eq!(drawn.as_bytes(0).unwrap(), [30, 20, 10, 255]);
    }

    #[test]
    fn huge_and_broken_pictures_are_refused() {
        assert!(read(&png(LARGEST_SIDE + 1, 1)).is_err());
        assert!(read(&Bytes::from_static(b"<html>")).is_err());
        assert!(read(&Bytes::new()).is_err());
    }
}
