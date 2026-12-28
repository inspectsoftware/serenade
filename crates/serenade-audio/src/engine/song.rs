use std::{sync::Arc, time::Duration};

use serenade_core::stream::{LoadId, Stream};

use super::timeline::frame_at;
use crate::{
    CHANNELS, RATE,
    decode::End,
    speaker::Entry,
    track::{Source, Track},
};

const LOWEST_GAIN_DB: f32 = -20.0;
const GAIN_STEP: f32 = 1.0 / (RATE as f32 * 4.0);

pub struct NumberedSource {
    pub number: u64,
    pub source: Arc<Source>,
}

pub struct Song {
    pub load: LoadId,
    pub duration: Duration,
    pub source: NumberedSource,
    pub track: Track,
    pub told_near_end: bool,
    pub told_damage: bool,
    following: Option<Following>,
    gain: f32,
    wanted_gain: f32,
}

enum Following {
    Waiting,
    Ready(Track),
}

impl Song {
    pub fn new(load: LoadId, stream: &Stream, source: NumberedSource, start: Duration) -> Self {
        let gain = gain_for(stream.loudness_db);
        let entry = entry_at(start);
        Self {
            load,
            duration: stream.duration,
            track: Track::start(source.source.clone(), frame_at(start), entry),
            source,
            told_near_end: false,
            told_damage: false,
            following: None,
            gain,
            wanted_gain: gain,
        }
    }

    pub fn play_from(&mut self, start: Duration) {
        self.following = None;
        let entry = entry_at(start);
        self.track = Track::start(self.source.source.clone(), frame_at(start), entry);
    }

    pub fn can_go_on_with(&self, stream: &Stream) -> bool {
        self.track.end() != Some(End::Damaged)
            && self.source.source.codec == stream.codec
            && self.source.source.pieces.accepts(stream)
    }

    pub fn go_on_with(&mut self, stream: &Stream) {
        self.source.source.pieces.use_address_of(stream);
    }

    pub fn change_source(&mut self, source: NumberedSource) {
        self.source.source.pieces.end_at_gap();
        self.source = source;
        self.told_damage = false;
        self.following = Some(Following::Waiting);
    }

    pub fn prepare_following(&mut self) {
        if !matches!(self.following, Some(Following::Waiting)) {
            return;
        }
        match self.track.end() {
            Some(End::OfSource | End::Damaged) => {
                let (source, start) = (self.source.source.clone(), self.track.end_frame());
                let track = Track::start(source, start, Entry::Soft);
                self.following = Some(Following::Ready(track));
            }
            Some(_) => self.following = None,
            None => {}
        }
    }

    pub fn move_to_following(&mut self) -> bool {
        self.prepare_following();
        match self.following.take() {
            Some(Following::Ready(track)) => {
                self.track = track;
                true
            }
            other => {
                self.following = other;
                false
            }
        }
    }

    pub fn has_unreported_damage(&self) -> bool {
        self.track.end() == Some(End::Damaged) && self.following.is_none() && !self.told_damage
    }

    pub fn share_gain_with(&mut self, next: &mut Self) {
        let shared = self.wanted_gain.min(next.wanted_gain);
        self.wanted_gain = shared;
        next.wanted_gain = shared;
    }

    pub fn start_with_gain_of(&mut self, previous: &Self) {
        self.gain = previous.gain;
    }

    pub fn read(&mut self, out: &mut [f32]) {
        self.track.read(out);
        for frame in out.as_chunks_mut::<CHANNELS>().0 {
            self.gain += (self.wanted_gain - self.gain).clamp(-GAIN_STEP, GAIN_STEP);
            frame.iter_mut().for_each(|sample| *sample *= self.gain);
        }
    }
}

pub fn entry_at(start: Duration) -> Entry {
    if start.is_zero() {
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
