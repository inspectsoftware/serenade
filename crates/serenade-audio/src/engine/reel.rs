use std::{collections::VecDeque, mem, ops::Range, sync::Arc};

use crate::{
    CHANNELS, RATE,
    decode::End,
    effects::{Ahead, Blend, SilenceFinder, Sound},
    speaker::Entry,
    track::{FADE, Limit, Source, Track},
};

const DETOUR_IS_OPENED_BEFORE: u64 = RATE as u64 * 10;
const ENOUGH_FOR_A_DETOUR: usize = RATE as usize / 2;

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
    source: Arc<Source>,
    start: u64,
    track: Track,
    following: Option<Following>,
    cuts: VecDeque<Range<u64>>,
    detour: Option<Track>,
    again: VecDeque<f32>,
    index: u64,
    places: VecDeque<Place>,
    silence: Option<SilenceFinder>,
    blend: Blend,
}

impl Reel {
    pub const REST: u64 = u64::MAX;

    pub fn start(source: Arc<Source>, start: u64, entry: Entry) -> Self {
        let first = Place {
            index: 0,
            frame: start,
        };
        Self {
            track: Track::start(source.clone(), start, entry),
            source,
            start,
            following: None,
            cuts: VecDeque::new(),
            detour: None,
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

    /// Leaves out these parts, in order, unless the reel was started inside of one.
    pub fn leave_out(&mut self, cuts: impl IntoIterator<Item = Range<u64>>) {
        let start = self.start;
        let was_asked_for = |cut: &Range<u64>| start > 0 && cut.contains(&start);
        self.cuts = cuts.into_iter().filter(|cut| !was_asked_for(cut)).collect();
        self.forget_detour();
    }

    pub fn known_end(&self) -> Option<u64> {
        let early = self.cuts.back().filter(|cut| cut.end == Self::REST);
        let is_whole = self.track.end() == Some(End::OfSong);
        let end = || is_whole.then(|| self.track.end_frame());
        early.map(|cut| cut.start).or_else(end)
    }

    pub fn left_out_after(&self, frame: f64) -> f64 {
        let cuts = self.cuts.iter().filter(|cut| cut.end != Self::REST);
        cuts.map(|cut| (cut.end as f64 - frame.max(cut.start as f64)).max(0.0))
            .sum()
    }

    pub fn is_loaded_to_the_end(&self) -> bool {
        match self.track.limit() {
            Some(limit) if self.track.reaches_limit() => limit.is_the_end,
            _ => self.track.end() == Some(End::OfSong),
        }
    }

    pub fn loaded(&self) -> usize {
        let detour = self.detour.as_ref().map_or(0, Track::available);
        self.again.len() / CHANNELS + self.track.available() + detour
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
        self.source = source.clone();
        self.following = Some(Following::Waiting(source));
    }

    pub fn prepare(&mut self) {
        self.prepare_following();
        self.prepare_detour();
    }

    fn prepare_detour(&mut self) {
        let at = self.track.next_frame();
        while self.cuts.front().is_some_and(|cut| cut.end <= at) {
            self.cuts.pop_front();
            self.forget_detour();
        }
        if self.track.limit().is_some() {
            return;
        }
        let Some(cut) = self.cuts.front().cloned() else {
            return;
        };
        if cut.end == Self::REST {
            return self.set_limit(Limit {
                frame: cut.start.max(at + FADE as u64),
                is_the_end: true,
            });
        }
        if cut.start.saturating_sub(at) > DETOUR_IS_OPENED_BEFORE {
            return;
        }
        let source = &self.source;
        let open = || Track::start(source.clone(), cut.end, Entry::Sharp);
        let detour = self.detour.get_or_insert_with(open);
        let has_sound = detour.available() > 0;
        if detour.end() == Some(End::Damaged) && !has_sound {
            self.detour = None;
            self.cuts.pop_front();
        } else if detour.available() >= ENOUGH_FOR_A_DETOUR || detour.end().is_some() {
            self.set_limit(Limit {
                frame: cut.start,
                is_the_end: false,
            });
        }
    }

    fn set_limit(&mut self, limit: Limit) {
        self.track.set_limit(Some(limit));
        self.look_for_silence_again();
    }

    fn forget_detour(&mut self) {
        self.detour = None;
        self.track.set_limit(None);
        self.look_for_silence_again();
    }

    fn look_for_silence_again(&mut self) {
        if let Some(finder) = &mut self.silence {
            *finder = SilenceFinder::default();
        }
    }

    fn move_to_detour(&mut self) {
        if !self.track.is_at_limit() {
            return;
        }
        let Some(detour) = self.detour.take() else {
            return;
        };
        let left = mem::replace(&mut self.track, detour);
        self.blend = Blend::from_old_sound(left.sound_after_limit(Blend::FRAMES));
        self.following = None;
        self.cuts.pop_front();
        self.look_for_silence_again();
        self.places.push_back(Place {
            index: self.index,
            frame: self.track.next_frame(),
        });
    }

    fn prepare_following(&mut self) {
        if self.track.reaches_limit() {
            return;
        }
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
        self.track.end() == Some(End::Damaged)
            && self.following.is_none()
            && !self.track.reaches_limit()
    }

    fn move_to_following(&mut self) {
        let is_over = matches!(self.track.end(), Some(End::OfSource | End::Damaged));
        if !is_over || self.track.available() > 0 || self.track.reaches_limit() {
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
            let has_ended = self.track.end().is_some() || self.track.reaches_limit();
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
            self.prepare_detour();
            self.move_to_detour();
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
        let is_over = match self.track.limit() {
            Some(limit) if self.track.is_at_limit() => limit.is_the_end,
            _ => self.track.end() == Some(End::OfSong) && self.track.available() == 0,
        };
        is_over && self.again.is_empty()
    }
}
