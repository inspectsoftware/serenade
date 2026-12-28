use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler, ResamplerConstructionError};

use crate::{CHANNELS, RATE};

const BLOCK_WITH_WHOLE_FRAME_DELAY: usize = 1_176;

pub struct Resample {
    inner: Fft<f32>,
    rate: u32,
    waiting: Vec<f32>,
    block: Vec<f32>,
    delay_left: usize,
    frames_in: u64,
    frames_out: u64,
}

impl Resample {
    pub fn from_rate(rate: u32) -> Result<Self, ResamplerConstructionError> {
        let (from, to) = (rate as usize, RATE as usize);
        let inner = Fft::new(
            from,
            to,
            BLOCK_WITH_WHOLE_FRAME_DELAY,
            CHANNELS,
            FixedSync::Both,
        )?;
        Ok(Self {
            block: vec![0.0; inner.output_frames_max() * CHANNELS],
            delay_left: inner.output_delay(),
            inner,
            rate,
            waiting: Vec::new(),
            frames_in: 0,
            frames_out: 0,
        })
    }

    pub fn push(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        self.frames_in += (sound.len() / CHANNELS) as u64;
        self.waiting.extend_from_slice(sound);
        while self.waiting.len() >= self.inner.input_frames_next() * CHANNELS {
            self.convert_block(None, out);
        }
    }

    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let wanted = self.frames_in * u64::from(RATE) / u64::from(self.rate);
        while self.frames_out < wanted {
            let frames = self.waiting.len() / CHANNELS;
            let before = self.frames_out;
            self.waiting
                .resize(self.inner.input_frames_next() * CHANNELS, 0.0);
            self.convert_block(Some(frames), out);
            if self.frames_out == before && frames == 0 && self.delay_left == 0 {
                return;
            }
        }
        let surplus = (self.frames_out - wanted) as usize * CHANNELS;
        out.truncate(out.len() - surplus.min(out.len()));
        self.frames_out = wanted;
    }

    fn convert_block(&mut self, partial_len: Option<usize>, out: &mut Vec<f32>) {
        let frames_in = self.inner.input_frames_next();
        let room = self.block.len() / CHANNELS;
        let used = &self.waiting[..frames_in * CHANNELS];
        let how = Indexing {
            input_offset: 0,
            output_offset: 0,
            partial_len,
            active_channels_mask: None,
        };
        let converted = InterleavedSlice::new(used, CHANNELS, frames_in)
            .ok()
            .zip(InterleavedSlice::new_mut(&mut self.block, CHANNELS, room).ok())
            .and_then(|(from, mut to)| {
                self.inner
                    .process_into_buffer(&from, &mut to, Some(&how))
                    .ok()
            });
        self.waiting.drain(..frames_in * CHANNELS);
        let (_, made) = converted.unwrap_or_default();
        let late = self.delay_left.min(made);
        self.delay_left -= late;
        out.extend_from_slice(&self.block[late * CHANNELS..made * CHANNELS]);
        self.frames_out += (made - late) as u64;
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use serenade_testkit::noise_db;

    use super::*;

    fn tone(rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|frame| {
                let turn = frame as f64 * 440.0 / f64::from(rate);
                [0.5 * (turn * TAU).sin() as f32; CHANNELS]
            })
            .collect()
    }

    #[test]
    fn length_pitch_and_position_stay_right() {
        let mut out = Vec::new();
        let mut resample = Resample::from_rate(44_100).unwrap();
        for part in tone(44_100, 100_000).chunks(700) {
            resample.push(part, &mut out);
        }
        resample.finish(&mut out);
        let wanted = tone(RATE, 100_000 * 160 / 147);
        assert_eq!(out.len(), wanted.len());
        let inside = 4_800..out.len() - 4_800;
        for shift in 0..4 {
            let a = noise_db(
                &out[4_800 + 2 * shift..90_000 + 2 * shift],
                &wanted[4_800..90_000],
            );
            let b = noise_db(
                &out[4_800..90_000],
                &wanted[4_800 + 2 * shift..90_000 + 2 * shift],
            );
            eprintln!("{shift} {a} {b}");
        }
        assert!(noise_db(&out[inside.clone()], &wanted[inside]) < -80.0);
    }

    #[test]
    fn a_very_short_sound_keeps_its_length() {
        let mut out = Vec::new();
        let mut resample = Resample::from_rate(44_100).unwrap();
        resample.push(&tone(44_100, 147), &mut out);
        resample.finish(&mut out);
        assert_eq!(out.len(), 160 * CHANNELS);
    }
}
