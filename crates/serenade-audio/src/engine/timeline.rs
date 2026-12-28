use std::{collections::VecDeque, time::Duration};

use serenade_core::stream::LoadId;

use crate::RATE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stretch {
    load: LoadId,
    begins_at: u64,
    source_frame: u64,
    is_announced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Begin(Stretch),
    End { load: LoadId, at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Started(LoadId),
    Ended(LoadId),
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

    pub fn jump(&mut self, load: LoadId, begins_at: u64, source_frame: u64) {
        let known = self.now.filter(|now| now.load == load);
        self.ahead.clear();
        self.now = Some(Stretch {
            load,
            begins_at,
            source_frame,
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
        self.ahead.push_back(Mark::Begin(Stretch {
            load,
            begins_at: at,
            source_frame: 0,
            is_announced: false,
        }));
    }

    pub fn move_to(&mut self, heard: u64) {
        self.heard = heard;
    }

    pub fn next_news(&mut self) -> Option<Heard> {
        if let Some(now) = &mut self.now
            && !now.is_announced
            && self.heard > now.begins_at
        {
            now.is_announced = true;
            return Some(Heard::Started(now.load));
        }
        match *self.ahead.front()? {
            Mark::End { load, at } if at <= self.heard => {
                self.ahead.pop_front();
                Some(Heard::Ended(load))
            }
            Mark::Begin(stretch) if stretch.begins_at <= self.heard => {
                self.ahead.pop_front();
                self.now = Some(stretch);
                self.next_news()
            }
            _ => None,
        }
    }

    pub fn has_news_ahead(&self) -> bool {
        !self.ahead.is_empty()
    }

    pub fn position(&self) -> Option<(LoadId, Duration)> {
        let now = self.now?;
        let limit = self.ahead.front().map_or(u64::MAX, |mark| match mark {
            Mark::Begin(stretch) => stretch.begins_at,
            Mark::End { at, .. } => *at,
        });
        let frame = now.source_frame + self.heard.min(limit).saturating_sub(now.begins_at);
        Some((now.load, time_at(frame)))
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

    #[test]
    fn songs_start_and_end_when_they_are_heard() {
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, 0);
        timeline.song_ends(LoadId(1), 1_000);
        timeline.song_begins(LoadId(2), 1_000);
        assert_eq!(news(&mut timeline, 0), []);
        assert_eq!(news(&mut timeline, 10), [Heard::Started(LoadId(1))]);
        assert_eq!(news(&mut timeline, 999), []);
        assert_eq!(
            news(&mut timeline, 1_480),
            [Heard::Ended(LoadId(1)), Heard::Started(LoadId(2))]
        );
        let place = timeline.position();
        assert_eq!(place, Some((LoadId(2), Duration::from_millis(10))));
    }

    #[test]
    fn the_position_waits_at_the_target_of_a_seek() {
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, 0);
        news(&mut timeline, 4_800);
        timeline.jump(LoadId(1), 9_600, 48_000);
        news(&mut timeline, 9_000);
        let second = Duration::from_secs(1);
        assert_eq!(timeline.position(), Some((LoadId(1), second)));
        news(&mut timeline, 9_600 + 48_000);
        assert_eq!(timeline.position(), Some((LoadId(1), second * 2)));
    }

    #[test]
    fn the_position_stops_at_the_end() {
        let mut timeline = Timeline::default();
        timeline.jump(LoadId(1), 0, 0);
        timeline.song_ends(LoadId(1), 480);
        timeline.move_to(9_999);
        let place = timeline.position();
        assert_eq!(place, Some((LoadId(1), Duration::from_millis(10))));
    }
}
