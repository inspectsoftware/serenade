use serenade_core::effects::Curve;

use crate::{
    CHANNELS,
    effects::{Equalizer, Limiter},
    speaker::Feed,
};

pub struct Finish {
    equalizer: Equalizer,
    limiter: Limiter,
    ready: Vec<f32>,
}

impl Finish {
    pub fn new() -> Self {
        Self {
            equalizer: Equalizer::new(),
            limiter: Limiter::new(),
            ready: Vec::new(),
        }
    }

    pub fn set_curve(&mut self, curve: &Curve) {
        self.equalizer.set(curve);
    }

    pub fn held(&self) -> usize {
        self.limiter.held()
    }

    pub fn write(&mut self, sound: &mut [f32], feed: &mut Feed) {
        self.equalizer.process(sound);
        self.ready.clear();
        for frame in sound.as_chunks::<CHANNELS>().0 {
            self.ready
                .extend(self.limiter.push(*frame).into_iter().flatten());
        }
        feed.write(&self.ready);
    }

    pub fn write_rest(&mut self, feed: &mut Feed) {
        self.ready.clear();
        while let Some(frame) = self.limiter.release_rest() {
            self.ready.extend(frame);
        }
        feed.write(&self.ready);
    }

    pub fn clear(&mut self) {
        self.equalizer.clear();
        self.limiter.clear();
    }
}
