use crate::{CHANNELS, RATE};

const QUIET: f32 = 0.003_162_277_7;
const LEAST: usize = RATE as usize * 3 / 2;
const KEPT_AT_EACH_SIDE: usize = RATE as usize / 4;

#[derive(Default)]
pub struct SilenceFinder {
    cleared: usize,
    quiet: usize,
    has_quiet_ended: bool,
    is_cutting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ahead {
    Sound(usize),
    Silence(usize),
    Unknown,
}

impl SilenceFinder {
    pub fn looked_at(&self) -> usize {
        self.cleared + self.quiet
    }

    pub fn look_at(&mut self, frame: [f32; CHANNELS]) -> bool {
        if self.has_quiet_ended {
            return false;
        }
        if frame.iter().all(|sample| sample.abs() < QUIET) {
            self.quiet += 1;
        } else if self.is_long() {
            self.has_quiet_ended = true;
        } else {
            self.cleared += self.quiet + 1;
            self.quiet = 0;
        }
        !self.has_quiet_ended
    }

    pub fn see_the_end(&mut self) {
        if self.is_long() {
            self.has_quiet_ended = true;
        } else {
            self.cleared += self.quiet;
            self.quiet = 0;
        }
    }

    pub fn ahead(&mut self) -> Ahead {
        if self.cleared == 0 && self.is_long() {
            if !self.is_cutting {
                self.is_cutting = true;
                self.cleared = KEPT_AT_EACH_SIDE;
                self.quiet -= KEPT_AT_EACH_SIDE;
            } else if self.quiet > KEPT_AT_EACH_SIDE {
                return Ahead::Silence(self.quiet - KEPT_AT_EACH_SIDE);
            } else if self.has_quiet_ended {
                self.cleared = self.quiet;
                self.quiet = 0;
                self.has_quiet_ended = false;
                self.is_cutting = false;
            }
        }
        if self.cleared > 0 {
            Ahead::Sound(self.cleared)
        } else {
            Ahead::Unknown
        }
    }

    pub fn pass(&mut self, frames: usize) {
        self.cleared -= frames;
    }

    pub fn cut(&mut self, frames: usize) {
        self.quiet -= frames;
    }

    fn is_long(&self) -> bool {
        self.is_cutting || self.quiet >= LEAST
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: [f32; 2] = [0.0, 0.1];
    const FAINT: [f32; 2] = [0.003, -0.003];

    fn left_of(sound: &[([f32; 2], usize)], seen_at_once: usize) -> Vec<(bool, usize)> {
        let frames: Vec<[f32; 2]> = sound
            .iter()
            .flat_map(|(frame, count)| std::iter::repeat_n(*frame, *count))
            .collect();
        let mut finder = SilenceFinder::default();
        let mut at = 0;
        let mut left: Vec<(bool, usize)> = Vec::new();
        while at < frames.len() {
            let visible = frames.len().min(at + seen_at_once);
            for frame in &frames[at + finder.looked_at()..visible] {
                if !finder.look_at(*frame) {
                    break;
                }
            }
            if visible == frames.len() && at + finder.looked_at() == visible {
                finder.see_the_end();
            }
            match finder.ahead() {
                Ahead::Sound(frames_ahead) => {
                    let some = frames_ahead.min(480);
                    for frame in &frames[at..at + some] {
                        let is_loud = *frame == LOUD;
                        match left.last_mut() {
                            Some((loud, count)) if *loud == is_loud => *count += 1,
                            _ => left.push((is_loud, 1)),
                        }
                    }
                    finder.pass(some);
                    at += some;
                }
                Ahead::Silence(frames_ahead) => {
                    finder.cut(frames_ahead);
                    at += frames_ahead;
                }
                Ahead::Unknown => panic!("stuck at {at}"),
            }
        }
        left
    }

    #[test]
    fn only_long_silence_is_cut() {
        let second = RATE as usize;
        let kept = 2 * KEPT_AT_EACH_SIDE;
        for seen_at_once in [2 * second, 5 * second] {
            let left = |sound: &[([f32; 2], usize)]| left_of(sound, seen_at_once);
            let short = [(LOUD, second), (FAINT, LEAST - 1), (LOUD, 9)];
            assert_eq!(
                left(&short),
                [(true, second), (false, LEAST - 1), (true, 9)]
            );
            let long = [(LOUD, second), (FAINT, LEAST), (LOUD, 9)];
            assert_eq!(left(&long), [(true, second), (false, kept), (true, 9)]);
            let end = [(LOUD, 7), (FAINT, 2 * second)];
            assert_eq!(left(&end), [(true, 7), (false, kept)]);
            let start = [(FAINT, 2 * second), (LOUD, second)];
            assert_eq!(left(&start), [(false, kept), (true, second)]);
        }
    }

    #[test]
    fn a_silence_longer_than_the_view_is_cut_in_parts() {
        let second = RATE as usize;
        let left = left_of(&[(LOUD, 5), (FAINT, 60 * second), (LOUD, 5)], 2 * second);
        assert_eq!(left, [(true, 5), (false, 2 * KEPT_AT_EACH_SIDE), (true, 5)]);
    }
}
