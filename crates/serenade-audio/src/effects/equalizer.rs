use std::f64::consts::PI;

use serenade_core::effects::{BANDS, Curve};

use crate::{CHANNELS, RATE};

const COUNT: usize = BANDS.len();
const WIDTH: f64 = 1.414;
const GLIDE_FRAMES: usize = 16;
const GLIDE_PART: f64 = 0.016;
const CLOSE_ENOUGH_DB: f64 = 0.001;
const EXACT_ENOUGH_DB: f64 = 0.02;
const MOST_ROUNDS: usize = 200;
const INAUDIBLE: f64 = 1e-9;

#[derive(Clone, Copy, Default)]
struct Setting {
    preamp: f64,
    bells: [f64; COUNT],
}

#[derive(Clone, Copy, Default)]
struct Shape {
    held: f64,
    fed: f64,
    passed: f64,
    added: f64,
}

#[derive(Clone, Copy, Default)]
struct Bell {
    shape: Shape,
    change: Shape,
    memory: [[f64; 2]; CHANNELS],
}

pub struct Equalizer {
    wanted: Setting,
    now: Setting,
    amplification: f64,
    slopes: [f64; COUNT],
    bells: [Bell; COUNT],
    is_wanted: bool,
    is_moving: bool,
    is_active: bool,
}

impl Equalizer {
    pub fn new() -> Self {
        let slopes = BANDS.map(|hertz| slope(f64::from(hertz)));
        Self {
            wanted: Setting::default(),
            now: Setting::default(),
            amplification: 1.0,
            slopes,
            bells: slopes.map(|slope| Bell {
                shape: Shape::new(0.0, slope),
                ..Bell::default()
            }),
            is_wanted: false,
            is_moving: false,
            is_active: false,
        }
    }

    pub fn set(&mut self, curve: &Curve) {
        self.is_wanted = !curve.is_flat();
        self.wanted = Setting {
            preamp: f64::from(curve.preamp.get()),
            bells: bells_for(&curve.bands.map(|band| f64::from(band.get())), &self.slopes),
        };
        self.is_moving = true;
        self.is_active = true;
    }

    pub fn clear(&mut self) {
        for bell in &mut self.bells {
            bell.memory = Default::default();
        }
    }

    pub fn process(&mut self, sound: &mut [f32]) {
        if !self.is_active {
            return;
        }
        for some in sound.chunks_mut(GLIDE_FRAMES * CHANNELS) {
            if self.is_moving {
                let before = self.amplification;
                self.move_on(some.len() / CHANNELS);
                self.change_while_moving(some, before);
            } else {
                self.change(some);
            }
        }
        self.forget_inaudible();
        self.rest_if_flat();
    }

    fn move_on(&mut self, frames: usize) {
        let mut farthest = 0.0_f64;
        let mut glide = |now: &mut f64, wanted: f64| {
            *now += (wanted - *now) * GLIDE_PART;
            let distance = (wanted - *now).abs();
            if distance < CLOSE_ENOUGH_DB {
                *now = wanted;
            }
            farthest = farthest.max(distance);
        };
        glide(&mut self.now.preamp, self.wanted.preamp);
        for (now, wanted) in self.now.bells.iter_mut().zip(self.wanted.bells) {
            glide(now, wanted);
        }
        self.is_moving = farthest >= CLOSE_ENOUGH_DB;
        self.amplification = 10_f64.powf(self.now.preamp / 20.0);
        let settings = self.now.bells.iter().zip(&self.slopes);
        for (bell, (decibels, slope)) in self.bells.iter_mut().zip(settings) {
            bell.move_to(Shape::new(*decibels, *slope), frames);
        }
    }

    fn change(&mut self, sound: &mut [f32]) {
        for frame in sound.as_chunks_mut::<CHANNELS>().0 {
            self.change_frame(frame, self.amplification);
        }
    }

