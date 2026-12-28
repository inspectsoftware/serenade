use gpui_kit::{
    AnyElement, App, ImageSource, ObjectFit, Styled, StyledImage, Window, div, img, prelude::*, px,
};
use serenade_core::catalogue::Cover;

use super::{Icon, icon, u};
use crate::{covers::Shape, desk::Desk, theme::Look};

const SIZES: [u32; 8] = [64, 96, 128, 192, 256, 384, 544, 800];

pub fn cover(
    picture: Option<&Cover>,
    size: f32,
    corners: f32,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    framed(picture, [size, size], corners, Shape::Square, window, cx)
}

pub fn wide_cover(
    picture: Option<&Cover>,
    width: f32,
    corners: f32,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let size = [width, width * 9.0 / 16.0];
    framed(picture, size, corners, Shape::Wide, window, cx)
}

fn framed(
    picture: Option<&Cover>,
    [width, height]: [f32; 2],
    corners: f32,
    shape: Shape,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let pixels = pixels_for(width, window);
    let shown = picture.and_then(|picture| {
        let covers = Desk::of(cx).covers.clone();
        covers.update(cx, |covers, cx| covers.picture(picture, pixels, shape, cx))
    });
    let look = Look::of(cx);
    let frame = div()
        .w(u(width))
        .h(u(height))
        .flex_none()
        .overflow_hidden()
        .rounded(u(corners))
        .bg(look.raised);
    match shown {
        Some(shown) => frame
            .child(
                img(ImageSource::Render(shown))
                    .size_full()
                    .rounded(u(corners))
                    .object_fit(ObjectFit::Cover),
            )
            .into_any_element(),
        None => frame
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Note, height * 0.36).text_color(look.muted.opacity(0.6)))
            .into_any_element(),
    }
}

fn pixels_for(size: f32, window: &Window) -> u32 {
    let wanted = u(size).to_pixels(window.rem_size()) * window.scale_factor() / px(1.0);
    let larger = SIZES.into_iter().find(|size| *size as f32 >= wanted);
    larger.unwrap_or(SIZES[SIZES.len() - 1])
}
