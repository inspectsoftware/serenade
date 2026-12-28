use std::{io, time::Duration};

use rusty_opus::OpusDecoder;
use serenade_core::stream::Codec;
use symphonia::core::{
    codecs::audio::AudioDecoder,
    errors::{Error, SeekErrorKind},
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo, Track, TrackType, probe::Hint},
    io::MediaSourceStream,
    packet::Packet,
    units::{Time, TimeBase, Timestamp},
};

use crate::{
    CHANNELS, RATE, opus,
    resample::Resample,
    source::{NoData, Pieces, Stop, frames_to_drop_at_the_end},
};

const WARM_UP: Duration = Duration::from_millis(200);
const SEEK_EARLIER: [u64; 5] = [240, 5_000, 12_000, 30_000, 60_000];
const LONGEST_PACKET: usize = 5_760;
const BAD_PACKETS_ACCEPTED: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    OfSong,
    OfSource,
    Stopped,
    Damaged,
}

impl From<Error> for End {
    fn from(error: Error) -> Self {
        let Error::IoError(error) = error else {
            return Self::Damaged;
        };
        match error.get_ref().and_then(|inner| inner.downcast_ref()) {
            Some(NoData::Stopped) => Self::Stopped,
            Some(NoData::EndsHere) => Self::OfSource,
            None if error.kind() == io::ErrorKind::UnexpectedEof => Self::OfSong,
            None => Self::Damaged,
        }
    }
}

impl From<NoData> for End {
    fn from(why: NoData) -> Self {
        match why {
            NoData::Stopped => Self::Stopped,
            NoData::EndsHere => Self::OfSource,
        }
    }
}

pub struct Decoder {
    packets: Packets,
    first: Option<Packet>,
    voice: Voice,
    raw: Vec<f32>,
    frames_to_skip: usize,
    resampled_to_skip: usize,
    bad_packets: u32,
    end: Option<End>,
}

enum Voice {
    Opus {
        decoder: Box<OpusDecoder>,
        block: Vec<f32>,
        held: Vec<f32>,
    },
    Aac {
        decoder: Box<dyn AudioDecoder>,
        resample: Option<Box<Resample>>,
    },
}

impl Decoder {
    pub fn open(pieces: &Pieces, codec: Codec, start: u64, stop: &Stop) -> Result<Self, End> {
        let mut packets = Packets::open(pieces, codec, start, stop)?;
        let voice = Voice::new(codec, &packets.track)?;
        let (native, rest) = packets.native_frame(start);
        let wanted = packets.pre_skip + native;
        let first = packets.go_to(wanted)?;
        let begins_at = first
            .as_ref()
            .map_or(wanted, |packet| packets.frame_of(packet));
        Ok(Self {
            packets,
            first,
            voice,
            raw: Vec::new(),
            frames_to_skip: wanted.saturating_sub(begins_at) as usize,
            resampled_to_skip: rest as usize,
            bad_packets: 0,
            end: None,
        })
    }

    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<(), End> {
        out.clear();
        while out.is_empty() {
            if let Some(end) = self.end {
                return Err(end);
            }
            let packet = match self.first.take() {
                Some(packet) => Ok(Some(packet)),
                None => self.packets.next(),
            };
            let outcome = match packet {
                Ok(Some(packet)) => self.decode(&packet, out),
                Ok(None) => Err(End::OfSong),
                Err(end) => Err(end),
            };
            if let Err(end) = outcome {
                self.end = Some(end);
                self.release_the_rest(end, out);
            }
            let skipped = self.resampled_to_skip.min(out.len() / CHANNELS);
            self.resampled_to_skip -= skipped;
            out.drain(..skipped * CHANNELS);
        }
        Ok(())
    }

    fn decode(&mut self, packet: &Packet, out: &mut Vec<f32>) -> Result<(), End> {
        self.raw.clear();
        if self.voice.decode(packet, &mut self.raw) {
            self.bad_packets = 0;
        } else {
            self.bad_packets += 1;
            if self.bad_packets > BAD_PACKETS_ACCEPTED {
                return Err(End::Damaged);
            }
            let silence = self.packets.length_of(packet) as usize;
            self.raw.resize(silence * CHANNELS, 0.0);
        }
        let skipped = self.frames_to_skip.min(self.raw.len() / CHANNELS);
        self.frames_to_skip -= skipped;
        self.voice.give(&self.raw[skipped * CHANNELS..], out);
        Ok(())
    }

