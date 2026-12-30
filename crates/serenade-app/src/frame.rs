use gpui_kit::{App, Window, px};

use crate::{theme::Look, ui::TextSize};

pub const SMALLEST_WINDOW: [f32; 2] = [760.0, 520.0];
pub const TITLE_BAR: f32 = 48.0;
pub const LIBRARY: f32 = 264.0;
pub const FOLDED_LIBRARY: f32 = 64.0;
pub const SIDE_PANEL: f32 = 340.0;
pub const PLAYER_BAR: f32 = 68.0;
pub const MARGIN: f32 = 8.0;
pub const FOOTER: f32 = PLAYER_BAR + 2.0 * MARGIN;
pub const VIDEO_STRIP: f32 = 40.0;
pub const PAGE_EDGE: f32 = 24.0;
pub const PANEL_EDGE: f32 = 16.0;
pub const FOOTER_EDGE: f32 = 12.0;

const WIDEST_PAGE: f32 = 1720.0;
const VIDEO_CORNER: f32 = 356.0;
const VIDEO_SHAPE: f32 = 16.0 / 9.0;
const LARGEST_COVER: f32 = 388.0;
const SMALLEST_COVER: f32 = 96.0;
const ROOM_FOR_NAMES: f32 = 150.0;
const ROOM_FOR_SHORT_NAMES: f32 = 104.0;
const LOW_ROOM: f32 = 270.0;
const WIDE_ROOM: f32 = 1060.0;
const SIDE_PANEL_FITS: f32 = 1180.0;
const LIBRARY_FITS: f32 = 960.0;
const SMALLEST_PANEL_COVER: f32 = 120.0;
const PANEL_COVER_PART: f32 = 0.36;
const PANEL_NAMES: f32 = 72.0;
const LEAST_LIST: f32 = 204.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub has_wide_library: bool,
    pub side_panel_covers: bool,
}

/// The bar of the player. Its middle part stands in the middle of the window at every width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerBar {
    pub middle: f32,
    pub has_heart: bool,
    pub has_sound_button: bool,
    pub has_window_buttons: bool,
    pub has_volume_track: bool,
    pub has_long_chips: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullWindow {
    pub cover: f32,
    pub edge: f32,
    pub column: f32,
    pub words: f32,
    pub title: TextSize,
    pub title_lines: usize,
}

impl PlayerBar {
    const VOLUME_TRACK: f32 = 390.0;
    const WINDOW_BUTTONS: f32 = 256.0;
    const SOUND_BUTTON: f32 = 190.0;
    const LEAST_MIDDLE: f32 = 250.0;
    const LEAST_MIDDLE_IN_SMALL_WINDOW: f32 = 230.0;
    const MIDDLE_FOR_LONG_CHIPS: f32 = 280.0;
    const SMALLEST_MIDDLE: f32 = 200.0;
    const LARGEST_MIDDLE: f32 = 720.0;
    const MIDDLE_PART: f32 = 0.38;

    pub fn new(window_width: f32) -> Self {
        let room = window_width - 2.0 * (MARGIN + FOOTER_EDGE);
        let steps = [
            (Self::VOLUME_TRACK, Self::LEAST_MIDDLE),
            (Self::WINDOW_BUTTONS, Self::LEAST_MIDDLE_IN_SMALL_WINDOW),
            (Self::SOUND_BUTTON, Self::LEAST_MIDDLE_IN_SMALL_WINDOW),
        ];
        let beside = steps
            .into_iter()
            .find(|(beside, middle)| room - 2.0 * (beside + FOOTER_EDGE) >= *middle)
            .map_or(0.0, |(beside, _)| beside);
        let middle = (room * Self::MIDDLE_PART)
            .clamp(Self::SMALLEST_MIDDLE, Self::LARGEST_MIDDLE)
            .min(room - 2.0 * (beside + FOOTER_EDGE));
        Self {
            middle,
            has_heart: beside >= Self::SOUND_BUTTON,
            has_sound_button: beside >= Self::SOUND_BUTTON,
            has_window_buttons: beside >= Self::WINDOW_BUTTONS,
            has_volume_track: beside >= Self::VOLUME_TRACK,
            has_long_chips: middle >= Self::MIDDLE_FOR_LONG_CHIPS,
        }
    }
}

impl FullWindow {
    pub fn of(window: &Window, cx: &App) -> Self {
        let frame = Frame::of(window, cx);
        Self::new(frame.width, frame.height)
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
        let is_roomy = width >= WIDE_ROOM;
        let edge = if is_roomy { 76.0 } else { 32.0 };
        let column = edge + cover + edge * 0.75;
        Self {
            cover,
            edge,
            column,
            words: width - column - edge * 0.5,
            title: match (is_roomy, is_low) {
                (_, true) => TextSize::Section,
                (true, _) => TextSize::Page,
                _ => TextSize::Title,
            },
            title_lines: if is_low { 1 } else { 2 },
        }
    }
}

