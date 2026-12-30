use gpui_kit::AnyWindowHandle;
use serde::{Deserialize, Serialize};

use serenade_services::Update;

use crate::crash::Report;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Queue,
    Lyrics,
    Sound,
}

/// What the listener did with the panel at the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    /// Nothing yet. The queue shows where it has room beside the page.
    #[default]
    Usual,
    Open(Side),
    Closed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mini {
    #[default]
    Closed,
    Opening,
    Open(AnyWindowHandle),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    CloseQuestion,
    CrashReport(Report),
    Update(Update),
}

/// Whether the app has its main window or is only next to the clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    #[default]
    Shown,
    Hidden,
}

#[derive(Debug, Default)]
pub struct Arrangement {
    panel: Panel,
    has_room_beside: bool,
    fills_window: bool,
    filled_before_video: Option<bool>,
    pub mini: Mini,
    pub mini_place: Option<[f32; 2]>,
    pub main: Option<AnyWindowHandle>,
    pub presence: Presence,
    pub has_tray: bool,
    pub dialog: Option<Dialog>,
}

impl Arrangement {
    pub fn new(panel: Panel, mini_place: Option<[f32; 2]>) -> Self {
        Self {
            panel,
            mini_place,
            ..Self::default()
        }
    }

    pub fn side(&self) -> Option<Side> {
        match self.panel {
            _ if self.fills_window => None,
            Panel::Usual if self.has_room_beside => Some(Side::Queue),
            Panel::Open(side) => Some(side),
            Panel::Usual | Panel::Closed => None,
        }
    }

    pub fn panel(&self) -> Panel {
        self.panel
    }

    pub fn make_room_beside(&mut self, has_room: bool) {
        self.has_room_beside = has_room;
    }

    pub fn fills_window(&self) -> bool {
        self.fills_window
    }

    pub fn shows_lyrics(&self) -> bool {
        let is_large = self.fills_window && self.filled_before_video.is_none();
        self.side() == Some(Side::Lyrics) || is_large || self.mini != Mini::Closed
    }

    pub fn toggle(&mut self, side: Side) {
        if self.side() == Some(side) {
            self.close_side();
        } else {
            self.open(side);
        }
    }

    pub fn open(&mut self, side: Side) {
        self.panel = Panel::Open(side);
        self.fills_window = false;
    }

    pub fn close_side(&mut self) {
        self.panel = if self.has_room_beside {
            Panel::Closed
        } else {
            Panel::Usual
        };
    }

    pub fn fill_window(&mut self, fills_window: bool) {
        self.fills_window = fills_window;
    }

    pub fn video_opens(&mut self) {
        self.filled_before_video = Some(self.fills_window);
        self.fills_window = true;
    }

    pub fn video_goes(&mut self) {
        let filled_before = self.filled_before_video.take();
        self.fills_window &= filled_before.unwrap_or(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_queue() -> Arrangement {
        Arrangement::new(Panel::Open(Side::Queue), None)
    }

    #[test]
    fn the_queue_shows_by_itself_only_where_it_has_room() {
        let mut arrangement = Arrangement::default();
        assert_eq!(arrangement.side(), None);
        arrangement.make_room_beside(true);
        assert_eq!(arrangement.side(), Some(Side::Queue));
        arrangement.toggle(Side::Queue);
        assert_eq!(arrangement.side(), None);
        assert_eq!(arrangement.panel(), Panel::Closed);
    }

    #[test]
    fn a_panel_closed_over_the_page_comes_back_beside_it() {
        let mut arrangement = with_queue();
        arrangement.close_side();
        assert_eq!(arrangement.side(), None);
        arrangement.make_room_beside(true);
        assert_eq!(arrangement.side(), Some(Side::Queue));
    }

    #[test]
    fn the_full_view_covers_the_side_and_gives_it_back() {
        let mut arrangement = with_queue();
        assert!(!arrangement.shows_lyrics());
        arrangement.fill_window(true);
        assert_eq!(arrangement.side(), None);
        assert_eq!(arrangement.panel(), Panel::Open(Side::Queue));
        assert!(arrangement.shows_lyrics());
        arrangement.fill_window(false);
        assert_eq!(arrangement.side(), Some(Side::Queue));
    }

    #[test]
    fn a_video_gives_back_the_view_it_took() {
        let mut arrangement = with_queue();
        arrangement.video_opens();
        assert!(arrangement.fills_window() && !arrangement.shows_lyrics());
        arrangement.video_goes();
        assert_eq!(arrangement.side(), Some(Side::Queue));

        arrangement.fill_window(true);
        arrangement.video_opens();
        arrangement.video_goes();
        assert!(arrangement.fills_window() && arrangement.shows_lyrics());

        arrangement.video_opens();
        arrangement.fill_window(false);
        arrangement.video_goes();
        assert!(!arrangement.fills_window());
    }

    #[test]
    fn a_side_opened_from_the_full_view_closes_that_view() {
        let mut arrangement = with_queue();
        arrangement.fill_window(true);
        arrangement.toggle(Side::Queue);
        assert_eq!(arrangement.side(), Some(Side::Queue));
        arrangement.toggle(Side::Lyrics);
        assert_eq!(arrangement.side(), Some(Side::Lyrics));
        arrangement.toggle(Side::Lyrics);
        assert_eq!(arrangement.side(), None);
    }
}