    fn release_the_rest(&mut self, end: End, out: &mut Vec<f32>) {
        match &mut self.voice {
            Voice::Opus { held, .. } => {
                if end == End::OfSong {
                    let tail = self.packets.pieces.end_of_file(&self.packets.stop);
                    let padding = frames_to_drop_at_the_end(&tail) * CHANNELS;
                    held.truncate(held.len().saturating_sub(padding));
                }
                out.append(held);
            }
            Voice::Aac { resample, .. } => {
                if let Some(resample) = resample {
                    resample.finish(out);
                }
            }
        }
    }
}

impl Voice {
    fn new(codec: Codec, track: &Track) -> Result<Self, End> {
        match codec {
            Codec::Opus => Ok(Self::Opus {
                decoder: Box::new(
                    OpusDecoder::new(RATE.cast_signed(), CHANNELS).map_err(|_| End::Damaged)?,
                ),
                block: vec![0.0; LONGEST_PACKET * CHANNELS],
                held: Vec::new(),
            }),
            Codec::Aac => {
                let params = track
                    .codec_params
                    .as_ref()
                    .and_then(|params| params.audio());
                let params = params.ok_or(End::Damaged)?;
                let decoder = symphonia::default::get_codecs()
                    .make_audio_decoder(params, &Default::default())?;
                let rate = params.sample_rate.ok_or(End::Damaged)?;
                let resample = (rate != RATE)
                    .then(|| Resample::from_rate(rate))
                    .transpose()
                    .map_err(|_| End::Damaged)?
                    .map(Box::new);
                Ok(Self::Aac { decoder, resample })
            }
        }
    }

    fn decode(&mut self, packet: &Packet, raw: &mut Vec<f32>) -> bool {
        match self {
            Self::Opus { decoder, block, .. } => {
                let frames = decoder.decode(&packet.data, LONGEST_PACKET, block);
                raw.extend_from_slice(&block[..frames.as_ref().map_or(0, |f| f * CHANNELS)]);
                frames.is_ok()
            }
            Self::Aac { decoder, .. } => {
                let Ok(sound) = decoder.decode(packet) else {
                    return false;
                };
                let channels = sound.spec().channels().count();
                sound.copy_to_vec_interleaved(raw);
                to_stereo(raw, channels);
                true
            }
        }
    }

    fn give(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        match self {
            Self::Opus { held, .. } => {
                held.extend_from_slice(sound);
                let ready = held.len().saturating_sub(LONGEST_PACKET * CHANNELS);
                out.extend(held.drain(..ready));
            }
            Self::Aac {
                resample: Some(resample),
                ..
            } => resample.push(sound, out),
            Self::Aac { .. } => out.extend_from_slice(sound),
        }
    }
}

fn to_stereo(sound: &mut Vec<f32>, channels: usize) {
    match channels {
        CHANNELS => {}
        1 => {
            *sound = sound
                .iter()
                .flat_map(|sample| [*sample; CHANNELS])
                .collect()
        }
        _ => {
            *sound = sound
                .chunks_exact(channels.max(1))
                .flat_map(|frame| [frame[0], frame[1]])
                .collect();
        }
    }
}

struct Packets {
    pieces: Pieces,
    stop: Stop,
    format: Box<dyn FormatReader>,
    track: Track,
    time_base: TimeBase,
    codec: Codec,
    rate: u32,
    pre_skip: u64,
    source_start: u64,
}