impl Frame {
    pub fn of(window: &Window, cx: &App) -> Self {
        let size = window.viewport_size();
        let scale = px(Look::of(cx).scale);
        Self::new(size.width / scale, size.height / scale)
    }

    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            has_wide_library: width >= LIBRARY_FITS,
            side_panel_covers: width < SIDE_PANEL_FITS,
        }
    }

    pub fn library(&self) -> f32 {
        if self.has_wide_library {
            LIBRARY
        } else {
            FOLDED_LIBRARY
        }
    }

    fn middle(&self) -> f32 {
        self.height - TITLE_BAR - FOOTER
    }

    /// The size of the cover above the queue, if the queue still has room below it.
    pub fn panel_cover(&self) -> Option<f32> {
        let left = self.middle() - PANEL_EDGE - PANEL_NAMES - LEAST_LIST;
        let cover = (self.middle() * PANEL_COVER_PART)
            .min(SIDE_PANEL - 2.0 * PANEL_EDGE)
            .min(left);
        (cover >= SMALLEST_PANEL_COVER).then_some(cover)
    }

    /// The height of the video above the queue, if both have room.
    pub fn panel_video(&self, least: f32) -> Option<f32> {
        let height = (SIDE_PANEL / VIDEO_SHAPE).max(least);
        let left = self.middle() - VIDEO_STRIP - PANEL_NAMES - LEAST_LIST;
        (height <= left && least <= SIDE_PANEL).then_some(height)
    }

    /// The size of a small video beside the page. Neither side falls below `least` while the
    /// window has room for that.
    pub fn video_corner(&self, has_side_panel: bool, least: f32) -> [f32; 2] {
        let panel = if has_side_panel { SIDE_PANEL } else { 0.0 };
        let wide = self.width - panel - 4.0 * MARGIN;
        let high = self.middle() - VIDEO_STRIP - 2.0 * MARGIN;
        let shaped = VIDEO_CORNER.max(least * VIDEO_SHAPE);
        let width = shaped.min(high * VIDEO_SHAPE).max(least).min(wide);
        [width, (width / VIDEO_SHAPE).max(least)]
    }

    pub fn page_width(&self, has_side_panel: bool) -> f32 {
        let side = if has_side_panel && !self.side_panel_covers {
            SIDE_PANEL + MARGIN
        } else {
            0.0
        };
        let room = self.width - self.library() - side - 3.0 * MARGIN;
        room.min(WIDEST_PAGE) - 2.0 * PAGE_EDGE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_give_way_one_after_the_other() {
        let parts = |width| {
            let (frame, bar) = (Frame::new(width, 700.0), PlayerBar::new(width));
            [
                !frame.side_panel_covers,
                bar.has_volume_track,
                frame.has_wide_library,
                bar.has_window_buttons,
                bar.has_sound_button,
                bar.has_heart,
            ]
        };
        assert_eq!(parts(1180.0), [true; 6]);
        assert_eq!(parts(1179.0), [false, true, true, true, true, true]);
        assert_eq!(parts(1096.0), [false, true, true, true, true, true]);
        assert_eq!(parts(1000.0), [false, false, true, true, true, true]);
        assert_eq!(parts(900.0), [false, false, false, true, true, true]);
        let smallest = SMALLEST_WINDOW[0];
        assert_eq!(parts(smallest), [false, false, false, false, true, true]);
        assert_eq!(parts(smallest / 1.5), [false; 6]);
    }

    #[test]
    fn the_player_bar_uses_no_more_room_than_there_is() {
        for width in (506..4000).map(|width| width as f32) {
            let bar = PlayerBar::new(width);
            let beside = (width - 2.0 * (MARGIN + FOOTER_EDGE) - bar.middle) / 2.0 - FOOTER_EDGE;
            let needed = match (bar.has_volume_track, bar.has_window_buttons, bar.has_heart) {
                (true, ..) => PlayerBar::VOLUME_TRACK,
                (_, true, _) => PlayerBar::WINDOW_BUTTONS,
                (.., true) => PlayerBar::SOUND_BUTTON,
                _ => 112.0,
            };
            assert!(beside > needed - 0.01, "{width}: {beside} for {needed}");
        }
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
    fn a_small_video_keeps_its_least_size() {
        let usual = Frame::new(1360.0, 850.0).video_corner(true, 200.0);
        assert_eq!(usual, [356.0, 200.25]);
        let [width, height] = SMALLEST_WINDOW.map(|side| side / 1.5);
        let large_text = Frame::new(width, height);
        let least = 200.0 / 1.5;
        for has_side_panel in [false, true] {
            let video = large_text.video_corner(has_side_panel, least);
            assert!(video[0] >= least && video[1] >= least, "{video:?}");
            assert!(video[1] < height - TITLE_BAR - FOOTER, "{video:?}");
        }
        let small_text = Frame::new(950.0, 650.0).video_corner(false, 250.0);
        assert!(small_text[0] > 444.0 && small_text[1] >= 250.0);
    }

    #[test]
    fn the_queue_keeps_its_room_below_the_cover() {
        let frame = |height| Frame::new(1360.0, height);
        assert_eq!(frame(1100.0).panel_cover(), Some(308.0));
        assert_eq!(frame(850.0).panel_video(200.0), Some(200.0));
        for height in (300..1200).map(|height| height as f32) {
            let list = |picture| height - TITLE_BAR - FOOTER - PANEL_NAMES - picture;
            if let Some(cover) = frame(height).panel_cover() {
                assert!(list(cover + PANEL_EDGE) >= LEAST_LIST);
            }
            if let Some(video) = frame(height).panel_video(200.0) {
                assert!(list(video + VIDEO_STRIP) >= LEAST_LIST);
            }
        }
        assert_eq!(frame(SMALLEST_WINDOW[1]).panel_cover(), None);
        assert_eq!(frame(SMALLEST_WINDOW[1]).panel_video(200.0), None);
    }

    #[test]
    fn the_page_gets_the_room_that_is_left() {
        let page = |width, has_side| Frame::new(width, 850.0).page_width(has_side);
        assert_eq!(page(1360.0, true), 676.0);
        assert_eq!(page(1360.0, false), 1024.0);
        assert_eq!(page(760.0, true), 624.0);
        assert_eq!(page(3840.0, false), WIDEST_PAGE - 2.0 * PAGE_EDGE);
    }
}
