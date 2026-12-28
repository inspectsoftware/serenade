use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use osmia_core::{VideoId, provider::NetworkId, stream::WayId};

const FAILURES: usize = 3;
const WITHIN: Duration = Duration::from_mins(10);
const FIRST_BREAK: Duration = Duration::from_mins(15);
const LONGEST_BREAK: Duration = Duration::from_hours(6);

#[derive(Default)]
pub struct Memory {
    network: Option<NetworkId>,
    ways: HashMap<WayId, Record>,
    damaged: HashMap<VideoId, Instant>,
    listener_changed_at: Option<Instant>,
    hls_until: Option<Instant>,
}

#[derive(Default)]
struct Record {
    failures: Vec<(Instant, VideoId)>,
    skipped_until: Option<Instant>,
    last_break: Option<Duration>,
}

impl Memory {
    pub fn is_new_network(&self, network: &NetworkId) -> bool {
        self.network.as_ref() != Some(network)
    }

    pub fn enter(&mut self, network: NetworkId, hls_until: Option<Instant>) {
        *self = Self {
            network: Some(network),
            hls_until,
            ..Self::default()
        };
    }

    pub fn network(&self) -> Option<&NetworkId> {
        self.network.as_ref()
    }

    pub fn forget_failures(&mut self) {
        self.ways.clear();
    }

    pub fn failed(&mut self, way: &WayId, song: &VideoId, now: Instant) -> bool {
        let record = self.ways.entry(way.clone()).or_default();
        record
            .failures
            .retain(|(at, other)| now - *at < WITHIN && other != song);
        record.failures.push((now, song.clone()));
        if record.failures.len() < FAILURES || record.is_skipped(now) {
            return false;
        }
        record.failures.clear();
        let is_first = record.last_break.is_none();
        let next = record.last_break.map_or(FIRST_BREAK, |last| last * 2);
        let next = next.min(LONGEST_BREAK);
        record.last_break = Some(next);
        record.skipped_until = Some(now + next);
        is_first
    }

    pub fn skip_for(&mut self, way: &WayId, wait: Duration, now: Instant) {
        let record = self.ways.entry(way.clone()).or_default();
        record.skipped_until = record.skipped_until.max(Some(now + wait));
    }

    pub fn is_skipped(&self, way: &WayId, now: Instant) -> bool {
        self.ways
            .get(way)
            .is_some_and(|record| record.is_skipped(now))
    }

    pub fn may_change_listener(&mut self, now: Instant) -> bool {
        let is_fresh = self.listener_changed_at.is_some_and(|at| now - at < WITHIN);
        if !is_fresh {
            self.listener_changed_at = Some(now);
        }
        !is_fresh
    }

    pub fn prefer_hls(&mut self, until: Instant) {
        self.hls_until = Some(until);
    }

    pub fn prefers_hls(&self, now: Instant) -> bool {
        self.hls_until.is_some_and(|until| now < until)
    }

    pub fn is_damaged_again(&mut self, song: &VideoId, now: Instant) -> bool {
        self.damaged.retain(|_, at| now - *at < WITHIN);
        self.damaged.insert(song.clone(), now).is_some()
    }
}

impl Record {
    fn is_skipped(&self, now: Instant) -> bool {
        self.skipped_until.is_some_and(|until| now < until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_mins(1);

    fn song(number: usize) -> VideoId {
        VideoId::parse(&format!("{number:011}")).unwrap()
    }

    fn way() -> WayId {
        "visionos.file".parse().unwrap()
    }

    #[test]
    fn three_songs_within_ten_minutes_switch_a_way_off() {
        let (mut memory, now) = (Memory::default(), Instant::now());
        assert!(!memory.failed(&way(), &song(1), now));
        assert!(!memory.failed(&way(), &song(1), now));
        assert!(!memory.failed(&way(), &song(2), now + 2 * MINUTE));
        assert!(!memory.failed(&way(), &song(3), now + 11 * MINUTE));
        assert!(!memory.is_skipped(&way(), now + 11 * MINUTE));
        assert!(memory.failed(&way(), &song(4), now + 11 * MINUTE + MINUTE / 2));
        let off = now + 11 * MINUTE + MINUTE / 2;
        assert!(memory.is_skipped(&way(), off + 14 * MINUTE));
        assert!(!memory.is_skipped(&way(), off + 15 * MINUTE));
        assert!(!memory.is_skipped(&"visionos.hls".parse().unwrap(), off));
    }

    #[test]
    fn each_break_is_twice_as_long_up_to_six_hours() {
        let (mut memory, mut now) = (Memory::default(), Instant::now());
        let mut breaks = Vec::new();
        for round in 0..7 {
            let asks: Vec<_> = (1..=3)
                .map(|it| memory.failed(&way(), &song(it), now))
                .collect();
            assert_eq!(asks, [false, false, round == 0]);
            let mut minutes = 0;
            while memory.is_skipped(&way(), now + minutes * MINUTE) {
                minutes += 1;
            }
            breaks.push(minutes);
            now += minutes * MINUTE;
        }
        assert_eq!(breaks, [15, 30, 60, 120, 240, 360, 360]);
    }

    #[test]
    fn a_new_network_starts_without_a_past() {
        let (mut memory, now) = (Memory::default(), Instant::now());
        let (home, cafe) = (NetworkId("home".into()), NetworkId("cafe".into()));
        memory.enter(home.clone(), Some(now + MINUTE));
        memory.skip_for(&way(), 20 * MINUTE, now);
        assert!(!memory.is_new_network(&home) && memory.is_new_network(&cafe));
        assert!(memory.is_skipped(&way(), now) && memory.prefers_hls(now));
        memory.enter(cafe, None);
        assert!(!memory.is_skipped(&way(), now) && !memory.prefers_hls(now));
    }

    #[test]
    fn a_fresh_listener_gets_ten_minutes_to_prove_itself() {
        let (mut memory, now) = (Memory::default(), Instant::now());
        assert!(memory.may_change_listener(now));
        assert!(!memory.may_change_listener(now + 9 * MINUTE));
        assert!(memory.may_change_listener(now + 10 * MINUTE));
    }
}