    fn change_while_moving(&mut self, sound: &mut [f32], before: f64) {
        let frames = sound.len() / CHANNELS;
        let step = (self.amplification - before) / frames as f64;
        for (at, frame) in sound.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
            for bell in &mut self.bells {
                bell.step();
            }
            self.change_frame(frame, before + step * (at + 1) as f64);
        }
    }

    fn change_frame(&mut self, frame: &mut [f32; CHANNELS], amplification: f64) {
        for (channel, sample) in frame.iter_mut().enumerate() {
            let mut value = f64::from(*sample) * amplification;
            for bell in &mut self.bells {
                value = bell.pass(value, channel);
            }
            *sample = value as f32;
        }
    }

    fn forget_inaudible(&mut self) {
        let memories = self.bells.iter_mut();
        for value in memories.flat_map(|bell| bell.memory.as_flattened_mut()) {
            if value.abs() < INAUDIBLE {
                *value = 0.0;
            }
        }
    }

    fn rest_if_flat(&mut self) {
        let is_silent = |bell: &Bell| bell.memory == [[0.0; 2]; CHANNELS];
        if !self.is_wanted && !self.is_moving && self.bells.iter().all(is_silent) {
            self.is_active = false;
        }
    }
}

impl Shape {
    fn new(decibels: f64, slope: f64) -> Self {
        let height = 10_f64.powf(decibels / 40.0);
        let damping = 1.0 / (WIDTH * height);
        let held = 1.0 / (1.0 + slope * (slope + damping));
        Self {
            held,
            fed: slope * held,
            passed: slope * slope * held,
            added: damping * (height * height - 1.0),
        }
    }

    fn with(self, other: Self, join: impl Fn(f64, f64) -> f64) -> Self {
        Self {
            held: join(self.held, other.held),
            fed: join(self.fed, other.fed),
            passed: join(self.passed, other.passed),
            added: join(self.added, other.added),
        }
    }
}

impl Bell {
    fn move_to(&mut self, shape: Shape, frames: usize) {
        let part = 1.0 / frames as f64;
        self.change = shape.with(self.shape, |to, from| (to - from) * part);
    }

    fn step(&mut self) {
        self.shape = self.shape.with(self.change, |now, change| now + change);
    }

    fn pass(&mut self, input: f64, channel: usize) -> f64 {
        let Shape {
            held,
            fed,
            passed,
            added,
        } = self.shape;
        let [first, second] = &mut self.memory[channel];
        let rest = input - *second;
        let band = held * *first + fed * rest;
        let low = *second + fed * *first + passed * rest;
        *first = 2.0 * band - *first;
        *second = 2.0 * low - *second;
        input + added * band
    }
}

fn slope(hertz: f64) -> f64 {
    (PI * hertz / f64::from(RATE)).tan()
}

fn bell_response(decibels: f64, distance: f64) -> f64 {
    let height = 10_f64.powf(decibels / 40.0);
    let square = distance * distance;
    let off_centre = (1.0 - square) * (1.0 - square);
    let above = off_centre + square * (height / WIDTH).powi(2);
    let below = off_centre + square / (height * WIDTH).powi(2);
    10.0 * (above / below).log10()
}

fn bells_for(wanted: &[f64; COUNT], slopes: &[f64; COUNT]) -> [f64; COUNT] {
    let mut bells = [0.0; COUNT];
    for _ in 0..MOST_ROUNDS {
        let mut worst = 0.0_f64;
        for centre in 0..COUNT {
            let responses = bells.iter().zip(slopes);
            let total: f64 = responses
                .map(|(bell, slope)| bell_response(*bell, slopes[centre] / slope))
                .sum();
            let missing = wanted[centre] - total;
            bells[centre] += missing;
            worst = worst.max(missing.abs());
        }
        if worst < EXACT_ENOUGH_DB {
            break;
        }
    }
    bells
}

