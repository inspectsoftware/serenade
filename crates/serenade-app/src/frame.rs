use gpui_kit::{App, Window, px};

use crate::theme::Look;

pub const SMALLEST_WINDOW: [f32; 2] = [760.0, 520.0];
pub const TITLE_BAR: f32 = 48.0;
pub const SIDEBAR: f32 = 224.0;
pub const ICON_SIDEBAR: f32 = 60.0;
pub const SIDE_PANEL: f32 = 318.0;
pub const FOOTER: f32 = 92.0;
pub const MARGIN: f32 = 10.0;
pub const PAGE_PADDING: [f32; 2] = [22.0, 24.0];

const LARGEST_COVER: f32 = 388.0;
const SMALLEST_COVER: f32 = 96.0;
const ROOM_FOR_NAMES: f32 = 150.0;
const ROOM_FOR_SHORT_NAMES: f32 = 104.0;
const LOW_ROOM: f32 = 270.0;
const SIDE_PANEL_FITS: f32 = 1060.0;
const SIDEBAR_FITS: f32 = 900.0;
const VOLUME_FITS: f32 = 820.0;
const SOUND_FITS: f32 = 640.0;
const HEART_FITS: f32 = 602.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub width: f32,
    pub has_wide_sidebar: bool,
    pub side_panel_covers: bool,
    pub has_volume_track: bool,
    pub has_sound_button: bool,
    pub has_heart: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullWindow {
    pub cover: f32,
    pub edge: f32,
    pub column: f32,
    pub words: f32,
    pub title: f32,
    pub title_lines: usize,
}

impl FullWindow {
    pub fn of(window: &Window, cx: &App) -> Self {
        let size = window.viewport_size();
        let scale = px(Look::of(cx).scale);
        Self::new(size.width / scale, size.height / scale)
    }

    pub fn new(width: f32, height: f32) -> Self {
        let room = height - TITLE_BAR - FOOTER;
        let is_low = room < LOW_ROOM;
        let names = if is_low {
            ROOM_FOR_SHORT_NAMES
        } else {
            ROOM_FOR_NAMES
        };
        let cover = LARGEST_COVER
            .min(room - names)
            .min(width * 0.38)
            .max(SMALLEST_COVER);
        let is_roomy = width >= SIDE_PANEL_FITS;
        let edge = if is_roomy { 76.0 } else { 32.0 };
        let column = edge + cover + edge * 0.75;
        Self {
            cover,
            edge,
            column,
            words: width - column - edge * 0.5,
            title: match (is_roomy, is_low) {
                (_, true) => 20.0,
                (true, _) => 30.0,
                _ => 24.0,
            },
            title_lines: if is_low { 1 } else { 2 },
        }
    }
}

impl Frame {
    pub fn of(window: &Window, cx: &App) -> Self {
        let width = window.viewport_size().width / px(1.0);
        Self::new(width / Look::of(cx).scale)
    }

    pub fn new(width: f32) -> Self {
        Self {
            width,
            has_wide_sidebar: width >= SIDEBAR_FITS,
            side_panel_covers: width < SIDE_PANEL_FITS,
            has_volume_track: width >= VOLUME_FITS,
            has_sound_button: width >= SOUND_FITS,
            has_heart: width >= HEART_FITS,
        }
    }

    pub fn sidebar(&self) -> f32 {
        if self.has_wide_sidebar {
            SIDEBAR
        } else {
            ICON_SIDEBAR
        }
    }

    pub fn page_width(&self, has_side_panel: bool) -> f32 {
        let right = if has_side_panel && !self.side_panel_covers {
            SIDE_PANEL
        } else {
            MARGIN
        };
        self.width - self.sidebar() - right - 2.0 * PAGE_PADDING[1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_give_way_one_after_the_other() {
        let parts = |width| {
            let frame = Frame::new(width);
            [
                !frame.side_panel_covers,
                frame.has_wide_sidebar,
                frame.has_volume_track,
                frame.has_sound_button,
                frame.has_heart,
            ]
        };
        assert_eq!(parts(1096.0), [true, true, true, true, true]);
        assert_eq!(parts(1059.0), [false, true, true, true, true]);
        assert_eq!(parts(899.0), [false, false, true, true, true]);
        assert_eq!(parts(SMALLEST_WINDOW[0]), [false, false, false, true, true]);
        assert_eq!(parts(SMALLEST_WINDOW[0] / 1.5), [false; 5]);
    }

    #[test]
    fn cover_and_lyrics_share_the_window() {
        let large = FullWindow::new(1920.0, 1040.0);
        assert_eq!(large.cover, LARGEST_COVER);
        for [width, height] in [SMALLEST_WINDOW, [506.0, 346.0], [1096.0, 690.0]] {
            let full = FullWindow::new(width, height);
            assert!(full.words > width * 0.4, "{full:?}");
            assert!(full.cover >= SMALLEST_COVER, "{full:?}");
        }
    }

    #[test]
    fn the_page_gets_the_room_that_is_left() {
        assert_eq!(Frame::new(1096.0).page_width(true), 506.0);
        assert_eq!(Frame::new(1096.0).page_width(false), 814.0);
        assert_eq!(Frame::new(760.0).page_width(true), 642.0);
    }
}
