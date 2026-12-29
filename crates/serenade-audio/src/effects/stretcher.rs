use std::collections::VecDeque;

use serenade_core::effects::Tune;
use timestretch::{
    Parameters, PitchRatio, PreparedSession, ProcessStatus, SessionConfig, SessionResult,
    StreamSession, TempoRate,
};

use crate::{CHANNELS, RATE};

const FRAMES_UNTIL_HEARD: u64 = 2_048;

pub trait Sound {
    fn readable(&mut self) -> usize;
    fn read(&mut self, out: &mut [f32]);
    fn is_at_end(&self) -> bool;
}

pub struct Stretcher {
    session: StreamSession,
    read: u64,
    place: f64,
    rate: f64,
    coming_rates: VecDeque<(u64, f64)>,
    waiting: Option<Parameters>,
    is_changing: bool,
    changes: u64,
    supplied: VecDeque<f32>,
    supplied_from: u64,
    chunk: Vec<f32>,
}

impl Stretcher {
    pub fn new(tune: Tune) -> SessionResult<Self> {
        let config = SessionConfig {
            source_sample_rate: RATE,
            output_sample_rate: RATE,
            channels: CHANNELS,
            parameters: parameters_for(tune)?,
            max_inflight_frames: 1 << 16,
            ..SessionConfig::default()
        };
        let session = PreparedSession::new(config)?.activate();
        Ok(Self {
            rate: session.applied_parameters().tempo(),
            session,
            read: 0,
            place: 0.0,
            coming_rates: VecDeque::new(),
            waiting: None,
            is_changing: false,
            changes: 0,
            supplied: VecDeque::new(),
            supplied_from: 0,
            chunk: Vec::new(),
        })
    }

    pub fn set_tune(&mut self, tune: Tune) -> SessionResult<()> {
        self.waiting = Some(parameters_for(tune)?);
        self.ask_for_change()
    }

