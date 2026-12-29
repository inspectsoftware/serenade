use std::collections::VecDeque;

use crate::{CHANNELS, RATE};

const AHEAD: usize = RATE as usize / 200;
const FULL: u32 = 1 << 30;
const RELEASE_SHIFT: u32 = 12;

type Frame = [f32; CHANNELS];

#[derive(Clone, Copy)]
struct Need {
    frame: u64,
    gain: u32,
}

pub struct Limiter {
    held: VecDeque<Frame>,
    needs: VecDeque<Need>,
    taken: u64,
    gain: u32,
    recent: VecDeque<u32>,
    recent_sum: u64,
}

impl Limiter {
    pub fn new() -> Self {
        Self {
            held: VecDeque::with_capacity(AHEAD + 1),
            needs: VecDeque::with_capacity(AHEAD + 1),
            taken: 0,
            gain: FULL,
            recent: VecDeque::with_capacity(AHEAD + 1),
            recent_sum: 0,
        }
    }

    pub fn held(&self) -> usize {
        self.held.len()
    }

    pub fn clear(&mut self) {
        self.held.clear();
        self.needs.clear();
        self.gain = FULL;
        self.recent.clear();
        self.recent_sum = 0;
    }

    pub fn push(&mut self, frame: Frame) -> Option<Frame> {
        let gain = gain_needed(frame);
        while self.needs.back().is_some_and(|need| need.gain >= gain) {
            self.needs.pop_back();
        }
        self.needs.push_back(Need {
            frame: self.taken,
            gain,
        });
        self.held.push_back(frame);
        self.taken += 1;
        if self.held.len() > AHEAD {
            self.release_one()
        } else {
            None
        }
    }

    pub fn release_rest(&mut self) -> Option<Frame> {
        let frame = self.release_one();
        if frame.is_none() {
            self.clear();
        }
        frame
    }

    fn release_one(&mut self) -> Option<Frame> {
        let number = self.taken - self.held.len() as u64;
        let frame = self.held.pop_front()?;
        while self.needs.front().is_some_and(|need| need.frame < number) {
            self.needs.pop_front();
        }
        let needed = self.needs.front().map_or(FULL, |need| need.gain);
        let recovery = ((FULL - self.gain) >> RELEASE_SHIFT).max(1);
        self.gain = needed.min((self.gain + recovery).min(FULL));
        let gain = self.average_with(self.gain);
        Some(frame.map(|sample| (sample * gain).clamp(-1.0, 1.0)))
    }

    fn average_with(&mut self, newest: u32) -> f32 {
        while self.recent.len() < AHEAD {
            self.recent.push_back(newest);
            self.recent_sum += u64::from(newest);
        }
        self.recent.push_back(newest);
        self.recent_sum += u64::from(newest);
        if self.recent.len() > AHEAD + 1
            && let Some(oldest) = self.recent.pop_front()
        {
            self.recent_sum -= u64::from(oldest);
        }
        let whole = u64::from(FULL) * self.recent.len() as u64;
        (self.recent_sum as f64 / whole as f64) as f32
    }
}

fn gain_needed(frame: Frame) -> u32 {
    let peak = frame.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
    if peak > 1.0 {
        (f64::from(FULL) / f64::from(peak)) as u32
    } else {
        FULL
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn limited(sound: &[Frame]) -> Vec<Frame> {
        let mut limiter = Limiter::new();
        let mut out: Vec<Frame> = Vec::new();
        for frame in sound {
            out.extend(limiter.push(*frame));
        }
        out.extend(std::iter::from_fn(|| limiter.release_rest()));
        out
    }

    fn tone(loudness: impl Fn(usize) -> f32, frames: usize) -> Vec<Frame> {
        let turn = |frame: usize| (frame as f32 * 220.0 / RATE as f32).fract() * TAU;
        (0..frames)
            .map(|frame| [turn(frame).sin() * loudness(frame); CHANNELS])
            .collect()
    }

    fn loudest(sound: &[Frame]) -> f32 {
        sound.iter().flatten().fold(0.0, |max, s| max.max(s.abs()))
    }

    #[test]
    fn sound_below_the_limit_stays_the_same_bit_for_bit() {
        let sound = tone(|_| 1.0, 10_000);
        assert!(limited(&sound) == sound);
        assert_eq!(limited(&sound[..7]), sound[..7]);
    }

    #[test]
    fn nothing_gets_louder_than_full_scale_and_nothing_is_cut_flat() {
        let sound = tone(|frame| if frame < 9_600 { 0.9 } else { 6.0 }, 48_000);
        let out = limited(&sound);
        assert_eq!(out.len(), sound.len());
        assert!(loudest(&out) <= 1.0);
        let is_full = |pair: &[Frame]| pair.iter().all(|frame| frame[0].abs() >= 0.99999);
        assert!(!out.windows(2).any(is_full));
        assert!(loudest(&out[40_000..]) > 0.95);
        let step = |pair: &[Frame]| (pair[1][0] - pair[0][0]).abs();
        let steepest = 6.0 * TAU * 220.0 / RATE as f32;
        assert!(out.windows(2).all(|pair| step(pair) < steepest));
    }

    #[test]
    fn full_loudness_comes_back() {
        let sound = tone(|frame| if frame < 4_800 { 3.0 } else { 0.8 }, 96_000);
        assert!(limited(&sound)[72_000..] == sound[72_000..]);
    }
}
