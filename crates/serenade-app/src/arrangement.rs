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
    side: Option<Side>,
    fills_window: bool,
    pub mini: Mini,
    pub mini_place: Option<[f32; 2]>,
    pub main: Option<AnyWindowHandle>,
    pub presence: Presence,
    pub has_tray: bool,
    pub dialog: Option<Dialog>,
}

impl Arrangement {
    pub fn new(side: Option<Side>, mini_place: Option<[f32; 2]>) -> Self {
        Self {
            side,
            mini_place,
            ..Self::default()
        }
    }

    pub fn side(&self) -> Option<Side> {
        self.side.filter(|_| !self.fills_window)
    }

    pub fn side_behind(&self) -> Option<Side> {
        self.side
    }

    pub fn fills_window(&self) -> bool {
        self.fills_window
    }

    pub fn shows_lyrics(&self) -> bool {
        self.side() == Some(Side::Lyrics) || self.fills_window || self.mini != Mini::Closed
    }

    pub fn toggle(&mut self, side: Side) {
        self.side = (self.side() != Some(side)).then_some(side);
        self.fills_window = false;
    }

    pub fn open(&mut self, side: Side) {
        self.side = Some(side);
        self.fills_window = false;
    }

    pub fn close_side(&mut self) {
        self.side = None;
    }

    pub fn fill_window(&mut self, fills_window: bool) {
        self.fills_window = fills_window;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_view_covers_the_side_and_gives_it_back() {
        let mut arrangement = Arrangement::new(Some(Side::Queue), None);
        assert!(!arrangement.shows_lyrics());
        arrangement.fill_window(true);
        assert_eq!(arrangement.side(), None);
        assert_eq!(arrangement.side_behind(), Some(Side::Queue));
        assert!(arrangement.shows_lyrics());
        arrangement.fill_window(false);
        assert_eq!(arrangement.side(), Some(Side::Queue));
    }

    #[test]
    fn a_side_opened_from_the_full_view_closes_that_view() {
        let mut arrangement = Arrangement::new(Some(Side::Queue), None);
        arrangement.fill_window(true);
        arrangement.toggle(Side::Queue);
        assert_eq!(arrangement.side(), Some(Side::Queue));
        arrangement.toggle(Side::Lyrics);
        assert_eq!(arrangement.side(), Some(Side::Lyrics));
        arrangement.toggle(Side::Lyrics);
        assert_eq!(arrangement.side(), None);
    }
}
