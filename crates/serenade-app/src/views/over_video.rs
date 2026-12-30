use std::{cell::RefCell, sync::Arc};

use gpui_kit::{App, Bounds, Pixels, Window, base::ElementExt, px};
use serenade_core::{catalogue::Song, helper::VideoPlace};
use serenade_player::{Command, Stands, Watched};
use serenade_win::WindowId;

use super::dialog;
use crate::desk::Desk;

/// The least size YouTube allows for its player, in the pixels that Windows scales.
pub const LEAST_VIDEO: f32 = 200.0;
const ROUNDING: Pixels = px(1.0);

/// The window of the video lies above everything that is drawn here. So it leaves out whatever
/// has to stay visible.
#[derive(Default)]
pub struct OverVideo {
    covers: RefCell<Vec<Bounds<Pixels>>>,
    told: RefCell<Option<(Arc<Song>, VideoPlace)>>,
}

pub trait OverVideoExt: ElementExt {
    /// Keeps this element visible where it lies over the video.
    fn over_video(self) -> Self {
        self.on_prepaint(|bounds, _, cx| lies_over_video(bounds, cx))
    }
}

impl<E: ElementExt> OverVideoExt for E {}

pub fn begin_draw(cx: &App) {
    Desk::of(cx).over_video.covers.borrow_mut().clear();
}

pub fn lies_over_video(bounds: Bounds<Pixels>, cx: &App) {
    Desk::of(cx).over_video.covers.borrow_mut().push(bounds);
}

/// Tells the video about the room it has. Everything that lies over it is known by then,
/// because all of the window is laid out before any of it is painted.
pub fn give_room(room: Bounds<Pixels>, window: &Window, cx: &App) {
    let desk = Desk::of(cx);
    let playing = desk.playing.read(cx);
    let Some(watched) = inside(playing.now().watched.as_ref()) else {
        return;
    };
    let least = px(LEAST_VIDEO) - ROUNDING;
    if room.size.width < least || room.size.height < least {
        return playing.tell(Command::StandVideo(Stands::OwnWindow));
    }
    let place = if dialog::is_open(cx) {
        VideoPlace::Hidden
    } else {
        let covers = desk.over_video.covers.borrow();
        let covers = covers.iter().filter(|cover| cover.intersects(&room));
        let scale = window.scale_factor();
        VideoPlace::Inside {
            window: WindowId::of(window).map_or(0, WindowId::number),
            at: real_pixels(room, scale),
            holes: covers.map(|cover| real_pixels(*cover, scale)).collect(),
        }
    };
    let mut told = desk.over_video.told.borrow_mut();
    let is_known = told
        .as_ref()
        .is_some_and(|(song, known)| Arc::ptr_eq(song, &watched.song) && *known == place);
    if !is_known {
        playing.tell(Command::PlaceVideo(place.clone()));
        *told = Some((watched.song.clone(), place));
    }
}

/// The video, if it is shown in this app's window.
pub fn inside(watched: Option<&Watched>) -> Option<&Watched> {
    watched.filter(|watched| watched.stands == Stands::Inside)
}

pub fn forget_place(cx: &App) {
    Desk::of(cx).over_video.told.borrow_mut().take();
}

fn real_pixels(bounds: Bounds<Pixels>, scale: f32) -> [i32; 4] {
    let (start, end) = (bounds.origin, bounds.bottom_right());
    let real = |pixels: Pixels| (f32::from(pixels) * scale).round() as i32;
    [real(start.x), real(start.y), real(end.x), real(end.y)]
}
