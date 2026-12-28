use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeMode},
    hsla, px, transparent_black,
};

use super::Look;

const TEXT_SIZE: f32 = 16.0;
const CORNERS: f32 = 8.0;
const LARGE_CORNERS: f32 = 10.0;

pub fn dress(look: &Look, cx: &mut App) {
    let mode = if look.is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        let hover = look.raised.opacity(0.6);
        let line = if look.is_high_contrast {
            look.text
        } else {
            look.text.opacity(0.12)
        };
        let selection = look.accent.opacity(0.35);
        let close: Hsla = hsla(0.99, 0.75, 0.45, 1.0);
        theme.font_family = look.font.clone();
        theme.font_size = px(TEXT_SIZE * look.text_scale);
        theme.radius = px(look.corners(CORNERS));
        theme.radius_lg = px(look.corners(LARGE_CORNERS));
        theme.background = look.base;
        theme.foreground = look.text;
        theme.border = line;
        theme.input = line;
        theme.ring = look.accent;
        theme.caret = look.accent;
        theme.selection = selection;
        theme.muted = look.raised;
        theme.muted_foreground = look.muted;
        theme.accent = look.raised;
        theme.accent_foreground = look.text;
        theme.primary = look.accent;
        theme.primary_hover = look.accent.opacity(0.9);
        theme.primary_active = look.accent.opacity(0.8);
        theme.primary_foreground = look.on_accent;
        theme.secondary = look.raised;
        theme.secondary_hover = hover;
        theme.secondary_active = look.raised;
        theme.secondary_foreground = look.text;
        theme.popover = look.panel;
        theme.popover_foreground = look.text;
        theme.title_bar = transparent_black();
        theme.title_bar_border = transparent_black();
        theme.danger = close;
        theme.danger_hover = close;
        theme.danger_active = close.opacity(0.85);
        theme.danger_foreground = hsla(0.0, 0.0, 1.0, 1.0);
        theme.link = look.accent;
        theme.list_active = look.raised;
        theme.list_hover = hover;
        theme.scrollbar = transparent_black();
        theme.scrollbar_thumb = look.text.opacity(0.28);
        theme.scrollbar_thumb_hover = look.text.opacity(0.45);
        theme.slider_bar = look.accent;
        theme.slider_thumb = look.accent;
        theme.switch = look.text.opacity(0.35);
        theme.switch_thumb = look.base;
        theme.skeleton = look.raised;
    });
}
