use std::{f64::consts::TAU, fs, path::PathBuf};

pub const FRAMES_IN_A: usize = 150_123;
pub const FRAMES_IN_BOTH: usize = 432_000;

const RATE: f64 = 48_000.0;
const LOUDNESS: f64 = 0.25;
const LEFT: f64 = 440.0;
const RIGHT: f64 = 660.0;

pub fn tone(file: &str) -> Vec<u8> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tones");
    fs::read(folder.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
}

pub fn perfect_tone(from_frame: usize, frames: usize) -> Vec<f32> {
    (from_frame..from_frame + frames)
        .flat_map(|frame| {
            [LEFT, RIGHT].map(|pitch| {
                let turn = frame as f64 * pitch / RATE;
                (LOUDNESS * (turn * TAU).sin()) as f32
            })
        })
        .collect()
}

pub fn noise_db(sound: &[f32], wanted: &[f32]) -> f64 {
    let power = |of: &mut dyn Iterator<Item = f64>| of.map(|s| s * s).sum::<f64>();
    let noise = power(&mut sound.iter().zip(wanted).map(|(a, b)| f64::from(a - b)));
    let signal = power(&mut wanted.iter().map(|s| f64::from(*s)));
    10.0 * (noise / signal).log10()
}
