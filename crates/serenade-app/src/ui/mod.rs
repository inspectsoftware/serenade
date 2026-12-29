mod button;
mod cover;
mod flowing;
mod glide;
mod icon;
mod text;
mod track;

use gpui_kit::{
    AnyView, App, Empty, Rems, SharedString, StyleRefinement, Styled, Window,
    component::tooltip::Tooltip, point, prelude::*, px, rems,
};

pub use self::{
    button::{Button, FADED, IconButton},
    cover::{cover, wide_cover},
    flowing::{Flowing, in_reading_order},
    glide::glide,
    icon::{Assets, Icon, icon},
    text::{chip, link_text},
    track::{Track, TrackEvent},
};
use crate::{desk::Desk, theme::Look};

const DESIGN_REM: f32 = 16.0;

pub fn u(design_pixels: f32) -> Rems {
    rems(design_pixels / DESIGN_REM)
}

pub fn tip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        if Desk::of(cx).menu.read(cx).shown().is_some() {
            return cx.new(|_| Empty).into();
        }
        Tooltip::new(text.clone()).build(window, cx)
    }
}

pub fn focus_ring(cx: &App) -> impl Fn(StyleRefinement) -> StyleRefinement + use<> {
    let look = Look::of(cx);
    let (accent, base) = (look.accent, look.base);
    move |style| {
        let ring = |spread_radius, color| gpui_kit::BoxShadow {
            color,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(spread_radius),
            inset: false,
        };
        style.shadow(vec![ring(4.0, accent), ring(2.0, base)])
    }
}
