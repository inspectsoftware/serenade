use std::path::Path;

use gpui_kit::{Bounds, Pixels, Size, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use serenade_store::whole_file;

use crate::{
    arrangement::{Arrangement, Panel, Side},
    frame::SMALLEST_WINDOW,
    theme::Hues,
};

const HANDLE: Pixels = px(24.0);
const FIRST_SIZE: [f32; 2] = [1360.0, 850.0];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowMemory {
    pub place: Option<[f32; 2]>,
    pub size: [f32; 2],
    pub is_maximized: bool,
    side: Option<Side>,
    is_side_closed: bool,
    pub mini_place: Option<[f32; 2]>,
    pub hues: Hues,
}

impl Default for WindowMemory {
    fn default() -> Self {
        Self {
            place: None,
            size: FIRST_SIZE,
            is_maximized: false,
            side: None,
            is_side_closed: false,
            mini_place: None,
            hues: Hues::SERENADE,
        }
    }
}

impl WindowMemory {
    pub fn read(path: &Path) -> Self {
        let bytes = whole_file::read(path).ok().flatten();
        bytes
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn write(&self, path: &Path) {
        let text = serde_json::to_vec(self).unwrap_or_default();
        if let Err(error) = whole_file::write(path, &text) {
            tracing::warn!(%error, "the window's place was not saved");
        }
    }

    pub fn of(window: &Window, arrangement: &Arrangement, hues: Hues) -> Self {
        let shown = window.window_bounds();
        let bounds = shown.get_bounds();
        Self {
            place: Some([bounds.left() / px(1.0), bounds.top() / px(1.0)]),
            size: [bounds.size.width / px(1.0), bounds.size.height / px(1.0)],
            is_maximized: matches!(shown, WindowBounds::Maximized(_)),
            ..Self::default()
        }
        .without_window(arrangement, hues)
    }

    /// Takes what is known without a window, and keeps the place of the last one.
    pub fn without_window(self, arrangement: &Arrangement, hues: Hues) -> Self {
        Self {
            side: match arrangement.panel() {
                Panel::Open(side) => Some(side),
                Panel::Usual | Panel::Closed => None,
            },
            is_side_closed: arrangement.panel() == Panel::Closed,
            mini_place: arrangement.mini_place,
            hues,
            ..self
        }
    }

    pub fn panel(&self) -> Panel {
        match self.side {
            Some(side) => Panel::Open(side),
            None if self.is_side_closed => Panel::Closed,
            None => Panel::Usual,
        }
    }

    pub fn bounds(&self, screens: &[Bounds<Pixels>], main: Bounds<Pixels>) -> WindowBounds {
        let bounds = self.bounds_on(screens, main);
        if self.is_maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }

    fn bounds_on(&self, screens: &[Bounds<Pixels>], main: Bounds<Pixels>) -> Bounds<Pixels> {
        let wanted = size(
            px(self.size[0].max(SMALLEST_WINDOW[0])),
            px(self.size[1].max(SMALLEST_WINDOW[1])),
        );
        place_on_screen(self.place, wanted, screens).unwrap_or_else(|| {
            let fitting = size(
                wanted.width.min(main.size.width),
                wanted.height.min(main.size.height),
            );
            Bounds::centered_at(main.center(), fitting)
        })
    }
}

pub fn place_on_screen(
    place: Option<[f32; 2]>,
    size: Size<Pixels>,
    screens: &[Bounds<Pixels>],
) -> Option<Bounds<Pixels>> {
    let bounds = place.map(|[x, y]| Bounds::new(point(px(x), px(y)), size))?;
    let handle = point(bounds.center().x, bounds.top() + HANDLE);
    let is_reachable = screens.iter().any(|screen| screen.contains(&handle));
    is_reachable.then_some(bounds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(left: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(left), px(0.0)), size(px(width), px(height)))
    }

    #[test]
    fn the_window_comes_back_where_it_was() {
        let screens = [screen(0.0, 1920.0, 1040.0), screen(1920.0, 1920.0, 1040.0)];
        let memory = WindowMemory {
            place: Some([2000.0, 100.0]),
            size: [1300.0, 800.0],
            ..WindowMemory::default()
        };
        let WindowBounds::Windowed(bounds) = memory.bounds(&screens, screens[0]) else {
            panic!("it was not maximized");
        };
        assert_eq!(bounds.origin, point(px(2000.0), px(100.0)));
        let WindowBounds::Windowed(bounds) = memory.bounds(&screens[..1], screens[0]) else {
            panic!("it was not maximized");
        };
        assert!(screens[0].contains(&bounds.origin));
        assert_eq!(bounds.center(), screens[0].center());
    }

    #[test]
    fn a_small_window_on_a_missing_screen_is_not_placed_there() {
        let screens = [screen(0.0, 1920.0, 1040.0), screen(1920.0, 1920.0, 1040.0)];
        let small = size(px(400.0), px(128.0));
        let at = |place, screens| place_on_screen(Some(place), small, screens);
        assert_eq!(
            at([3000.0, 900.0], &screens),
            Some(Bounds::new(point(px(3000.0), px(900.0)), small))
        );
        assert_eq!(at([3000.0, 900.0], &screens[..1]), None);
        assert_eq!(at([1800.0, 20.0], &screens[..1]), None);
        assert_eq!(at([100.0, -200.0], &screens), None);
        assert_eq!(place_on_screen(None, small, &screens), None);
    }

    #[test]
    fn a_file_of_an_older_version_keeps_its_size_and_panel() {
        let read = |text| serde_json::from_str::<WindowMemory>(text).unwrap();
        let memory = read(r#"{"size": [1096.0, 690.0], "side": "Lyrics"}"#);
        assert_eq!(memory.size, [1096.0, 690.0]);
        assert_eq!(memory.panel(), Panel::Open(Side::Lyrics));
        assert_eq!(read(r#"{"side": null}"#).panel(), Panel::Usual);
    }

    #[test]
    fn a_broken_file_gives_the_first_size() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("window.json");
        assert_eq!(WindowMemory::read(&path), WindowMemory::default());
        std::fs::write(&path, "{\"size\": \"big\"}").unwrap();
        assert_eq!(WindowMemory::read(&path), WindowMemory::default());
        let memory = WindowMemory {
            is_maximized: true,
            side: Some(Side::Lyrics),
            mini_place: Some([-900.0, 40.0]),
            hues: Hues::new(20.0, 250.0),
            ..WindowMemory::default()
        };
        memory.write(&path);
        assert_eq!(WindowMemory::read(&path), memory);
    }
}
