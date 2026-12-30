mod button;
mod cover;
mod flowing;
mod glide;
mod icon;
mod measure;
mod reach;
mod scroll;
mod spoken;
mod text;
mod track;

use gpui_kit::{
    AnyView, App, Div, Empty, Hsla, Rems, SharedString, StyleRefinement, Styled, Window,
    component::tooltip::Tooltip, div, point, prelude::*, px, rems,
};

pub use self::{
    button::{Button, FADED, IconButton},
    cover::{cover, wide_cover},
    flowing::{Flowing, in_reading_order},
    glide::glide,
    icon::{Assets, Icon, icon},
    measure::{Space, TextSize},
    reach::{PressExt, under_the_mouse},
    scroll::{ControlExt, scrolling, scrolling_sideways},
    spoken::SpokenExt,
    text::{chip, heading, link_text, link_told_as, prose, text_button},
    track::{Track, TrackEvent},
};
use crate::{desk::Desk, theme::Look};

const DESIGN_REM: f32 = 16.0;

pub fn u(design_pixels: f32) -> Rems {
    rems(design_pixels / DESIGN_REM)
}

#[derive(Clone, Copy)]
pub struct Edges(Option<[Hsla; 2]>);

impl From<&Look> for Edges {
    fn from(look: &Look) -> Self {
        Self(look.is_high_contrast.then_some([look.text, look.accent]))
    }
}

/// Lines that only high contrast needs, where all grounds are nearly the same.
pub trait EdgeExt: Styled + Sized {
    fn edged(self, edges: impl Into<Edges>) -> Self {
        self.lined(edges.into().0.map(|[text, _]| text))
    }

    /// Shows that this one is chosen or plays now.
    fn marked(self, edges: impl Into<Edges>) -> Self {
        self.lined(edges.into().0.map(|[_, accent]| accent))
    }

    fn lined(self, colour: Option<Hsla>) -> Self {
        match colour {
            Some(colour) => self.border_1().border_color(colour),
            None => self,
        }
    }
}

impl<E: Styled> EdgeExt for E {}

/// The ground that the library, the page and the queue each lie on.
pub fn panel(look: &Look) -> Div {
    let strength = if look.is_high_contrast { 1.0 } else { 0.62 };
    div()
        .overflow_hidden()
        .rounded(u(look.corners(12.0)))
        .bg(look.panel.opacity(strength))
        .edged(look)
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
