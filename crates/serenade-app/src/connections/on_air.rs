use std::time::{Duration, Instant};

use gpui_kit::{App, Hsla, Rgba};
use serenade_core::{
    account::Opinion,
    broadcast::{Broadcast, Colours, Place},
    queue::EntryId,
};

use super::portraits::Portraits;
use crate::{desk::Desk, household, theme::Look};

const LARGEST_DRIFT: Duration = Duration::from_millis(1_200);
const NEXT_SONGS: usize = 50;

/// Tells what plays in a way that only changes when something happens.
#[derive(Default)]
pub struct OnAir {
    told: Option<(Option<EntryId>, Place)>,
}

impl OnAir {
    pub fn now(&mut self, portraits: &Portraits, cx: &App) -> Broadcast {
        let desk = Desk::of(cx);
        let playing = desk.playing.read(cx);
        let (now, position) = (playing.now(), *playing.position.read(cx));
        let is_private = desk.preferences.read(cx).settings().is_private;
        let is_playing = playing.is_playing();
        let entry = playing.queue().current();
        let queued = entry.map(|entry| entry.id);
        let id = queued.filter(|_| now.watched.is_none());
        let is_there = position.entry == id;
        let at = if is_there {
            position.at
        } else {
            Duration::ZERO
        };
        let has_ad = now.ad.is_some();
        let moves = is_playing && !has_ad;
        let rate = if moves { position.rate } else { 0.0 };
        let place = self.place(id, at, rate, cx.background_executor().now());
        let song = playing.song().filter(|_| !is_private);
        let opinion = song.map(|song| household::of(cx).opinion(&song.id));
        let entries = playing.queue().entries();
        let next = entries
            .skip_while(|entry| Some(entry.id) != queued)
            .skip(1)
            .filter(|_| !is_private)
            .take(NEXT_SONGS);
        Broadcast {
            song: song.cloned(),
            length: song
                .filter(|_| !has_ad)
                .and_then(|song| now.duration.or(song.duration)),
            place,
            is_playing,
            is_private,
            is_liked: opinion == Some(Opinion::Liked),
            is_muted: now.is_muted,
            volume: now.volume,
            next: next.map(|entry| entry.song.clone()).collect(),
            cover: song.and_then(|song| {
                let cover = desk.playing_cover.read(cx);
                cover.file(song.cover.as_ref())
            }),
            portrait: song.and_then(|song| portraits.of(song)),
            colours: colours(Look::of(cx)),
        }
    }

    fn place(&mut self, entry: Option<EntryId>, at: Duration, rate: f64, now: Instant) -> Place {
        if let Some((known, place)) = self.told {
            let is_steady = known == entry
                && place.rate.total_cmp(&rate).is_eq()
                && place.on(now).abs_diff(at) < LARGEST_DRIFT;
            if is_steady {
                return place;
            }
        }
        let place = Place {
            at,
            when: now,
            rate,
        };
        self.told = Some((entry, place));
        place
    }
}

fn colours(look: &Look) -> Colours {
    Colours {
        background: hex(look.base),
        text: hex(look.text),
        accent: hex(look.accent),
    }
}

fn hex(colour: Hsla) -> String {
    let Rgba { r, g, b, .. } = colour.into();
    let [red, green, blue] = [r, g, b].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{red:02x}{green:02x}{blue:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_changes_only_after_a_jump() {
        let start = Instant::now();
        let mut on_air = OnAir::default();
        let mut place = |entry: u64, passed_ms: u64, at_ms: u64, rate: f64| {
            let now = start + Duration::from_millis(passed_ms);
            let at = Duration::from_millis(at_ms);
            let place = on_air.place(Some(EntryId(entry)), at, rate, now);
            (place.at.as_millis(), (place.when - start).as_millis())
        };
        assert_eq!(place(1, 0, 0, 1.0), (0, 0));
        assert_eq!(place(1, 90_000, 90_400, 1.0), (0, 0));
        assert_eq!(place(1, 91_000, 20_000, 1.0), (20_000, 91_000));
        assert_eq!(place(1, 92_000, 21_000, 1.5), (21_000, 92_000));
        assert_eq!(place(1, 96_000, 27_000, 1.5), (21_000, 92_000));
        assert_eq!(place(1, 97_000, 28_500, 0.0), (28_500, 97_000));
        assert_eq!(place(1, 200_000, 28_500, 0.0), (28_500, 97_000));
        assert_eq!(place(2, 200_100, 28_500, 0.0), (28_500, 200_100));
    }
}
