use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::{CHANNELS, RATE};

const FADE: usize = RATE as usize / 100;
const ENOUGH_TO_START: usize = RATE as usize / 10;
const QUEUE: usize = RATE as usize * 12 / 100;
const BEATS: usize = 64;
const LONGEST_GUESS: Duration = Duration::from_millis(50);

struct Controls {
    volume: AtomicU32,
    playing: AtomicBool,
    complete: AtomicBool,
    starving: AtomicBool,
    jump: AtomicU64,
}

#[derive(Clone, Copy)]
struct Beat {
    heard: u64,
    at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Sharp,
    Soft,
}

pub struct Feed {
    sound: Producer<f32>,
    beats: Consumer<Beat>,
    controls: Arc<Controls>,
    written: u64,
    beat: Option<Beat>,
}

pub struct Speaker {
    sound: Consumer<f32>,
    beats: Producer<Beat>,
    controls: Arc<Controls>,
    read: u64,
    heard: u64,
    silence_after: u64,
    last_jump: u64,
    is_waiting: bool,
    gate: usize,
    volume: f32,
}

pub fn feed_and_speaker() -> (Feed, Speaker) {
    let (sound_in, sound_out) = RingBuffer::new(QUEUE * CHANNELS);
    let (beats_in, beats_out) = RingBuffer::new(BEATS);
    let controls = Arc::new(Controls {
        volume: AtomicU32::new(1.0_f32.to_bits()),
        playing: AtomicBool::new(false),
        complete: AtomicBool::new(false),
        starving: AtomicBool::new(true),
        jump: AtomicU64::new(0),
    });
    let feed = Feed {
        sound: sound_in,
        beats: beats_out,
        controls: controls.clone(),
        written: 0,
        beat: None,
    };
    let speaker = Speaker {
        sound: sound_out,
        beats: beats_in,
        controls,
        read: 0,
        heard: 0,
        silence_after: 0,
        last_jump: 0,
        is_waiting: true,
        gate: FADE,
        volume: 1.0,
    };
    (feed, speaker)
}

impl Feed {
    pub fn room(&self) -> usize {
        self.sound.slots() / CHANNELS
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    pub fn write(&mut self, sound: &[f32]) {
        let (pushed, _) = self.sound.push_partial_slice(sound);
        self.written += (pushed.len() / CHANNELS) as u64;
    }

    pub fn jump(&mut self, entry: Entry) {
        let jump = self.written << 1 | u64::from(entry == Entry::Sharp);
        self.controls.jump.store(jump, Ordering::Release);
        self.set_complete(false);
    }

    pub fn set_complete(&self, complete: bool) {
        self.controls.complete.store(complete, Ordering::Release);
    }

    pub fn set_playing(&self, playing: bool) {
        self.controls.playing.store(playing, Ordering::Release);
    }

    pub fn set_volume(&self, gain: f32) {
        self.controls
            .volume
            .store(gain.to_bits(), Ordering::Release);
    }

    pub fn is_drained(&self) -> bool {
        self.room() == QUEUE
    }

    pub fn is_starving(&self) -> bool {
        self.controls.starving.load(Ordering::Acquire)
    }

    pub fn heard(&mut self) -> u64 {
        while let Ok(beat) = self.beats.pop() {
            self.beat = Some(beat);
        }
        let Some(beat) = self.beat else {
            return 0;
        };
        let is_moving = self.controls.playing.load(Ordering::Acquire) && !self.is_starving();
        let since = if is_moving {
            beat.at.elapsed().min(LONGEST_GUESS)
        } else {
            Duration::ZERO
        };
        let ahead = since.as_micros() as u64 * u64::from(RATE) / 1_000_000;
        let waiting = (QUEUE - self.room()) as u64;
        (beat.heard + ahead).min(self.written - waiting)
    }
}

impl Speaker {
    pub fn fill(&mut self, out: &mut [f32], queued_frames: u64) {
        self.report(queued_frames);
        let frames = out.len() / CHANNELS;
        let mut done = 0;
        while done < frames {
            let played = self.play_some(&mut out[done * CHANNELS..]);
            if played == 0 && self.is_silent_now() {
                break;
            }
            done += played;
        }
        out[done * CHANNELS..].fill(0.0);
        self.silence_after = if done == frames {
            0
        } else if done > 0 {
            (frames - done) as u64
        } else {
            self.silence_after + frames as u64
        };
        let starving = self.is_waiting && self.controls.playing.load(Ordering::Acquire);
        self.controls.starving.store(starving, Ordering::Release);
    }

