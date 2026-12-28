use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, Thread},
    time::Duration,
};

use rtrb::{Consumer, Producer, RingBuffer};
use serenade_core::stream::Codec;

use crate::{
    CHANNELS, RATE,
    decode::{Decoder, End},
    source::{Pieces, Stop},
    speaker::Entry,
};

const AHEAD: usize = RATE as usize * 5;
const FADE: usize = RATE as usize / 100;
const LONGEST_NAP: Duration = Duration::from_secs(1);

pub struct Source {
    pub pieces: Pieces,
    pub codec: Codec,
}

impl Drop for Source {
    fn drop(&mut self) {
        self.pieces.close();
    }
}

#[derive(Default)]
struct Progress {
    made: AtomicU64,
    end: OnceLock<End>,
}

pub struct Track {
    source: Arc<Source>,
    sound: Consumer<f32>,
    progress: Arc<Progress>,
    stop: Stop,
    decoder: Option<Thread>,
    start: u64,
    fade_in_left: usize,
}

impl Track {
    pub fn start(source: Arc<Source>, start: u64, entry: Entry) -> Self {
        let (sound_in, sound) = RingBuffer::new(AHEAD * CHANNELS);
        let progress = Arc::new(Progress::default());
        let stop = Stop::default();
        let job = Job {
            pieces: source.pieces.clone(),
            codec: source.codec,
            start,
            stop: stop.clone(),
            progress: progress.clone(),
            sound: sound_in,
        };
        let thread = thread::Builder::new().name("serenade-decode".to_owned());
        let decoder = thread.spawn(move || job.run()).ok();
        if decoder.is_none() {
            let _ = progress.end.set(End::Damaged);
        }
        Self {
            source,
            sound,
            progress,
            stop,
            decoder: decoder.map(|handle| handle.thread().clone()),
            start,
            fade_in_left: if entry == Entry::Soft { FADE } else { 0 },
        }
    }

    pub fn available(&self) -> usize {
        self.sound.slots() / CHANNELS
    }

    pub fn end(&self) -> Option<End> {
        self.progress.end.get().copied()
    }

    pub fn end_frame(&self) -> u64 {
        self.start + self.progress.made.load(Ordering::Acquire)
    }

    pub fn read(&mut self, out: &mut [f32]) {
        let frames_left = match self.end() {
            Some(End::OfSource | End::Damaged) => self.available(),
            _ => usize::MAX,
        };
        if self.sound.pop_entire_slice(out).is_err() {
            out.fill(0.0);
        }
        if frames_left < FADE + out.len() / CHANNELS || self.fade_in_left > 0 {
            self.fade(out, frames_left);
        }
        if let Some(decoder) = &self.decoder {
            decoder.unpark();
        }
    }

    fn fade(&mut self, out: &mut [f32], frames_left: usize) {
        for (at, frame) in out.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
            let to_the_end = frames_left.saturating_sub(at + 1).min(FADE);
            let from_the_start = FADE - self.fade_in_left;
            self.fade_in_left = self.fade_in_left.saturating_sub(1);
            let gain = to_the_end.min(from_the_start) as f32 / FADE as f32;
            frame.iter_mut().for_each(|sample| *sample *= gain);
        }
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        self.source.pieces.stop(&self.stop);
        if let Some(decoder) = &self.decoder {
            decoder.unpark();
        }
    }
}

struct Job {
    pieces: Pieces,
    codec: Codec,
    start: u64,
    stop: Stop,
    progress: Arc<Progress>,
    sound: Producer<f32>,
}

impl Job {
    fn run(mut self) {
        let end = match Decoder::open(&self.pieces, self.codec, self.start, &self.stop) {
            Ok(decoder) => self.decode(decoder),
            Err(end) => end,
        };
        let _ = self.progress.end.set(end);
    }

    fn decode(&mut self, mut decoder: Decoder) -> End {
        let mut some = Vec::new();
        loop {
            if let Err(end) = decoder.read(&mut some) {
                return end;
            }
            if !self.hand_over(&some) {
                return End::Stopped;
            }
        }
    }

    fn hand_over(&mut self, mut sound: &[f32]) -> bool {
        loop {
            let (_, rest) = self.sound.push_partial_slice(sound);
            let made = (sound.len() - rest.len()) / CHANNELS;
            self.progress.made.fetch_add(made as u64, Ordering::Release);
            if rest.is_empty() {
                return true;
            }
            if self.stop.is_set() {
                return false;
            }
            sound = rest;
            thread::park_timeout(LONGEST_NAP);
        }
    }
}
