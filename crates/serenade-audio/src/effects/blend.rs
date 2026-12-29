use crate::{CHANNELS, RATE};

#[derive(Default)]
pub struct Blend {
    old: Vec<f32>,
    done: usize,
}

impl Blend {
    pub const FRAMES: usize = RATE as usize / 100;

    pub fn from_old_sound(old: Vec<f32>) -> Self {
        Self { old, done: 0 }
    }

    pub fn apply(&mut self, new: &mut [f32]) {
        let frames = self.old.len() / CHANNELS;
        if self.done == frames {
            return;
        }
        let old = self.old.as_chunks::<CHANNELS>().0[self.done..].iter();
        for (new, old) in new.as_chunks_mut::<CHANNELS>().0.iter_mut().zip(old) {
            self.done += 1;
            let part = self.done as f32 / (frames + 1) as f32;
            for (new, old) in new.iter_mut().zip(old) {
                *new = old + (*new - old) * part;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_sound_turns_into_the_new_one_in_small_steps() {
        let mut blend = Blend::from_old_sound(vec![0.5; Blend::FRAMES * CHANNELS]);
        let mut sound = vec![-0.5; 2 * Blend::FRAMES * CHANNELS];
        for block in sound.chunks_mut(100 * CHANNELS) {
            blend.apply(block);
        }
        let left: Vec<f32> = sound.iter().step_by(CHANNELS).copied().collect();
        let is_smooth = |pair: &[f32]| (pair[1] - pair[0]).abs() < 0.0025;
        assert!((left[0] - 0.5).abs() < 0.0025);
        assert!(left.windows(2).all(is_smooth));
        assert!(left[Blend::FRAMES..].iter().all(|sample| *sample == -0.5));
    }
}