    pub fn is_resting(&self, queued_frames: u64) -> bool {
        let playing = self.controls.playing.load(Ordering::Acquire);
        !playing && self.is_waiting && self.silence_after >= queued_frames
    }

    pub fn is_ready(&self, frames: usize) -> bool {
        let needed = if self.is_waiting {
            ENOUGH_TO_START
        } else {
            frames + FADE
        };
        self.available() >= needed
            || self.jump_asked().is_some()
            || self.controls.complete.load(Ordering::Acquire)
            || !self.controls.playing.load(Ordering::Acquire)
    }

    fn available(&self) -> usize {
        self.sound.slots() / CHANNELS
    }

    fn wanted_volume(&self) -> f32 {
        f32::from_bits(self.controls.volume.load(Ordering::Acquire))
    }

    fn jump_asked(&self) -> Option<u64> {
        let jump = self.controls.jump.load(Ordering::Acquire);
        (jump != self.last_jump).then_some(jump)
    }

    fn is_silent_now(&self) -> bool {
        if self.jump_asked().is_some() {
            return false;
        }
        if self.is_waiting {
            return !self.may_start();
        }
        self.available() == 0 && self.controls.complete.load(Ordering::Acquire)
    }

    fn may_start(&self) -> bool {
        let complete = self.controls.complete.load(Ordering::Acquire);
        let needed = if complete { 1 } else { ENOUGH_TO_START };
        self.controls.playing.load(Ordering::Acquire) && self.available() >= needed
    }

    fn play_some(&mut self, out: &mut [f32]) -> usize {
        let jump = self.jump_asked();
        if self.is_waiting {
            if let Some(jump) = jump {
                self.jump_to(jump);
            }
            self.volume = self.wanted_volume();
            self.is_waiting = !self.may_start();
            return 0;
        }
        let complete = self.controls.complete.load(Ordering::Acquire);
        let available = self.available();
        let runs_out = !complete && available <= FADE;
        let leaving = jump.is_some() || runs_out || !self.controls.playing.load(Ordering::Acquire);
        if leaving && (self.gate == 0 || available == 0) {
            self.gate = 0;
            self.is_waiting = true;
            return 0;
        }
        let longest = match self.gate {
            gate if leaving => gate,
            FADE if complete => available,
            FADE => available - FADE,
            gate => FADE - gate,
        };
        let frames = longest.min(available).min(out.len() / CHANNELS);
        self.play(&mut out[..frames * CHANNELS], leaving)
    }

    fn jump_to(&mut self, jump: u64) {
        let target = jump >> 1;
        let skipped = target.saturating_sub(self.read) as usize * CHANNELS;
        if let Ok(chunk) = self.sound.read_chunk(skipped) {
            chunk.commit_all();
            self.read = target;
        }
        self.last_jump = jump;
        self.gate = if jump & 1 == 1 { FADE } else { 0 };
    }

    fn play(&mut self, out: &mut [f32], leaving: bool) -> usize {
        if self.sound.pop_entire_slice(out).is_err() {
            return 0;
        }
        let wanted = self.wanted_volume();
        let step = 1.0 / FADE as f32;
        for frame in out.as_chunks_mut::<CHANNELS>().0 {
            self.volume += (wanted - self.volume).clamp(-step, step);
            self.gate = if leaving {
                self.gate.saturating_sub(1)
            } else {
                (self.gate + 1).min(FADE)
            };
            let gain = self.volume * (self.gate as f32 / FADE as f32);
            frame.iter_mut().for_each(|sample| *sample *= gain);
        }
        let frames = out.len() / CHANNELS;
        self.read += frames as u64;
        frames
    }

