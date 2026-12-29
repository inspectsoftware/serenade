use std::time::Duration;

use tokio::time::Instant;

const MINUTE: Duration = Duration::from_mins(1);
const STEPS: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepRule {
    After(Duration),
    EndOfSong,
    EndOfQueue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sleep {
    InMinutes(u64),
    AfterSong,
    AfterQueue,
}

#[derive(Clone, Copy, Debug)]
pub enum SleepTimer {
    At { end: Instant, fade: Duration },
    EndOfSong,
    EndOfQueue,
}

impl SleepTimer {
    pub fn new(rule: SleepRule, fade: Duration, now: Instant) -> Self {
        match rule {
            SleepRule::After(time) => Self::At {
                end: now + time,
                fade: fade.min(time),
            },
            SleepRule::EndOfSong => Self::EndOfSong,
            SleepRule::EndOfQueue => Self::EndOfQueue,
        }
    }

    pub fn view(&self, now: Instant) -> Sleep {
        match self {
            Self::At { end, .. } => {
                let left = end.saturating_duration_since(now);
                Sleep::InMinutes(left.as_millis().div_ceil(MINUTE.as_millis()) as u64)
            }
            Self::EndOfSong => Sleep::AfterSong,
            Self::EndOfQueue => Sleep::AfterQueue,
        }
    }

    pub fn ends_with_music(&self) -> bool {
        matches!(self, Self::EndOfSong | Self::EndOfQueue)
    }

    pub fn is_over(&self, now: Instant) -> bool {
        matches!(self, Self::At { end, .. } if *end <= now)
    }

    pub fn loudness(&self, now: Instant) -> f32 {
        match self {
            Self::At { end, fade } if !fade.is_zero() => {
                let left = end.saturating_duration_since(now);
                left.div_duration_f32(*fade).min(1.0)
            }
            _ => 1.0,
        }
    }

    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        let Self::At { end, fade } = self else {
            return None;
        };
        let left = end.saturating_duration_since(now);
        if left <= *fade {
            return Some((now + *fade / STEPS).min(*end));
        }
        let this_minute = left.as_millis() % MINUTE.as_millis();
        let this_minute = Duration::from_millis(this_minute as u64 + 1);
        Some((now + this_minute).min(*end - *fade))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FADE: Duration = Duration::from_secs(10);

    #[test]
    fn minutes_count_down_and_the_end_is_soft() {
        let start = Instant::now();
        let timer = SleepTimer::new(SleepRule::After(15 * MINUTE), FADE, start);
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(timer.view(start), Sleep::InMinutes(15));
        assert_eq!(timer.view(at(61)), Sleep::InMinutes(14));
        assert_eq!(timer.loudness(at(14 * 60 + 50)), 1.0);
        assert!((timer.loudness(at(14 * 60 + 55)) - 0.5).abs() < 0.001);
        assert!(!timer.is_over(at(14 * 60 + 59)));
        assert!(timer.is_over(at(15 * 60)) && timer.loudness(at(16 * 60)) == 0.0);
    }

    #[test]
    fn every_change_comes_and_none_too_early() {
        let start = Instant::now();
        let timer = SleepTimer::new(SleepRule::After(3 * MINUTE), FADE, start);
        let (mut now, mut seen, mut wakes) = (start, vec![timer.view(start)], 0);
        while !timer.is_over(now) {
            now = timer.next_change(now).unwrap();
            wakes += 1;
            if seen.last() != Some(&timer.view(now)) {
                seen.push(timer.view(now));
            }
        }
        assert_eq!(now, start + 3 * MINUTE);
        assert_eq!(seen, [3, 2, 1, 0].map(Sleep::InMinutes));
        assert!(wakes < 110, "{wakes}");
    }

    #[test]
    fn a_timer_shorter_than_the_fade_only_fades() {
        let now = Instant::now();
        let timer = SleepTimer::new(SleepRule::After(FADE / 2), FADE, now);
        assert_eq!(timer.loudness(now), 1.0);
        assert!((timer.loudness(now + FADE / 4) - 0.5).abs() < 0.001);
    }

    #[test]
    fn the_end_of_a_song_needs_no_clock() {
        let now = Instant::now();
        for (rule, view) in [
            (SleepRule::EndOfSong, Sleep::AfterSong),
            (SleepRule::EndOfQueue, Sleep::AfterQueue),
        ] {
            let timer = SleepTimer::new(rule, FADE, now);
            assert_eq!(timer.next_change(now), None);
            assert_eq!(timer.view(now), view);
            assert!(!timer.is_over(now) && timer.loudness(now) == 1.0);
        }
    }
}
