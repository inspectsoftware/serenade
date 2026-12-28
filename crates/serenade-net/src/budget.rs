use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use serenade_core::provider::Purpose;

const HOUR: Duration = Duration::from_secs(3600);
const GUEST_SONGS: usize = 240;
const ACCOUNT_SONGS: usize = 1000;
const SAVED_SONGS: usize = 180;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    Guest,
    Account,
}

#[derive(Default)]
pub struct SongBudget {
    guest: VecDeque<(Instant, Purpose)>,
    account: VecDeque<(Instant, Purpose)>,
}

impl SongBudget {
    pub fn take(&mut self, caller: Caller, purpose: Purpose, now: Instant) -> Result<(), Duration> {
        let (used, limit) = match caller {
            Caller::Guest => (&mut self.guest, GUEST_SONGS),
            Caller::Account => (&mut self.account, ACCOUNT_SONGS),
        };
        forget_old(used, now);
        let blocking = match purpose {
            Purpose::Save if saves(used).count() >= SAVED_SONGS => saves(used).next(),
            _ if used.len() >= limit => used.front().map(|(at, _)| *at),
            _ => None,
        };
        match blocking {
            Some(oldest) => Err(HOUR - now.duration_since(oldest)),
            None => {
                used.push_back((now, purpose));
                Ok(())
            }
        }
    }

    pub fn used(&mut self, caller: Caller, now: Instant) -> usize {
        let used = match caller {
            Caller::Guest => &mut self.guest,
            Caller::Account => &mut self.account,
        };
        forget_old(used, now);
        used.len()
    }
}

fn forget_old(used: &mut VecDeque<(Instant, Purpose)>, now: Instant) {
    let is_old = |(at, _): &(Instant, Purpose)| now.duration_since(*at) >= HOUR;
    while used.front().is_some_and(is_old) {
        used.pop_front();
    }
}

fn saves(used: &VecDeque<(Instant, Purpose)>) -> impl Iterator<Item = Instant> {
    used.iter()
        .filter(|(_, purpose)| *purpose == Purpose::Save)
        .map(|(at, _)| *at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thousand_saves_leave_room_to_play() {
        let start = Instant::now();
        let mut budget = SongBudget::default();
        let (mut now, mut saved, mut played) = (start, 0, 0);
        while saved < 1000 {
            match budget.take(Caller::Guest, Purpose::Save, now) {
                Ok(()) => saved += 1,
                Err(wait) => {
                    assert!(wait <= HOUR);
                    assert_eq!(budget.take(Caller::Guest, Purpose::Play, now), Ok(()));
                    played += 1;
                    now += wait;
                }
            }
            let in_last_hour = budget
                .guest
                .iter()
                .filter(|(at, _)| now.duration_since(*at) < HOUR);
            assert!(in_last_hour.count() <= GUEST_SONGS);
        }
        assert!(played >= 5 && budget.used(Caller::Guest, now + HOUR) == 0);
        assert!(now.duration_since(start) >= HOUR * 5);
    }

    #[test]
    fn guests_and_accounts_are_counted_apart() {
        let now = Instant::now();
        let mut budget = SongBudget::default();
        for _ in 0..GUEST_SONGS {
            budget.take(Caller::Guest, Purpose::Play, now).unwrap();
        }
        let later = now + Duration::from_secs(600);
        assert_eq!(
            budget.take(Caller::Guest, Purpose::Play, later),
            Err(Duration::from_secs(3000))
        );
        assert_eq!(budget.take(Caller::Account, Purpose::Play, later), Ok(()));
        assert_eq!(
            budget.take(Caller::Guest, Purpose::Play, now + HOUR),
            Ok(())
        );
    }
}