    pub fn place(&self) -> f64 {
        self.place
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn available(&mut self, wanted: usize, source: &mut impl Sound) -> SessionResult<usize> {
        while self.session.output_ready() < wanted && !self.session.rendered_finished() {
            match self.session.advance(1).status {
                ProcessStatus::NeedSource if self.supply(source)? => {}
                ProcessStatus::NeedSource => break,
                ProcessStatus::Priming | ProcessStatus::Progress => {}
                ProcessStatus::Fault => {
                    return self.session.fault().map_or(Ok(0), Err);
                }
                _ => break,
            }
            self.note_changes()?;
        }
        Ok(self.session.output_ready().min(wanted))
    }

    pub fn is_at_end(&self) -> bool {
        self.session.finished()
    }

    pub fn read(&mut self, out: &mut [f32]) -> SessionResult<()> {
        let stamp = self.session.read_output(out)?;
        self.session.acknowledge(stamp.consumed(stamp.frames)?)?;
        self.move_on(stamp.frames as u64);
        let passed = (self.place as u64).saturating_sub(self.supplied_from);
        let passed = (passed as usize * CHANNELS).min(self.supplied.len());
        self.supplied.drain(..passed);
        self.supplied_from += (passed / CHANNELS) as u64;
        Ok(())
    }

    pub fn unheard_source(&self) -> VecDeque<f32> {
        self.supplied.clone()
    }

    fn move_on(&mut self, frames: u64) {
        let end = self.read + frames;
        while let Some((at, rate)) = self.coming_rates.pop_front_if(|(at, _)| *at < end) {
            self.place += at.saturating_sub(self.read) as f64 * self.rate;
            self.read = self.read.max(at);
            self.rate = rate;
        }
        self.place += (end - self.read) as f64 * self.rate;
        self.read = end;
    }

    fn supply(&mut self, source: &mut impl Sound) -> SessionResult<bool> {
        let Some(request) = self.session.source_request() else {
            return Ok(false);
        };
        if source.is_at_end() {
            self.session.finish_input()?;
            return Ok(true);
        }
        let frames = source.readable().min(request.frames);
        if frames == 0 {
            return Ok(false);
        }
        self.chunk.resize(frames * CHANNELS, 0.0);
        source.read(&mut self.chunk);
        self.session.supply(request, &self.chunk)?;
        self.supplied.extend(&self.chunk);
        Ok(true)
    }

    fn ask_for_change(&mut self) -> SessionResult<()> {
        if !self.is_changing
            && let Some(parameters) = self.waiting.take()
        {
            self.changes += 1;
            let at = self.session.commit_horizon();
            self.session.schedule(self.changes, at, parameters)?;
            self.is_changing = true;
        }
        Ok(())
    }

    fn note_changes(&mut self) -> SessionResult<()> {
        while let Some(applied) = self.session.next_applied() {
            let heard_at = applied.applied_at + FRAMES_UNTIL_HEARD;
            self.coming_rates.push_back((heard_at, applied.tempo()));
            self.is_changing = false;
        }
        self.ask_for_change()
    }
}

fn parameters_for(tune: Tune) -> SessionResult<Parameters> {
    Ok(Parameters {
        tempo: TempoRate::new(tune.speed.factor())?,
        pitch: PitchRatio::from_semitones(f64::from(tune.pitch.semitones()))?,
        ..Parameters::default()
    })
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use serenade_core::effects::{Pitch, Speed};

    use super::*;

    const BLOCK: usize = 480;

    struct Tape {
        sound: Vec<f32>,
        read: usize,
    }

    impl Tape {
        fn new(frames: usize, sample: impl Fn(usize) -> f64) -> Self {
            let sound = (0..frames).flat_map(|frame| [sample(frame) as f32; CHANNELS]);
            Self {
                sound: sound.collect(),
                read: 0,
            }
        }

        fn tone(frames: usize, hertz: f64) -> Self {
            Self::new(frames, |frame| 0.5 * turn(frame, hertz).sin())
        }
    }

    impl Sound for Tape {
        fn readable(&mut self) -> usize {
            (self.sound.len() - self.read) / CHANNELS
        }

        fn read(&mut self, out: &mut [f32]) {
            let end = self.read + out.len();
            out.copy_from_slice(&self.sound[self.read..end]);
            self.read = end;
        }

        fn is_at_end(&self) -> bool {
            self.read == self.sound.len()
        }
    }

    #[derive(Default)]
    struct Heard {
        sound: Vec<f32>,
        places: Vec<f64>,
    }

    fn turn(frame: usize, hertz: f64) -> f64 {
        frame as f64 * hertz * TAU / f64::from(RATE)
    }

    fn tune(percent: u16, semitones: i8) -> Tune {
        Tune {
            speed: Speed::from_percent(percent),
            pitch: Pitch::from_semitones(semitones),
        }
    }

    fn play(stretcher: &mut Stretcher, tape: &mut Tape, blocks: usize) -> Heard {
        let mut heard = Heard {
            sound: Vec::new(),
            places: Vec::new(),
        };
        let mut block = [0.0; BLOCK * CHANNELS];
        for _ in 0..blocks {
            let frames = stretcher.available(BLOCK, tape).unwrap();
            if frames == 0 {
                break;
            }
            heard.places.push(stretcher.place());
            stretcher.read(&mut block[..frames * CHANNELS]).unwrap();
            let left = block[..frames * CHANNELS].iter().step_by(CHANNELS);
            heard.sound.extend(left);
        }
        heard
    }

    fn hertz_of(sound: &[f32]) -> f64 {
        let rising: Vec<f64> = sound
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
            .map(|(at, pair)| at as f64 + f64::from(-pair[0] / (pair[1] - pair[0])))
            .collect();
        let turns = rising.len() - 1;
        turns as f64 * f64::from(RATE) / (rising[turns] - rising[0])
    }

    #[test]
    fn the_pitch_stays_at_every_speed_and_moves_only_when_asked() {
        for (percent, semitones, wanted) in [
            (50, 0, 1_000.0),
            (125, 0, 1_000.0),
            (200, 0, 1_000.0),
            (100, 12, 2_000.0),
            (200, -12, 500.0),
        ] {
            let mut tape = Tape::tone(6 * RATE as usize, 1_000.0);
            let mut stretcher = Stretcher::new(tune(percent, semitones)).unwrap();
            let heard = play(&mut stretcher, &mut tape, usize::MAX);
            let expected = 6.0 * f64::from(RATE) * 100.0 / f64::from(percent);
            assert!((heard.sound.len() as f64 - expected).abs() < 480.0);
            assert!(stretcher.is_at_end());
            let middle = &heard.sound[heard.sound.len() / 4..heard.sound.len() * 3 / 4];
            let measured = hertz_of(middle);
            assert!((measured - wanted).abs() < 1.0, "{percent} %: {measured}");
        }
    }

    #[test]
    fn the_place_belongs_to_the_sound_that_is_heard() {
        let every = RATE as usize;
        let click = |frame: usize| {
            let since = frame % every;
            if since < 240 && frame >= every {
                0.8 * turn(since, 2_000.0).sin()
            } else {
                0.0
            }
        };
        for speeds in [[50, 50, 50], [200, 200, 200], [50, 200, 50], [80, 150, 100]] {
            let mut tape = Tape::new(24 * every, click);
            let mut stretcher = Stretcher::new(tune(speeds[0], 0)).unwrap();
            let mut heard = Heard::default();
            for percent in speeds {
                stretcher.set_tune(tune(percent, 0)).unwrap();
                let some = play(&mut stretcher, &mut tape, 400);
                heard.sound.extend(some.sound);
                heard.places.extend(some.places);
            }
            let mut last = 0;
            for (at, sample) in heard.sound.iter().enumerate() {
                if sample.abs() < 0.2 || (last > 0 && at - last < BLOCK * 10) {
                    continue;
                }
                last = at;
                let place = &heard.places[at / BLOCK..];
                let Some(next) = place.get(1) else {
                    break;
                };
                let part = (at % BLOCK) as f64 / BLOCK as f64;
                let place = place[0] + (next - place[0]) * part;
                let nearest = (place / every as f64).round() * every as f64;
                let late = (place - nearest) / f64::from(RATE) * 1_000.0;
                assert!(late.abs() < 10.0, "{speeds:?}: {late:.1} ms");
            }
        }
    }

    #[test]
    fn a_new_speed_is_heard_soon_and_without_a_click() {
        let mut tape = Tape::tone(20 * RATE as usize, 220.0);
        let mut stretcher = Stretcher::new(tune(50, 0)).unwrap();
        let mut sound = play(&mut stretcher, &mut tape, 100).sound;
        for (percent, semitones) in [(200, 0), (50, 12), (200, -12), (75, 3)] {
            stretcher.set_tune(tune(percent, semitones)).unwrap();
            let some = play(&mut stretcher, &mut tape, 12);
            assert!((stretcher.rate() - f64::from(percent) / 100.0).abs() < 1e-3);
            sound.extend(some.sound);
            sound.extend(play(&mut stretcher, &mut tape, 60).sound);
        }
        let steepest = 0.5 * turn(1, 440.0) as f32;
        let step = sound.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        let step = step.fold(0.0, f32::max);
        assert!(step < 1.6 * steepest, "{step} {steepest}");
    }

    #[test]
    fn a_hundred_quick_changes_end_at_the_last_one() {
        let mut tape = Tape::tone(20 * RATE as usize, 220.0);
        let mut stretcher = Stretcher::new(tune(50, 0)).unwrap();
        for percent in 60..160 {
            stretcher.set_tune(tune(percent, 0)).unwrap();
        }
        play(&mut stretcher, &mut tape, 30);
        assert!((stretcher.rate() - 1.59).abs() < 1e-3);
    }
}
