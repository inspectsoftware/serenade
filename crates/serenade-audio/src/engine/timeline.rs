use std::{collections::VecDeque, time::Duration};

use serenade_core::stream::LoadId;

use crate::RATE;

const MOST_DRIFT: f64 = RATE as f64 / 500.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub frame: f64,
    pub rate: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    load: LoadId,
    begins_at: u64,
    place: Place,
    is_announced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Begin { load: LoadId, at: u64 },
    GoOn { from: Place, at: u64 },
    End { load: LoadId, at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Started(LoadId),
    Ended(LoadId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub load: LoadId,
    pub at: Duration,
    pub rate: f64,
}

#[derive(Default)]
pub struct Timeline {
    now: Option<Stretch>,
    ahead: VecDeque<Mark>,
    heard: u64,
}

impl Timeline {
    pub fn now(&self) -> Option<LoadId> {
        self.now.map(|stretch| stretch.load)
    }

    pub fn jump(&mut self, load: LoadId, begins_at: u64, place: Place) {
        let known = self.now.filter(|now| now.load == load);
        self.ahead.clear();
        self.now = Some(Stretch {
            load,
            begins_at,
            place,
            is_announced: known.is_some_and(|now| now.is_announced),
        });
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn song_ends(&mut self, load: LoadId, at: u64) {
        self.ahead.push_back(Mark::End { load, at });
    }

    pub fn song_begins(&mut self, load: LoadId, at: u64) {
        self.ahead.push_back(Mark::Begin { load, at });
    }

    pub fn song_is_at(&mut self, at: u64, place: Place) {
        let is_expected = self.last_stretch().is_some_and(|(begins_at, last)| {
            let expected = last.after(at.saturating_sub(begins_at));
            last.rate == place.rate && (expected - place.frame).abs() < MOST_DRIFT
        });
        if !is_expected {
            self.ahead.push_back(Mark::GoOn { from: place, at });
        }
    }

    fn last_stretch(&self) -> Option<(u64, Place)> {
        let ahead = self.ahead.iter().rev().find_map(|mark| match *mark {
            Mark::Begin { at, .. } => Some((at, Place::START)),
            Mark::GoOn { from, at } => Some((at, from)),
            Mark::End { .. } => None,
        });
        ahead.or_else(|| self.now.map(|now| (now.begins_at, now.place)))
    }

    pub fn move_to(&mut self, heard: u64) {
        self.heard = heard;
    }

    pub fn next_news(&mut self) -> Option<Heard> {
        loop {
            if let Some(now) = &mut self.now
                && !now.is_announced
                && self.heard > now.begins_at
            {
                now.is_announced = true;
                return Some(Heard::Started(now.load));
            }
            if self.ahead.front()?.at() > self.heard {
                return None;
            }
            match self.ahead.pop_front()? {
                Mark::End { load, .. } => return Some(Heard::Ended(load)),
                Mark::Begin { load, at } => {
                    self.now = Some(Stretch {
                        load,
                        begins_at: at,
                        place: Place::START,
                        is_announced: false,
                    });
                }
                Mark::GoOn { from, at } => {
                    if let Some(now) = &mut self.now {
                        now.begins_at = at;
                        now.place = from;
                    }
                }
            }
        }
    }

    pub fn has_news_ahead(&self) -> bool {
        !self.ahead.is_empty()
    }

    pub fn position(&self) -> Option<Position> {
        let now = self.now?;
        let limit = self.ahead.front().map_or(u64::MAX, Mark::at);
        let since = self.heard.min(limit).saturating_sub(now.begins_at);
        Some(Position {
            load: now.load,
            at: time_at(now.place.after(since).round() as u64),
            rate: now.place.rate,
        })
    }
}

impl Mark {
    fn at(&self) -> u64 {
        match self {
            Self::Begin { at, .. } | Self::GoOn { at, .. } | Self::End { at, .. } => *at,
        }
    }
}

impl Place {
    const START: Self = Self {
        frame: 0.0,
        rate: 1.0,
    };

    fn after(self, frames: u64) -> f64 {
        self.frame + frames as f64 * self.rate
    }
}

pub fn time_at(frame: u64) -> Duration {
    Duration::from_micros(frame * 125 / (u64::from(RATE) / 8_000))
}

pub fn frame_at(time: Duration) -> u64 {
    u64::try_from(time.as_micros() * u128::from(RATE) / 1_000_000).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place_at(start: Duration) -> Place {
        Place {
            frame: frame_at(start) as f64,
            rate: 1.0,
        }
    }

    fn news(timeline: &mut Timeline, heard: u64) -> Vec<Heard> {
        timeline.move_to(heard);
        std::iter::from_fn(|| timeline.next_news()).collect()
    }

    #[test]
    fn times_and_frames_match() {
        assert_eq!(time_at(48_000), Duration::from_secs(1));
        assert_eq!(time_at(1), Duration::from_micros(20));
        assert_eq!(frame_at(Duration::from_millis(1_500)), 72_000);
        assert_eq!(frame_at(time_at(4_800_000_000)), 4_800_000_000);
    }

    fn place(timeline: &Timeline) -> (LoadId, Duration) {
        let position = timeline.position().unwrap();
        (position.load, position.at)
    }

    #[test]
    fn songs_start_and_end_when_they_are_heard() {
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, Place::START);
        timeline.song_ends(LoadId(1), 1_000);
        timeline.song_begins(LoadId(2), 1_000);
        assert_eq!(news(&mut timeline, 0), []);
        assert_eq!(news(&mut timeline, 10), [Heard::Started(LoadId(1))]);
        assert_eq!(news(&mut timeline, 999), []);
        assert_eq!(
            news(&mut timeline, 1_480),
            [Heard::Ended(LoadId(1)), Heard::Started(LoadId(2))]
        );
        assert_eq!(place(&timeline), (LoadId(2), Duration::from_millis(10)));
    }

    #[test]
    fn the_position_waits_at_the_target_of_a_seek() {
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, Place::START);
        news(&mut timeline, 4_800);
        let second = Duration::from_secs(1);
        timeline.jump(LoadId(1), 9_600, place_at(second));
        news(&mut timeline, 9_000);
        assert_eq!(place(&timeline), (LoadId(1), second));
        news(&mut timeline, 9_600 + 48_000);
        assert_eq!(place(&timeline), (LoadId(1), second * 2));
    }

    #[test]
    fn the_position_stops_at_the_end() {
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, Place::START);
        timeline.song_ends(LoadId(1), 480);
        timeline.move_to(9_999);
        assert_eq!(place(&timeline), (LoadId(1), Duration::from_millis(10)));
    }

    #[test]
    fn the_position_follows_speed_changes_and_cuts() {
        let second = Duration::from_secs(1);
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, Place::START);
        timeline.song_is_at(480, place_at(Duration::from_millis(10)));
        assert!(!timeline.has_news_ahead());
        let double = |frame| Place { frame, rate: 2.0 };
        timeline.song_is_at(48_000, double(48_000.0));
        timeline.song_is_at(96_000, double(144_000.0));
        timeline.song_is_at(96_000, double(480_000.0));
        assert_eq!(news(&mut timeline, 72_000), [Heard::Started(LoadId(1))]);
        assert_eq!(place(&timeline), (LoadId(1), second * 2));
        assert_eq!(timeline.position().unwrap().rate, 2.0);
        news(&mut timeline, 96_000);
        assert_eq!(place(&timeline), (LoadId(1), second * 10));
    }

    #[test]
    fn a_song_that_changes_speed_at_once_is_still_announced() {
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, Place::START);
        timeline.song_is_at(
            0,
            Place {
                frame: 0.0,
                rate: 0.5,
            },
        );
        assert_eq!(news(&mut timeline, 0), []);
        assert_eq!(news(&mut timeline, 10), [Heard::Started(LoadId(1))]);
    }
}