impl Packets {
    fn open(pieces: &Pieces, codec: Codec, start: u64, stop: &Stop) -> Result<Self, End> {
        let time = time_of(start, RATE).saturating_sub(WARM_UP);
        let (reader, source_start) = pieces.reader(time, stop)?;
        let sound = MediaSourceStream::new(reader, Default::default());
        let format = symphonia::default::get_probe().probe(
            &Hint::new(),
            sound,
            FormatOptions::default(),
            Default::default(),
        )?;
        let track = format.default_track(TrackType::Audio);
        let track = track.ok_or(End::Damaged)?.clone();
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio());
        let params = params.ok_or(End::Damaged)?;
        let (rate, pre_skip) = match codec {
            Codec::Opus => (RATE, opus::pre_skip(params.extra_data.as_deref())),
            Codec::Aac => (params.sample_rate.ok_or(End::Damaged)?, 0),
        };
        Ok(Self {
            pieces: pieces.clone(),
            stop: stop.clone(),
            time_base: track.time_base.ok_or(End::Damaged)?,
            source_start: frame_at(source_start.as_nanos() as i128, rate),
            format,
            track,
            codec,
            rate,
            pre_skip,
        })
    }

    fn native_frame(&self, frame: u64) -> (u64, u64) {
        let (rate, target) = (u64::from(self.rate), u64::from(RATE));
        let step = target / common_divisor(rate, target);
        (frame / step * step * rate / target, frame % step)
    }

    fn go_to(&mut self, frame: u64) -> Result<Option<Packet>, End> {
        let time = time_of(frame, self.rate);
        let may_seek = self.format.format_info().short_name != "aac";
        let warm_up = frame_at(WARM_UP.as_nanos() as i128, self.rate);
        if may_seek && time > WARM_UP {
            for earlier in SEEK_EARLIER.map(Duration::from_millis) {
                let target = time.saturating_sub(earlier);
                if let Some(packet) = self.seek(target)?
                    && (self.frame_of(&packet) + warm_up <= frame || target.is_zero())
                {
                    return self.skip_until_warm_up(packet, frame).map(Some);
                }
            }
            return Err(End::OfSong);
        }
        let first = self.next()?;
        first
            .map(|packet| self.skip_until_warm_up(packet, frame))
            .transpose()
    }

    fn seek(&mut self, target: Duration) -> Result<Option<Packet>, End> {
        let to = SeekTo::Time {
            time: Time::from_millis_u64(target.as_millis() as u64),
            track_id: Some(self.track.id),
        };
        match self.format.seek(SeekMode::Accurate, to) {
            Ok(_) => self.next(),
            Err(Error::SeekError(SeekErrorKind::OutOfRange)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn skip_until_warm_up(&mut self, mut packet: Packet, frame: u64) -> Result<Packet, End> {
        let warm_up = frame_at(WARM_UP.as_nanos() as i128, self.rate);
        while self.frame_of(&packet) + self.length_of(&packet) + warm_up < frame {
            packet = self.next()?.ok_or(End::OfSong)?;
        }
        Ok(packet)
    }

    fn next(&mut self) -> Result<Option<Packet>, End> {
        loop {
            match self.format.next_packet()? {
                Some(packet) if packet.track_id != self.track.id => {}
                packet => return Ok(packet),
            }
        }
    }

    fn frame_of(&self, packet: &Packet) -> u64 {
        let frame = self.frames_until(packet.pts);
        let grid = match self.codec {
            Codec::Opus => self.length_of(packet).max(1),
            Codec::Aac => 1,
        };
        self.source_start + (frame + grid / 2) / grid * grid
    }

    fn length_of(&self, packet: &Packet) -> u64 {
        match self.codec {
            Codec::Opus => opus::frames_in(&packet.data),
            Codec::Aac => self.frames_until(Timestamp::new(packet.dur.get().cast_signed())),
        }
    }

    fn frames_until(&self, at: Timestamp) -> u64 {
        frame_at(
            self.time_base.calc_time_saturating(at).as_nanos(),
            self.rate,
        )
    }
}

fn common_divisor(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { common_divisor(b, a % b) }
}

fn time_of(frame: u64, rate: u32) -> Duration {
    Duration::from_nanos(frame * 1_000_000 / u64::from(rate) * 1_000)
}

fn frame_at(nanoseconds: i128, rate: u32) -> u64 {
    let frames = (nanoseconds.max(0) * i128::from(rate) + 500_000_000) / 1_000_000_000;
    u64::try_from(frames).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serenade_core::stream::Stream;
    use serenade_net::Net;
    use serenade_testkit::{FRAMES_IN_A, FRAMES_IN_BOTH, SoundServer, noise_db, perfect_tone};

    use super::*;

    const HLS: [(&str, f64); 3] = [
        ("b0.aac", 2.020_136),
        ("b1.aac", 1.996_916),
        ("b2.aac", 1.878_617),
    ];

    fn pieces(server: &SoundServer, stream: &Stream) -> Pieces {
        let net = Net::with_stand_in(server.address()).unwrap();
        Pieces::load(
            net,
            server.songs().clone(),
            server.runtime(),
            stream,
            Arc::new(|_| {}),
        )
    }

    fn decode_from(pieces: &Pieces, codec: Codec, start: u64) -> (Vec<f32>, End) {
        let mut decoder = Decoder::open(pieces, codec, start, &Stop::default()).unwrap();
        let (mut all, mut some) = (Vec::new(), Vec::new());
        loop {
            match decoder.read(&mut some) {
                Ok(()) => all.extend_from_slice(&some),
                Err(end) => return (all, end),
            }
        }
    }

    fn quietest(sound: &[f32], from_frame: usize) -> f64 {
        noise_db(sound, &perfect_tone(from_frame, sound.len() / CHANNELS))
    }

    #[test]
    fn two_opus_songs_hold_exactly_the_whole_tone() {
        let server = SoundServer::start();
        let [a, b] = ["a.webm", "b.webm"].map(|file| {
            let pieces = pieces(&server, &server.tone(file));
            decode_from(&pieces, Codec::Opus, 0)
        });
        assert_eq!((a.1, b.1), (End::OfSong, End::OfSong));
        assert_eq!(a.0.len(), FRAMES_IN_A * CHANNELS);
        assert_eq!(a.0.len() + b.0.len(), FRAMES_IN_BOTH * CHANNELS);
        let noise = [quietest(&a.0, 0), quietest(&b.0, FRAMES_IN_A)];
        assert!(noise.iter().all(|noise| *noise < -20.0), "{noise:?}");
    }

    #[test]
    fn an_opus_seek_lands_on_the_exact_frame() {
        let server = SoundServer::start();
        let pieces = pieces(&server, &server.tone("a.webm"));
        let (whole, _) = decode_from(&pieces, Codec::Opus, 0);
        for start in [1, 100, 4_800, 33_333, 96_000, 140_000, 149_000, 150_122] {
            let (rest, end) = decode_from(&pieces, Codec::Opus, start as u64);
            let wanted = &whole[start * CHANNELS..];
            assert_eq!((rest.len(), end), (wanted.len(), End::OfSong), "{start}");
            let noise = noise_db(&rest, wanted);
            assert!(noise < -45.0, "{start}: {noise}");
        }
    }

    #[test]
    fn an_aac_seek_lands_on_the_exact_frame() {
        let server = SoundServer::start();
        let pieces = pieces(&server, &server.tone("b.m4a"));
        let (whole, end) = decode_from(&pieces, Codec::Aac, 0);
        assert_eq!(end, End::OfSong);
        for start in [4_800, 48_000, 200_000, 270_000] {
            let (rest, _) = decode_from(&pieces, Codec::Aac, start as u64);
            let wanted = &whole[start * CHANNELS..];
            assert!(rest.len().abs_diff(wanted.len()) <= 2, "{start}");
            let noise = noise_db(&rest[960..], &wanted[960..]);
            assert!(noise < -60.0, "{start}: {noise}");
        }
    }

    #[test]
    fn segments_join_and_start_anywhere() {
        let server = SoundServer::start();
        let pieces = pieces(&server, &server.segments(&HLS));
        let (whole, end) = decode_from(&pieces, Codec::Aac, 0);
        assert_eq!(end, End::OfSong);
        for start in [48_000, 97_000, 200_000] {
            let (rest, _) = decode_from(&pieces, Codec::Aac, start as u64);
            let wanted = &whole[start * CHANNELS..];
            assert!(rest.len().abs_diff(wanted.len()) <= 4, "{start}");
            let noise = noise_db(&rest[4_800..], &wanted[4_800..]);
            assert!(noise < -60.0, "{start}: {noise}");
        }
    }

    #[test]
    fn a_seek_past_the_end_ends_the_song() {
        let server = SoundServer::start();
        let pieces = pieces(&server, &server.tone("a.webm"));
        let open = Decoder::open(&pieces, Codec::Opus, 480_000, &Stop::default());
        assert_eq!(open.err(), Some(End::OfSong));
    }

    #[test]
    fn a_file_that_is_no_sound_is_damaged() {
        let server = SoundServer::start();
        let pieces = pieces(&server, &server.file("x.webm", vec![7; 50_000]));
        let open = Decoder::open(&pieces, Codec::Opus, 0, &Stop::default());
        assert_eq!(open.err(), Some(End::Damaged));
    }
}
