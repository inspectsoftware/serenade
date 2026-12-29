use std::f64::consts::FRAC_PI_2;

use super::song::Song;
use crate::{CHANNELS, RATE};

const SHORTEST: f64 = RATE as f64;
const SHORTEST_WAY_OUT: usize = RATE as usize / 100;

#[derive(Default)]
pub struct Fade {
    progress: f64,
    old: Vec<f32>,
}

impl Fade {
    pub fn is_due(wanted: f64, current: &mut Song, next: &Song, tolerance: usize) -> bool {
        let longest = wanted.min(current.length() / 2.0).min(next.length() / 2.0);
        let left = current.left();
        let is_too_late = left + (tolerance as f64) < longest.min(SHORTEST);
        left <= longest && !is_too_late && next.is_ready_for_a_fade()
    }

    pub fn is_over(&self) -> bool {
        self.progress >= 1.0
    }

    pub fn mix(&mut self, previous: &mut Song, sound: &mut [f32]) {
        let frames = sound.len() / CHANNELS;
        let left = previous.left();
        let available = previous.available(frames);
        self.old.clear();
        self.old.resize(available * CHANNELS, 0.0);
        previous.read(&mut self.old);
        self.old.resize(sound.len(), 0.0);
        let way_out = if available == 0 {
            SHORTEST_WAY_OUT as f64
        } else {
            left.max(1.0)
        };
        let step = (1.0 - self.progress) / way_out;
        let old = self.old.as_chunks::<CHANNELS>().0;
        for (new, old) in sound.as_chunks_mut::<CHANNELS>().0.iter_mut().zip(old) {
            self.progress = (self.progress + step).min(1.0);
            let (rising, falling) = (self.progress * FRAC_PI_2).sin_cos();
            for (new, old) in new.iter_mut().zip(old) {
                *new = *new * rising as f32 + old * falling as f32;
            }
        }
        if 1.0 - self.progress < step / 2.0 {
            self.progress = 1.0;
        }
    }
}
