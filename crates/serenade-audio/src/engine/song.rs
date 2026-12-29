use std::{ops::Range, sync::Arc, time::Duration};

use serenade_core::{
    cuts::Cuts,
    effects::Tune,
    stream::{LoadId, Stream},
};

use super::{
    Join,
    reel::Reel,
    timeline::{Place, frame_at},
};
use crate::{
    CHANNELS, RATE,
    decode::End,
    effects::{Blend, Sound, Stretcher},
    speaker::Entry,
    track::Source,
};

const LOWEST_GAIN_DB: f32 = -20.0;
const GAIN_STEP: f32 = 1.0 / (RATE as f32 * 4.0);
const ENOUGH_FOR_A_FADE: usize = RATE as usize / 2;

pub struct NumberedSource {
    pub number: u64,
    pub source: Arc<Source>,
}

pub struct Song {
    pub load: LoadId,
    pub join: Join,
    pub duration: Duration,
    pub source: NumberedSource,
    pub told_near_end: bool,
    pub told_damage: bool,
    cuts: Vec<Range<u64>>,
    reel: Reel,
    tune: Tune,
    stretcher: Option<Stretcher>,
    stretched_from: u64,
    blend: Blend,
    gain: f32,
    wanted_gain: f32,
}

impl Song {
    pub fn new(
        load: LoadId,
        join: Join,
        stream: &Stream,
        source: NumberedSource,
        start: Duration,
    ) -> Self {
        let gain = gain_for(stream.loudness_db);
        let reel = start_reel(&source, start, &[]);
        Self {
            load,
            join,
            duration: stream.duration,
            source,
            told_near_end: false,
            told_damage: false,
            cuts: Vec::new(),
            reel,
            tune: Tune::default(),
            stretcher: None,
            stretched_from: 0,
            blend: Blend::default(),
            gain,
            wanted_gain: gain,
        }
    }

    pub fn play_from(&mut self, start: Duration) {
        let skips_silence = self.reel.skips_silence();
        self.reel = start_reel(&self.source, start, &self.cuts);
        self.reel.skip_silence(skips_silence);
        self.stretcher = None;
        self.blend = Blend::default();
    }

    /// Leaves out these parts from now on. A song that was not heard yet starts behind a part
    /// at its beginning, and then the answer is true.
    pub fn leave_out(&mut self, cuts: &Cuts) -> bool {
        let to_the_end = |end: Duration| end >= self.duration;
        let cut = |part: &Range<Duration>| {
            let end = if to_the_end(part.end) {
                Reel::REST
            } else {
                frame_at(part.end)
            };
            frame_at(part.start)..end
        };
        self.cuts = cuts.iter().map(cut).collect();
        let can_start_again = self.reel.index() == 0 && self.place().frame == 0.0;
        if can_start_again && first_frame(&self.cuts) > 0 {
            self.play_from(Duration::ZERO);
            return true;
        }
        self.reel.leave_out(self.cuts.iter().cloned());
        false
    }

    pub fn can_go_on_with(&self, stream: &Stream) -> bool {
        self.reel.end() != Some(End::Damaged)
            && self.source.source.codec == stream.codec
            && self.source.source.pieces.accepts(stream)
    }

    pub fn go_on_with(&mut self, stream: &Stream) {
        self.source.source.pieces.use_address_of(stream);
    }

    pub fn change_source(&mut self, source: NumberedSource) {
        self.source.source.pieces.end_at_gap();
        self.reel.change_source(source.source.clone());
        self.reel.leave_out(self.cuts.iter().cloned());
        self.source = source;
        self.told_damage = false;
    }

    pub fn prepare_what_follows(&mut self) {
        self.reel.prepare();
    }

    pub fn has_unreported_damage(&self) -> bool {
        self.reel.has_nothing_to_follow_damage() && !self.told_damage
    }

    pub fn share_gain_with(&mut self, next: &mut Self) {
        let shared = self.wanted_gain.min(next.wanted_gain);
        self.wanted_gain = shared;
        next.wanted_gain = shared;
    }

    pub fn start_with_gain_of(&mut self, previous: &Self) {
        self.gain = previous.gain;
    }

    pub fn skip_silence(&mut self, skips: bool) {
        self.reel.skip_silence(skips);
    }

    pub fn set_tune(&mut self, tune: Tune) {
        if tune == self.tune {
            return;
        }
        self.tune = tune;
        let has_begun = self.reel.index() > 0;
        match &mut self.stretcher {
            None if has_begun => self.start_stretching_in_the_middle(),
            None => {}
            Some(_) if tune.is_normal() => self.stop_stretching(),
            Some(stretcher) => {
                if stretcher.set_tune(tune).is_err() {
                    self.give_up_stretching();
                }
            }
        }
    }

    pub fn place(&mut self) -> Place {
        let (index, rate) = match &self.stretcher {
            Some(stretcher) => (
                self.stretched_from as f64 + stretcher.place(),
                stretcher.rate(),
            ),
            None => (self.reel.index() as f64, 1.0),
        };
        Place {
            frame: self.reel.frame_at(index),
            rate,
        }
    }

