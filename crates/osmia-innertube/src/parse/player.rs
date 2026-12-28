use osmia_core::{SecretUrl, Token};
use serde_json::Value;
use url::{Url, form_urlencoded};

use crate::TubeError;

#[derive(Debug)]
pub struct PlayerAnswer {
    pub status: String,
    pub reason: Option<String>,
    pub audio: Vec<AudioFormat>,
    pub audio_without_address: usize,
    pub history_url: Option<SecretUrl>,
}

#[derive(Debug)]
pub struct AudioFormat {
    pub itag: u16,
    pub mime: String,
    pub bitrate: u32,
    pub length: Option<u64>,
    pub url: LockedUrl,
}

#[derive(Debug)]
pub struct LockedUrl {
    url: SecretUrl,
    pub n: Option<Token>,
    pub signature: Option<Token>,
    signature_name: String,
}

impl PlayerAnswer {
    pub fn read(answer: &Value) -> Result<Self, TubeError> {
        let playability = &answer["playabilityStatus"];
        let status = playability["status"]
            .as_str()
            .ok_or(TubeError::Changed("the player answer has no status"))?;
        let formats: Vec<_> = answer["streamingData"]["adaptiveFormats"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|format| is_audio(format))
            .collect();
        let audio: Vec<_> = formats
            .iter()
            .filter_map(|format| AudioFormat::read(format))
            .collect();
        Ok(Self {
            status: status.to_owned(),
            reason: playability["reason"].as_str().map(str::to_owned),
            audio_without_address: formats.len() - audio.len(),
            audio,
            history_url: answer["playbackTracking"]["videostatsPlaybackUrl"]["baseUrl"]
                .as_str()
                .and_then(|url| url.parse().ok())
                .map(SecretUrl::new),
        })
    }

    pub fn format(&self, itag: u16) -> Option<&AudioFormat> {
        self.audio.iter().find(|format| format.itag == itag)
    }
}

fn is_audio(format: &Value) -> bool {
    format["mimeType"]
        .as_str()
        .is_some_and(|mime| mime.starts_with("audio/"))
}

impl AudioFormat {
    fn read(format: &Value) -> Option<Self> {
        Some(Self {
            itag: format["itag"].as_u64()?.try_into().ok()?,
            mime: format["mimeType"].as_str()?.to_owned(),
            bitrate: format["bitrate"].as_u64()?.try_into().ok()?,
            length: format["contentLength"]
                .as_str()
                .and_then(|length| length.parse().ok()),
            url: LockedUrl::read(format)?,
        })
    }
}

impl LockedUrl {
    fn read(format: &Value) -> Option<Self> {
        if let Some(url) = format["url"].as_str() {
            return Self::from_parts(url, None, String::new());
        }
        let cipher = format["signatureCipher"].as_str()?;
        let field = |wanted: &str| {
            form_urlencoded::parse(cipher.as_bytes())
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.into_owned())
        };
        let name = field("sp").unwrap_or_else(|| "signature".to_owned());
        Self::from_parts(&field("url")?, Some(Token::new(field("s")?)), name)
    }

    fn from_parts(url: &str, signature: Option<Token>, signature_name: String) -> Option<Self> {
        let url = Url::parse(url).ok()?;
        let n = url
            .query_pairs()
            .find(|(name, _)| name == "n")
            .map(|(_, value)| Token::new(value));
        Some(Self {
            url: SecretUrl::new(url),
            n,
            signature,
            signature_name,
        })
    }

    pub fn unlock(&self, n: Option<&Token>, signature: Option<&Token>) -> SecretUrl {
        let locked = self.url.expose();
        let mut open = locked.clone();
        let mut query = open.query_pairs_mut();
        query.clear();
        for (name, value) in locked.query_pairs() {
            match (name.as_ref(), n) {
                ("n", Some(solved)) => query.append_pair("n", solved.expose()),
                _ => query.append_pair(&name, &value),
            };
        }
        if let Some(solved) = signature {
            query.append_pair(&self.signature_name, solved.expose());
        }
        drop(query);
        SecretUrl::new(open)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn answer(formats: Value) -> PlayerAnswer {
        PlayerAnswer::read(&json!({
            "playabilityStatus": {"status": "OK"},
            "streamingData": {"adaptiveFormats": formats},
            "playbackTracking": {"videostatsPlaybackUrl": {"baseUrl": "https://s.youtube.com/api/stats/playback?docid=x"}},
        }))
        .unwrap()
    }

    #[test]
    fn a_plain_address_gets_the_solved_n() {
        let answer = answer(json!([
            {"itag": 137, "mimeType": "video/mp4", "bitrate": 1, "url": "https://r1.googlevideo.com/v"},
            {"itag": 251, "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 145000, "contentLength": "42",
             "url": "https://r1.googlevideo.com/v?a=1&n=locked&b=x%2Fy"},
            {"itag": 140, "mimeType": "audio/mp4", "bitrate": 130000},
        ]));
        assert_eq!(answer.audio.len(), 1);
        assert_eq!(answer.audio_without_address, 1);
        let format = answer.format(251).unwrap();
        assert_eq!(format.length, Some(42));
        assert_eq!(format.url.n, Some(Token::new("locked")));
        let open = format.url.unlock(Some(&Token::new("free")), None);
        assert_eq!(
            open.expose().as_str(),
            "https://r1.googlevideo.com/v?a=1&n=free&b=x%2Fy"
        );
    }

    #[test]
    fn a_ciphered_address_gets_its_signature() {
        let answer = answer(json!([
            {"itag": 774, "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 256000,
             "signatureCipher": "s=A%3DB&sp=sig&url=https%3A%2F%2Fr1.googlevideo.com%2Fv%3Fn%3Dq"},
        ]));
        let url = &answer.format(774).unwrap().url;
        assert_eq!(url.signature, Some(Token::new("A=B")));
        let open = url.unlock(Some(&Token::new("w")), Some(&Token::new("B=A")));
        assert_eq!(
            open.expose().as_str(),
            "https://r1.googlevideo.com/v?n=w&sig=B%3DA"
        );
    }

    #[test]
    fn a_refusal_keeps_its_reason() {
        let answer = PlayerAnswer::read(&json!({
            "playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": "Please sign in"}
        }))
        .unwrap();
        assert_eq!(
            (answer.status.as_str(), answer.reason.as_deref()),
            ("LOGIN_REQUIRED", Some("Please sign in"))
        );
        assert!(answer.audio.is_empty() && answer.history_url.is_none());
        assert!(PlayerAnswer::read(&json!({})).is_err());
    }
}