#[cfg(test)]
mod tests {
    use serenade_core::effects::{Decibels, Preset};

    use super::*;

    const SETTLED: usize = 48_000;

    fn curve(preamp: f32, bands: [f32; COUNT]) -> Curve {
        Curve {
            preamp: Decibels::from(preamp),
            bands: bands.map(Decibels::from),
        }
    }

    fn settled(curve: &Curve) -> Equalizer {
        let mut equalizer = Equalizer::new();
        equalizer.set(curve);
        equalizer.process(&mut vec![0.0; SETTLED * CHANNELS]);
        equalizer
    }

    fn response_db(curve: &Curve, hertz: f64) -> f64 {
        let mut impulse = vec![0.0; 2 * SETTLED * CHANNELS];
        impulse[0] = 1.0;
        settled(curve).process(&mut impulse);
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (frame, sample) in impulse.iter().step_by(CHANNELS).enumerate() {
            let angle = 2.0 * PI * hertz * frame as f64 / f64::from(RATE);
            real += f64::from(*sample) * angle.cos();
            imaginary += f64::from(*sample) * angle.sin();
        }
        10.0 * (real * real + imaginary * imaginary).log10()
    }

    #[test]
    fn every_band_is_as_loud_as_its_slider_says() {
        let zigzag = std::array::from_fn(|band| if band % 2 == 0 { 12.0 } else { -12.0 });
        let one_band = std::array::from_fn(|band| if band == 4 { 12.0 } else { 0.0 });
        let curves = [
            curve(0.0, [12.0; COUNT]),
            curve(-12.0, [-12.0; COUNT]),
            curve(3.0, zigzag),
            curve(0.0, one_band),
            Preset::Rock.curve(),
            Preset::SmallSpeakers.curve(),
        ];
        for curve in curves {
            for (hertz, wanted) in BANDS.into_iter().zip(curve.bands) {
                let wanted = f64::from(wanted.get() + curve.preamp.get());
                let measured = response_db(&curve, f64::from(hertz));
                let is_right = (measured - wanted).abs() < 0.5;
                assert!(is_right, "{hertz} Hz: {measured:.2} instead of {wanted}");
            }
        }
    }

    #[test]
    fn a_flat_curve_changes_nothing_and_rests() {
        let sound: Vec<f32> = (0..9_600).map(|at| (at as f32 * 0.1).sin()).collect();
        let mut equalizer = settled(&Preset::Rock.curve());
        equalizer.process(&mut sound.clone());
        equalizer.set(&Curve::default());
        equalizer.process(&mut sound.clone());
        equalizer.process(&mut vec![0.0; 2 * SETTLED * CHANNELS]);
        assert!(!equalizer.is_active);
        let mut same = sound.clone();
        equalizer.process(&mut same);
        assert!(same == sound);
    }

    #[test]
    fn dragging_every_slider_makes_no_crackle() {
        const TONE: f64 = 1_000.0;
        let turn = 2.0 * PI * TONE / f64::from(RATE);
        let mut sound: Vec<f32> = (0..4 * SETTLED)
            .flat_map(|frame| [(0.2 * (frame as f64 * turn).sin()) as f32; CHANNELS])
            .collect();
        let mut equalizer = Equalizer::new();
        for (drag, some) in sound.chunks_mut(800 * CHANNELS).enumerate() {
            let height = (drag % 32).abs_diff(16) as f32 * 1.5 - 12.0;
            equalizer.set(&curve(height, [height; COUNT]));
            equalizer.process(some);
        }
        let left: Vec<f64> = sound
            .iter()
            .step_by(CHANNELS)
            .map(|s| f64::from(*s))
            .collect();
        let bend = |three: &[f64]| (three[0] - 2.0 * turn.cos() * three[1] + three[2]).abs();
        let crackle = left.windows(3).map(bend).fold(0.0, f64::max);
        assert!(crackle < 0.003, "{crackle}");
    }
}