    fn report(&mut self, queued_frames: u64) {
        let sound_queued = queued_frames.saturating_sub(self.silence_after);
        self.heard = self.heard.max(self.read.saturating_sub(sound_queued));
        let beat = Beat {
            heard: self.heard,
            at: Instant::now(),
        };
        let _ = self.beats.push(beat);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: usize = 480;

    fn numbered(from: usize, frames: usize) -> Vec<f32> {
        (from..from + frames)
            .flat_map(|frame| [frame as f32, -(frame as f32)])
            .collect()
    }

    fn steady(frames: usize) -> Vec<f32> {
        vec![0.5; frames * CHANNELS]
    }

    fn take(speaker: &mut Speaker, blocks: usize) -> Vec<f32> {
        let mut out = vec![9.0; blocks * BLOCK * CHANNELS];
        for block in out.chunks_mut(BLOCK * CHANNELS) {
            speaker.fill(block, 0);
        }
        out
    }

    fn biggest_step(sound: &[f32]) -> f32 {
        let left: Vec<f32> = sound.iter().step_by(CHANNELS).copied().collect();
        let steps = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        steps.fold(0.0, f32::max)
    }

    #[test]
    fn sound_passes_unchanged_and_starts_sharp() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&numbered(1, 5_000));
        assert_eq!(take(&mut speaker, 1), numbered(1, BLOCK));
        feed.set_complete(true);
        let rest = take(&mut speaker, 10);
        assert_eq!(rest[..4_520 * CHANNELS], numbered(481, 4_520));
        assert!(rest[4_520 * CHANNELS..].iter().all(|sample| *sample == 0.0));
        assert_eq!(speaker.read, 5_000);
    }

    #[test]
    fn nothing_starts_without_enough_sound() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&steady(ENOUGH_TO_START - 1));
        assert!(take(&mut speaker, 3).iter().all(|sample| *sample == 0.0));
        assert!(feed.is_starving());
        feed.write(&steady(1));
        assert_eq!(take(&mut speaker, 1), steady(BLOCK));
        assert!(!feed.is_starving());
    }

    #[test]
    fn pause_and_resume_fade_without_losing_a_frame() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&steady(QUEUE));
        take(&mut speaker, 1);
        feed.set_playing(false);
        let fade = take(&mut speaker, 3);
        assert!(biggest_step(&fade) < 0.002);
        assert_eq!(fade.last(), Some(&0.0));
        assert_eq!(speaker.read, 2 * BLOCK as u64);
        assert!(speaker.is_resting(BLOCK as u64));
        feed.write(&steady(QUEUE));
        feed.set_playing(true);
        let back = take(&mut speaker, 3);
        assert!(biggest_step(&back) < 0.002);
        assert_eq!(back.last(), Some(&0.5));
    }

    #[test]
    fn a_shortage_fades_out_and_waits_for_enough() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&steady(5_000));
        let sound = take(&mut speaker, 12);
        assert!(biggest_step(&sound) < 0.002);
        assert!(feed.is_starving());
        assert_eq!(speaker.read, 5_000);
        feed.write(&steady(1_000));
        assert!(take(&mut speaker, 1).iter().all(|sample| *sample == 0.0));
        feed.write(&steady(4_500));
        assert!(biggest_step(&take(&mut speaker, 4)) < 0.002);
        assert!(!feed.is_starving());
    }

    #[test]
    fn a_jump_drops_the_old_sound() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&steady(QUEUE));
        take(&mut speaker, 1);
        feed.jump(Entry::Sharp);
        let fade = take(&mut speaker, 1);
        assert!(biggest_step(&fade) < 0.002 && fade[fade.len() - 1] == 0.0);
        take(&mut speaker, 1);
        assert_eq!(speaker.read, QUEUE as u64);
        feed.write(&numbered(7, ENOUGH_TO_START));
        assert_eq!(take(&mut speaker, 1), numbered(7, BLOCK));
    }

    #[test]
    fn volume_changes_do_not_click() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&steady(QUEUE));
        take(&mut speaker, 1);
        feed.set_volume(0.0);
        let down = take(&mut speaker, 2);
        feed.set_volume(1.0);
        let up = take(&mut speaker, 2);
        assert!(biggest_step(&[down.as_slice(), &up].concat()) < 0.002);
        assert!(down.last().is_some_and(|last| last.abs() < 1e-6));
        assert!(up.last().is_some_and(|last| (last - 0.5).abs() < 1e-6));
    }

    #[test]
    fn the_heard_frame_counts_only_what_left_the_device() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&steady(QUEUE));
        let mut block = steady(BLOCK);
        speaker.fill(&mut block, 0);
        speaker.fill(&mut block, 400);
        feed.set_playing(false);
        assert_eq!(feed.heard(), 80);
        speaker.fill(&mut block, 960);
        speaker.fill(&mut block, 960);
        speaker.fill(&mut block, 960);
        assert_eq!(feed.heard(), 960);
    }

    #[test]
    fn a_guess_never_goes_past_what_the_device_took() {
        let (mut feed, mut speaker) = feed_and_speaker();
        feed.set_playing(true);
        feed.write(&steady(QUEUE));
        take(&mut speaker, 1);
        std::thread::sleep(LONGEST_GUESS);
        assert_eq!(feed.heard(), BLOCK as u64);
    }
}
