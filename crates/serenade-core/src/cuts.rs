use std::{ops::Range, time::Duration};

const REACHES_THE_EDGE: Duration = Duration::from_secs(1);
const SHORTEST: Duration = Duration::from_millis(500);
const MOST_OF_A_SONG: f64 = 0.9;
const STILL_THE_SAME_VIDEO: Duration = Duration::from_secs(2);

/// A part of a video, as somebody marked it when the video had this length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub at: Range<Duration>,
    pub video_length: Option<Duration>,
}

/// The parts of a song that are left out, in order and apart from each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cuts(Vec<Range<Duration>>);

impl Cuts {
    /// Cuts the parts to the length of the song and joins those that touch. Parts that would
    /// leave next to nothing of it are not believed.
    pub fn new(parts: impl IntoIterator<Item = Range<Duration>>, length: Duration) -> Self {
        let mut parts: Vec<_> = parts
            .into_iter()
            .map(|part| to_the_edges(part, length))
            .filter(|part| part.end.saturating_sub(part.start) >= SHORTEST)
            .collect();
        parts.sort_by_key(|part| part.start);
        let mut joined: Vec<Range<Duration>> = Vec::with_capacity(parts.len());
        for part in parts {
            match joined.last_mut() {
                Some(last) if part.start <= last.end + SHORTEST => {
                    last.end = last.end.max(part.end);
                }
                _ => joined.push(part),
            }
        }
        let cuts = Self(joined);
        if cuts.total() >= length.mul_f64(MOST_OF_A_SONG) {
            return Self::default();
        }
        cuts
    }

    /// The cuts for a video of this length, without parts that were marked in another edit.
    pub fn fitting(parts: &[Part], length: Duration) -> Self {
        let is_current = |part: &&Part| {
            let marked = part.video_length;
            marked.is_none_or(|marked| marked.abs_diff(length) <= STILL_THE_SAME_VIDEO)
        };
        let current = parts.iter().filter(is_current);
        Self::new(current.map(|part| part.at.clone()), length)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Range<Duration>> {
        self.0.iter()
    }

    pub fn total(&self) -> Duration {
        self.0.iter().map(|part| part.end - part.start).sum()
    }

    /// How much is left out before this place.
    pub fn before(&self, at: Duration) -> Duration {
        let parts = self.0.iter();
        parts
            .map(|part| part.end.min(at).saturating_sub(part.start))
            .sum()
    }

    /// The part that is entered on the way from one place to a later one.
    pub fn entered(&self, from: Duration, to: Duration) -> Option<&Range<Duration>> {
        self.0.iter().find(|part| {
            let was_before = from < part.start || part.start.is_zero() && from.is_zero();
            was_before && part.contains(&to)
        })
    }
}

fn to_the_edges(part: Range<Duration>, length: Duration) -> Range<Duration> {
    let start = if part.start <= REACHES_THE_EDGE {
        Duration::ZERO
    } else {
        part.start
    };
    let end = if part.end + REACHES_THE_EDGE >= length {
        length
    } else {
        part.end
    };
    start..end
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn at(seconds: f64) -> Duration {
        Duration::from_secs_f64(seconds)
    }

    fn cuts(parts: &[(f64, f64)], length: f64) -> Vec<(f64, f64)> {
        let parts = parts.iter().map(|(start, end)| at(*start)..at(*end));
        let cuts = Cuts::new(parts, at(length));
        cuts.iter()
            .map(|part| (part.start.as_secs_f64(), part.end.as_secs_f64()))
            .collect()
    }

    #[test]
    fn parts_become_tidy_cuts() {
        assert_eq!(cuts(&[], 200.0), []);
        assert_eq!(cuts(&[(0.4, 20.0)], 200.0), [(0.0, 20.0)]);
        assert_eq!(cuts(&[(180.0, 199.3)], 200.0), [(180.0, 200.0)]);
        assert_eq!(cuts(&[(180.0, 900.0)], 200.0), [(180.0, 200.0)]);
        let overlapping = [(50.0, 70.0), (10.0, 20.0), (15.0, 30.0), (30.2, 40.0)];
        assert_eq!(cuts(&overlapping, 200.0), [(10.0, 40.0), (50.0, 70.0)]);
        for nonsense in [(30.0, 20.0), (30.0, 30.1), (250.0, 300.0), (200.0, 201.0)] {
            assert_eq!(cuts(&[nonsense], 200.0), [], "{nonsense:?}");
        }
    }

    #[test]
    fn cuts_that_leave_next_to_nothing_are_not_believed() {
        assert_eq!(cuts(&[(0.0, 179.0)], 200.0), [(0.0, 179.0)]);
        assert_eq!(cuts(&[(0.0, 100.0), (110.0, 200.0)], 200.0), []);
        assert_eq!(cuts(&[(0.0, 5.0)], 0.0), []);
    }

    #[test]
    fn parts_of_another_edit_are_ignored() {
        let part = |start, end, marked: Option<f64>| Part {
            at: at(start)..at(end),
            video_length: marked.map(at),
        };
        let parts = [
            part(0.0, 10.0, Some(201.0)),
            part(20.0, 30.0, Some(230.0)),
            part(40.0, 50.0, None),
        ];
        let cuts = Cuts::fitting(&parts, at(200.0));
        assert_eq!(
            cuts,
            Cuts::new([at(0.0)..at(10.0), at(40.0)..at(50.0)], at(200.0))
        );
    }

    #[test]
    fn a_part_counts_when_it_is_entered_and_not_from_within() {
        let parts = [at(0.0)..at(10.0), at(50.0)..at(60.0)];
        let cuts = Cuts::new(parts, at(200.0));
        let entered = |from, to| cuts.entered(at(from), at(to)).map(|part| part.end);
        assert_eq!(entered(0.0, 0.0), Some(at(10.0)));
        assert_eq!(entered(0.0, 0.2), Some(at(10.0)));
        assert_eq!(entered(4.0, 4.2), None);
        assert_eq!(entered(49.9, 50.1), Some(at(60.0)));
        assert_eq!(entered(55.0, 55.2), None);
        assert_eq!(entered(60.0, 60.2), None);
        assert_eq!(cuts.before(at(5.0)), at(5.0));
        assert_eq!(cuts.before(at(55.0)), at(15.0));
        assert_eq!(cuts.before(at(150.0)), at(20.0));
    }

    proptest! {
        #[test]
        fn cuts_are_always_in_order_apart_and_inside(
            parts in prop::collection::vec((0_u32..400_000, 0_u32..400_000), 0..12),
            length in 0_u32..300_000,
        ) {
            let ms = |ms: u32| Duration::from_millis(ms.into());
            let parts = parts.into_iter().map(|(start, end)| ms(start)..ms(end));
            let cuts = Cuts::new(parts, ms(length));
            prop_assert!(cuts.total() <= ms(length).mul_f64(MOST_OF_A_SONG));
            let mut before = None;
            for part in cuts.iter() {
                prop_assert!(part.start < part.end && part.end <= ms(length));
                prop_assert!(before.is_none_or(|before| before < part.start));
                before = Some(part.end);
            }
        }
    }
}
