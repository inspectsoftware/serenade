use std::{collections::VecDeque, sync::Arc};

use crate::{
    CHANNELS,
    decode::End,
    effects::{Ahead, Blend, SilenceFinder, Sound},
    speaker::Entry,
    track::{Source, Track},
};

enum Following {
    Waiting(Arc<Source>),
    Ready(Track),
}

#[derive(Clone, Copy)]
struct Place {
    index: u64,
    frame: u64,
}

pub struct Reel {
    track: Track,
    following: Option<Following>,
    again: VecDeque<f32>,
    index: u64,
    places: VecDeque<Place>,
    silence: Option<SilenceFinder>,
    blend: Blend,
}

impl Reel {
    pub fn start(source: Arc<Source>, start: u64, entry: Entry) -> Self {
        let first = Place {
            index: 0,
            frame: start,
        };
        Self {
            track: Track::start(source, start, entry),
            following: None,
            again: VecDeque::new(),
            index: 0,
            places: VecDeque::from([first]),
            silence: None,
            blend: Blend::default(),
        }
    }

    pub fn index(&self) -> u64 {
        self.index
    }

    pub fn end(&self) -> Option<End> {
        self.track.end()
    }

    pub fn frame_at(&mut self, index: f64) -> f64 {
        while self
            .places
            .get(1)
            .is_some_and(|place| place.index as f64 <= index)
        {
            self.places.pop_front();
        }
        let place = self.places.front();
        place.map_or(index, |place| {
            place.frame as f64 + (index - place.index as f64)
        })
    }

    pub fn known_end(&self) -> Option<u64> {
        (self.track.end() == Some(End::OfSong)).then(|| self.track.end_frame())
    }

    pub fn loaded(&self) -> usize {
        self.again.len() / CHANNELS + self.track.available()
    }

    pub fn skips_silence(&self) -> bool {
        self.silence.is_some()
    }

    pub fn skip_silence(&mut self, skips: bool) {
        if skips != self.skips_silence() {
            self.silence = skips.then(SilenceFinder::default);
        }
    }

    pub fn give_back(&mut self, sound: VecDeque<f32>) {
        self.index -= (sound.len() / CHANNELS) as u64;
        let later = std::mem::replace(&mut self.again, sound);
        self.again.extend(later);
    }

    pub fn change_source(&mut self, source: Arc<Source>) {
        self.following = Some(Following::Waiting(source));
    }

    pub fn prepare_following(&mut self) {
        let Some(Following::Waiting(source)) = &self.following else {
            return;
        };
        match self.track.end() {
            Some(End::OfSource | End::Damaged) => {
                let track = Track::start(source.clone(), self.track.end_frame(), Entry::Soft);
                self.following = Some(Following::Ready(track));
            }
            Some(_) => self.following = None,
            None => {}
        }
    }

    pub fn has_nothing_to_follow_damage(&self) -> bool {
        self.track.end() == Some(End::Damaged) && self.following.is_none()
    }

    fn move_to_following(&mut self) {
        let is_over = matches!(self.track.end(), Some(End::OfSource | End::Damaged));
        if !is_over || self.track.available() > 0 {
            return;
        }
        self.prepare_following();
        match self.following.take() {
            Some(Following::Ready(track)) => self.track = track,
            other => self.following = other,
        }
    }

    fn sound_before_silence(&mut self) -> usize {
        loop {
            let Some(finder) = &mut self.silence else {
                return self.track.available();
            };
            let has_ended = self.track.end().is_some();
            self.track
                .look_ahead(finder.looked_at(), |frame| finder.look_at(frame));
            if has_ended && finder.looked_at() == self.track.available() {
                finder.see_the_end();
            }
            match finder.ahead() {
                Ahead::Sound(frames) => return frames,
                Ahead::Unknown => return 0,
                Ahead::Silence(frames) => {
                    finder.cut(frames);
                    self.cut(frames);
                }
            }
        }
    }

    fn cut(&mut self, frames: usize) {
        let joined = frames.min(Blend::FRAMES);
        let mut old = vec![0.0; joined * CHANNELS];
        self.track.read(&mut old);
        self.track.skip(frames - joined);
        self.blend = Blend::from_old_sound(old);
        self.places.push_back(Place {
            index: self.index,
            frame: self.track.next_frame(),
        });
    }
}

impl Sound for Reel {
    fn readable(&mut self) -> usize {
        if self.again.is_empty() {
            self.move_to_following();
            self.sound_before_silence()
        } else {
            self.again.len() / CHANNELS
        }
    }

    fn read(&mut self, out: &mut [f32]) {
        self.index += (out.len() / CHANNELS) as u64;
        if !self.again.is_empty() {
            let again = self.again.drain(..out.len());
            for (sample, again) in out.iter_mut().zip(again) {
                *sample = again;
            }
            return;
        }
        self.track.read(out);
        self.blend.apply(out);
        if let Some(finder) = &mut self.silence {
            finder.pass(out.len() / CHANNELS);
        }
    }

    fn is_at_end(&self) -> bool {
        self.track.end() == Some(End::OfSong)
            && self.again.is_empty()
            && self.track.available() == 0
    }
}