    pub fn length(&self) -> f64 {
        let end = self.end();
        let cuts = self.cuts.iter().filter(|cut| cut.end != Reel::REST);
        let left_out: u64 = cuts.map(|cut| cut.end - cut.start).sum();
        end.saturating_sub(left_out) as f64 / self.tune.speed.factor()
    }

    /// The frame in which the last sound of the song ends.
    pub fn end(&self) -> u64 {
        let known = self.reel.known_end();
        known.unwrap_or_else(|| frame_at(self.duration))
    }

    pub fn left(&mut self) -> f64 {
        let end = self.end() as f64;
        let place = self.place();
        let left = end - place.frame - self.reel.left_out_after(place.frame);
        let left = left.max(0.0);
        let loaded = self.reel.loaded();
        let is_running_dry = !self.reel.is_loaded_to_the_end() && loaded < ENOUGH_FOR_A_FADE;
        let left = if is_running_dry {
            left.min(loaded as f64)
        } else {
            left
        };
        left / place.rate
    }

    pub fn is_ready_for_a_fade(&self) -> bool {
        self.reel.loaded() >= ENOUGH_FOR_A_FADE || self.reel.is_loaded_to_the_end()
    }

    pub fn available(&mut self, wanted: usize) -> usize {
        if self.stretcher.is_none() && !self.tune.is_normal() {
            self.start_stretching();
        }
        let Some(stretcher) = &mut self.stretcher else {
            return self.reel.readable().min(wanted);
        };
        if let Ok(frames) = stretcher.available(wanted, &mut self.reel) {
            return frames;
        }
        self.give_up_stretching();
        self.reel.readable().min(wanted)
    }

    pub fn is_at_end(&self) -> bool {
        match &self.stretcher {
            Some(stretcher) => stretcher.is_at_end(),
            None => self.reel.is_at_end(),
        }
    }

    pub fn read(&mut self, out: &mut [f32]) {
        self.read_unlevelled(out);
        self.blend.apply(out);
        for frame in out.as_chunks_mut::<CHANNELS>().0 {
            self.gain += (self.wanted_gain - self.gain).clamp(-GAIN_STEP, GAIN_STEP);
            frame.iter_mut().for_each(|sample| *sample *= self.gain);
        }
    }

    fn read_unlevelled(&mut self, out: &mut [f32]) {
        match &mut self.stretcher {
            Some(stretcher) => {
                if stretcher.read(out).is_err() {
                    self.give_up_stretching();
                }
            }
            None => self.reel.read(out),
        }
    }

    fn start_stretching(&mut self) {
        match Stretcher::new(self.tune) {
            Ok(stretcher) => {
                self.stretched_from = self.reel.index();
                self.stretcher = Some(stretcher);
            }
            Err(_) => self.tune = Tune::default(),
        }
    }

    fn start_stretching_in_the_middle(&mut self) {
        let frames = self.reel.readable().min(Blend::FRAMES);
        let mut direct = vec![0.0; frames * CHANNELS];
        self.reel.read(&mut direct);
        self.reel.give_back(direct.clone().into());
        self.blend_from(direct);
        self.start_stretching();
    }

    fn stop_stretching(&mut self) {
        let Some(mut stretcher) = self.stretcher.take() else {
            return;
        };
        let frames = stretcher.available(Blend::FRAMES, &mut self.reel);
        let mut stretched = vec![0.0; frames.unwrap_or(0) * CHANNELS];
        self.reel.give_back(stretcher.unheard_source());
        if stretcher.read(&mut stretched).is_ok() {
            self.blend_from(stretched);
        }
    }

    fn give_up_stretching(&mut self) {
        self.tune = Tune::default();
        if let Some(stretcher) = self.stretcher.take() {
            self.reel.give_back(stretcher.unheard_source());
        }
    }

    fn blend_from(&mut self, mut old: Vec<f32>) {
        self.blend.apply(&mut old);
        self.blend = Blend::from_old_sound(old);
    }
}

fn start_reel(source: &NumberedSource, start: Duration, cuts: &[Range<u64>]) -> Reel {
    let start = if start.is_zero() {
        first_frame(cuts)
    } else {
        frame_at(start)
    };
    let mut reel = Reel::start(source.source.clone(), start, entry_at(start));
    reel.leave_out(cuts.iter().cloned());
    reel
}

fn first_frame(cuts: &[Range<u64>]) -> u64 {
    let first = cuts.first().filter(|cut| cut.start == 0);
    first.map_or(0, |cut| cut.end)
}

pub fn entry_at(start: u64) -> Entry {
    if start == 0 {
        Entry::Sharp
    } else {
        Entry::Soft
    }
}

fn gain_for(loudness_db: Option<f32>) -> f32 {
    let loudness = loudness_db.filter(|db| db.is_finite()).unwrap_or(0.0);
    10_f32.powf((-loudness).clamp(LOWEST_GAIN_DB, 0.0) / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loud_songs_get_quieter_and_quiet_ones_stay() {
        let close = |loudness, wanted: f32| (gain_for(loudness) - wanted).abs() < 1e-4;
        assert!(close(None, 1.0));
        assert!(close(Some(-9.0), 1.0));
        assert!(close(Some(6.0206), 0.5));
        assert!(close(Some(300.0), 0.1));
        assert!(close(Some(f32::NAN), 1.0));
        assert!(close(Some(f32::INFINITY), 1.0));
    }
}
