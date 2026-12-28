use std::time::{Duration, Instant};

use osmia_core::{
    provider::{Reason, ResolveError},
    stream::{Codec, Form, Stream, StreamSource, WayId},
};

use crate::parse::{AudioFormat, PlayerAnswer};

const OPUS: u16 = 251;
const AAC: u16 = 140;
const HLS_AAC: u16 = 234;
const SLOW_DOWN: Duration = Duration::from_mins(15);

impl PlayerAnswer {
    pub fn stream(&self, client: &str, form: Form, itags: &[u16]) -> Option<Stream> {
        let way = WayId::Client {
            name: client.into(),
            form,
        };
        match form {
            Form::File => itags
                .iter()
                .filter_map(|itag| self.format(*itag))
                .find_map(|format| self.file(&way, format)),
            Form::Hls => self.hls(way),
            Form::High | Form::Normal | Form::Ask => None,
        }
    }

    pub fn refusal(&self) -> Option<ResolveError> {
        if self.status == "OK" {
            return None;
        }
        let reason = self.reason.as_deref().unwrap_or(&self.status);
        let text = reason.to_lowercase();
        let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
        Some(if says(&["not a bot"]) {
            ResolveError::Refused
        } else if says(&["try again later"]) {
            ResolveError::RateLimited {
                retry_after: SLOW_DOWN,
            }
        } else if says(&["your age", "age-restricted", "age restricted"]) {
            ResolveError::NeedsAccount(Reason::Age)
        } else if self.status == "LIVE_STREAM_OFFLINE" || says(&["live stream", "live event"]) {
            ResolveError::Unavailable(Reason::Live)
        } else if says(&["not available", "in your country", "private"]) {
            ResolveError::Unavailable(Reason::NotOffered)
        } else if says(&[
            "unavailable",
            "no longer available",
            "removed",
            "terminated",
        ]) {
            ResolveError::Unavailable(Reason::Gone)
        } else {
            ResolveError::Changed(format!("{}: {reason}", self.status))
        })
    }

    fn hls(&self, way: WayId) -> Option<Stream> {
        let known = self.format(AAC).or_else(|| self.format(OPUS));
        Some(Stream {
            way,
            itag: HLS_AAC,
            codec: Codec::Aac,
            source: StreamSource::Hls(self.hls_url.clone()?),
            duration: self.length_of(known)?,
            loudness_db: known.and_then(|format| format.loudness_db),
            expires_at: self.expires_at(),
            keep_in: None,
        })
    }

    fn file(&self, way: &WayId, format: &AudioFormat) -> Option<Stream> {
        Some(Stream {
            way: way.clone(),
            itag: format.itag,
            codec: format.codec()?,
            source: StreamSource::File {
                url: format.url.unlock(None, None),
                length: format.length?,
            },
            duration: self.length_of(Some(format))?,
            loudness_db: format.loudness_db,
            expires_at: self.expires_at(),
            keep_in: None,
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

    fn file(answer: &PlayerAnswer) -> Option<Stream> {
        answer.stream("visionos", Form::File, &[774, 251, 140])
    }

    #[test]
    fn opus_comes_before_aac() {
        let (aac, opus) = (
            format(140, "audio/mp4; codecs=\"mp4a.40.2\""),
            format(251, "audio/webm; codecs=\"opus\""),
        );
        let both = file(&answer(&[aac.clone(), opus])).unwrap();
        assert_eq!((both.itag, both.codec), (251, Codec::Opus));
        assert_eq!(both.duration, Duration::from_millis(2_500));
        assert_eq!(both.loudness_db, Some(4.5));
        let one = file(&answer(&[aac])).unwrap();
        assert_eq!((one.itag, one.codec), (140, Codec::Aac));
    }

    #[test]
    fn unknown_sound_is_not_offered_as_a_file() {
        let he_aac = format(140, "audio/mp4; codecs=\"mp4a.40.5\"");
        assert!(file(&answer(&[he_aac])).is_none());
        let hls = answer(&[]).stream("visionos", Form::Hls, &[]).unwrap();
        assert_eq!(hls.duration, Duration::from_secs(3));
        assert_eq!(hls.way.to_string(), "visionos.hls");
    }

    #[test]
    fn every_known_refusal_gets_its_meaning() {
        use ResolveError::{NeedsAccount, RateLimited, Refused, Unavailable};
        let refusal = |status, reason| {
            let answer = json!({ "playabilityStatus": { "status": status, "reason": reason } });
            PlayerAnswer::read(&answer).unwrap().refusal().unwrap()
        };
        for (status, reason, meaning) in [
            (
                "LOGIN_REQUIRED",
                "Sign in to confirm you’re not a bot",
                Refused,
            ),
            (
                "LOGIN_REQUIRED",
                "Sign in to confirm your age",
                NeedsAccount(Reason::Age),
            ),
            (
                "ERROR",
                "This video is unavailable",
                Unavailable(Reason::Gone),
            ),
            (
                "UNPLAYABLE",
                "This video is not available",
                Unavailable(Reason::NotOffered),
            ),
            (
                "UNPLAYABLE",
                "This live stream recording is not available.",
                Unavailable(Reason::Live),
            ),
            (
                "UNPLAYABLE",
                "This content isn't available, try again later.",
                RateLimited {
                    retry_after: SLOW_DOWN,
                },
            ),
        ] {
            assert_eq!(refusal(status, reason), meaning, "{reason}");
        }
        let unknown = refusal("UNPLAYABLE", "Dance first");
        assert_eq!(
            unknown,
            ResolveError::Changed("UNPLAYABLE: Dance first".into())
        );
        assert_eq!(answer(&[]).refusal(), None);
    }
}
