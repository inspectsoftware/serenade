use std::time::{Duration, Instant};

use osmia_core::stream::{Codec, Stream, StreamSource, WayId};

use crate::parse::{AudioFormat, PlayerAnswer};

const OPUS: u16 = 251;
const AAC: u16 = 140;
const HLS_AAC: u16 = 234;

impl PlayerAnswer {
    pub fn guest_file(&self) -> Option<Stream> {
        [OPUS, AAC]
            .iter()
            .filter_map(|itag| self.format(*itag))
            .find_map(|format| self.file(format))
    }

    pub fn guest_hls(&self) -> Option<Stream> {
        let known = self.format(AAC).or_else(|| self.format(OPUS));
        Some(Stream {
            way: WayId::GuestHls,
            itag: HLS_AAC,
            codec: Codec::Aac,
            source: StreamSource::Hls(self.hls_url.clone()?),
            duration: self.length_of(known)?,
            loudness_db: known.and_then(|format| format.loudness_db),
            expires_at: self.expires_at(),
        })
    }

    fn file(&self, format: &AudioFormat) -> Option<Stream> {
        Some(Stream {
            way: WayId::GuestFile,
            itag: format.itag,
            codec: format.codec()?,
            source: StreamSource::File {
                url: format.url.unlock(None, None),
                length: format.length?,
            },
            duration: self.length_of(Some(format))?,
            loudness_db: format.loudness_db,
            expires_at: self.expires_at(),
        })
    }

    fn length_of(&self, format: Option<&AudioFormat>) -> Option<Duration> {
        format.and_then(|format| format.duration).or(self.duration)
    }

    fn expires_at(&self) -> Option<Instant> {
        Instant::now().checked_add(self.expires_in?)
    }
}

impl AudioFormat {
    fn codec(&self) -> Option<Codec> {
        let (_, codec) = self.mime.split_once("codecs=\"")?;
        if codec.starts_with("opus") {
            Some(Codec::Opus)
        } else if codec.starts_with("mp4a.40.2") {
            Some(Codec::Aac)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn format(itag: u16, mime: &str) -> Value {
        json!({
            "itag": itag,
            "mimeType": mime,
            "bitrate": 1,
            "contentLength": "500",
            "approxDurationMs": "2500",
            "loudnessDb": 4.5,
            "url": format!("https://r1.googlevideo.com/videoplayback?itag={itag}"),
        })
    }

    fn answer(formats: &[Value]) -> PlayerAnswer {
        let answer = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "lengthSeconds": "3" },
            "streamingData": {
                "expiresInSeconds": "60",
                "hlsManifestUrl": "https://manifest.googlevideo.com/x.m3u8",
                "adaptiveFormats": formats,
            },
        });
        PlayerAnswer::read(&answer).unwrap()
    }

    #[test]
    fn opus_comes_before_aac() {
        let (aac, opus) = (
            format(140, "audio/mp4; codecs=\"mp4a.40.2\""),
            format(251, "audio/webm; codecs=\"opus\""),
        );
        let both = answer(&[aac.clone(), opus]).guest_file().unwrap();
        assert_eq!((both.itag, both.codec), (251, Codec::Opus));
        assert_eq!(both.duration, Duration::from_millis(2_500));
        assert_eq!(both.loudness_db, Some(4.5));
        let one = answer(&[aac]).guest_file().unwrap();
        assert_eq!((one.itag, one.codec), (140, Codec::Aac));
    }

    #[test]
    fn unknown_sound_is_not_offered_as_a_file() {
        let he_aac = format(140, "audio/mp4; codecs=\"mp4a.40.5\"");
        assert!(answer(&[he_aac]).guest_file().is_none());
        let hls = answer(&[]).guest_hls().unwrap();
        assert_eq!(hls.duration, Duration::from_secs(3));
    }
}
