use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{Context, Task};
use serenade_core::catalogue::Cover;
use serenade_win::{MediaControls, MediaState, MediaTexts, WindowId};
use tokio::sync::{mpsc::UnboundedSender, watch};

use super::{Request, System};
use crate::{desk::Desk, views::page::all_names};

const COVER_PIXELS: u32 = 300;
const TELL_PLACE_EVERY: Duration = Duration::from_secs(5);
const LARGEST_DRIFT: Duration = Duration::from_millis(1_200);

/// What Windows' media flyout and lock screen show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaShown {
    state: MediaState,
    texts: MediaTexts,
    cover: Option<Arc<Vec<u8>>>,
    place: Option<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    at: Duration,
    length: Duration,
}

#[derive(Default)]
pub struct Media {
    cover_of: Option<Cover>,
    cover: Option<Arc<Vec<u8>>>,
    loading: Option<Task<()>>,
    clock: Clock,
}

#[derive(Default)]
struct Clock {
    told: Option<Told>,
}

struct Told {
    place: Place,
    when: Instant,
    is_playing: bool,
}

impl Media {
    pub fn now(&mut self, cx: &mut Context<System>) -> MediaShown {
        let playing = Desk::of(cx).playing.read(cx);
        let Some(song) = playing.song().cloned() else {
            *self = Self::default();
            return MediaShown::default();
        };
        let is_playing = playing.is_playing();
        let place = playing.now().duration.map(|length| Place {
            at: playing.position.read(cx).at,
            length,
        });
        self.follow_cover(song.cover.as_ref(), cx);
        let now = cx.background_executor().now();
        MediaShown {
            state: if is_playing {
                MediaState::Playing
            } else {
                MediaState::Paused
            },
            texts: MediaTexts {
                title: song.title.clone(),
                artist: all_names(&song.artists).to_string(),
                album: song
                    .album
                    .as_ref()
                    .map_or_else(String::new, |album| album.name.clone()),
            },
            cover: self.cover.clone(),
            place: self.clock.tell(place, is_playing, now),
        }
    }

    fn follow_cover(&mut self, cover: Option<&Cover>, cx: &mut Context<System>) {
        if self.cover_of.as_ref() == cover {
            return;
        }
        self.cover_of = cover.cloned();
        self.cover = None;
        self.loading = cover.map(|cover| {
            let covers = Desk::of(cx).covers.read(cx);
            let file = covers.file(cover, COVER_PIXELS, cx);
            cx.spawn(async move |system, cx| {
                let file = file.await;
                let _ = system.update(cx, |system, cx| {
                    system.media.cover = file.map(Arc::new);
                    system.look(cx);
                });
            })
        });
    }
}

impl Clock {
    fn tell(&mut self, place: Option<Place>, is_playing: bool, now: Instant) -> Option<Place> {
        let Some(place) = place else {
            self.told = None;
            return None;
        };
        let is_known = self.told.as_ref().is_some_and(|told| {
            let passed = now.saturating_duration_since(told.when);
            let expected = if is_playing {
                told.place.at + passed
            } else {
                told.place.at
            };
            told.is_playing == is_playing
                && told.place.length == place.length
                && place.at.abs_diff(expected) < LARGEST_DRIFT
                && (!is_playing || passed < TELL_PLACE_EVERY)
        });
        if !is_known {
            self.told = Some(Told {
                place,
                when: now,
                is_playing,
            });
        }
        self.told.as_ref().map(|told| told.place)
    }
}

pub async fn keep(
    window: WindowId,
    mut shown: watch::Receiver<MediaShown>,
    tell: UnboundedSender<Request>,
) {
    let hear = move |button| drop(tell.send(Request::from(button)));
    let controls = match MediaControls::new(window, hear) {
        Ok(controls) => controls,
        Err(error) => {
            tracing::warn!(%error, "Windows does not show what plays");
            return;
        }
    };
    let mut before = MediaShown::default();
    loop {
        let now = shown.borrow_and_update().clone();
        if let Err(error) = show(&controls, &before, &now) {
            tracing::warn!(%error, "Windows does not take what plays");
        }
        before = now;
        if shown.changed().await.is_err() {
            return;
        }
    }
}

fn show(
    controls: &MediaControls,
    before: &MediaShown,
    now: &MediaShown,
) -> serenade_win::Result<()> {
    if before.state != now.state {
        controls.set_state(now.state)?;
    }
    if before.texts != now.texts || before.cover != now.cover {
        let cover = now.cover.as_ref().map(|cover| cover.as_slice());
        controls.show(&now.texts, cover)?;
    }
    if before.place != now.place
        && let Some(place) = now.place
    {
        controls.set_place(place.at, place.length)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_hears_the_place_every_five_seconds_and_after_a_jump() {
        let start = Instant::now();
        let mut clock = Clock::default();
        let mut tell = |passed_ms: u64, at_ms: u64, is_playing: bool| {
            let place = Place {
                at: Duration::from_millis(at_ms),
                length: Duration::from_secs(200),
            };
            let now = start + Duration::from_millis(passed_ms);
            let told = clock.tell(Some(place), is_playing, now).unwrap();
            u64::try_from(told.at.as_millis()).unwrap()
        };
        assert_eq!(tell(0, 0, true), 0);
        assert_eq!(tell(4_900, 4_900, true), 0);
        assert_eq!(tell(5_000, 5_010, true), 5_010);
        assert_eq!(tell(5_500, 90_000, true), 90_000);
        assert_eq!(tell(6_000, 90_500, false), 90_500);
        assert_eq!(tell(60_000, 90_500, false), 90_500);
        assert_eq!(tell(61_000, 30_000, false), 30_000);
        assert_eq!(tell(61_100, 30_000, true), 30_000);
        assert_eq!(tell(62_400, 30_050, true), 30_050);
        assert_eq!(clock.tell(None, true, start), None);
    }
}
