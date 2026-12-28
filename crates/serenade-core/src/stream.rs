use std::{
    fmt,
    str::FromStr,
    sync::Arc,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::SecretUrl;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LoadId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileId(pub [u8; 16]);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WayId {
    Store,
    Official,
    Client { name: Arc<str>, form: Form },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    File,
    Hls,
    High,
    Normal,
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Codec {
    Opus,
    Aac,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamSource {
    Stored(FileId),
    File { url: SecretUrl, length: u64 },
    Hls(SecretUrl),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub way: WayId,
    pub itag: u16,
    pub codec: Codec,
    pub source: StreamSource,
    pub duration: Duration,
    pub loudness_db: Option<f32>,
    pub expires_at: Option<Instant>,
    pub keep_in: Option<FileId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Playable {
    Stream(Stream),
    Official(Guise),
}

/// As whom YouTube's own player runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guise {
    Guest,
    Account,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Expired,
    Cut,
    Refused,
    Damaged,
}

const FORMS: [(Form, &str); 5] = [
    (Form::File, "file"),
    (Form::Hls, "hls"),
    (Form::High, "high"),
    (Form::Normal, "normal"),
    (Form::Ask, "ask"),
];

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not a way to a stream")]
pub struct UnknownWay(String);

impl FromStr for WayId {
    type Err = UnknownWay;

    fn from_str(text: &str) -> Result<Self, UnknownWay> {
        let (name, form) = text
            .split_once('.')
            .and_then(|(name, form)| {
                let known = FORMS.iter().find(|(_, word)| *word == form)?;
                Some((name, known.0))
            })
            .ok_or_else(|| UnknownWay(text.to_owned()))?;
        Ok(Self::Client {
            name: name.into(),
            form,
        })
    }
}

impl Playable {
    pub fn way(&self) -> &WayId {
        match self {
            Self::Stream(stream) => &stream.way,
            Self::Official(_) => &WayId::Official,
        }
    }

    pub fn stream(&self) -> Option<&Stream> {
        match self {
            Self::Stream(stream) => Some(stream),
            Self::Official(_) => None,
        }
    }
}

impl fmt::Display for WayId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store => f.write_str("store"),
            Self::Official => f.write_str("official"),
            Self::Client { name, form } => {
                let word = FORMS.iter().find(|(known, _)| known == form);
                write!(f, "{name}.{}", word.map_or("", |(_, word)| word))
            }
        }
    }
}

impl FileId {
    pub fn parse(text: &str) -> Option<Self> {
        let mut bytes = [0; 16];
        if text.len() != 32 || !text.is_ascii() {
            return None;
        }
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()?;
        }
        Some(Self(bytes))
    }
}

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways_are_written_as_client_and_form() {
        for text in ["visionos.file", "visionos.hls", "web_remix.high"] {
            assert_eq!(text.parse::<WayId>().unwrap().to_string(), text);
        }
        assert!("visionos".parse::<WayId>().is_err());
        assert!("visionos.magic".parse::<WayId>().is_err());
    }

    #[test]
    fn a_file_id_survives_as_a_name() {
        let id = FileId([
            0, 1, 2, 255, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 160,
        ]);
        assert_eq!(FileId::parse(&id.to_string()), Some(id));
        for bad in [
            "",
            "00",
            "zz0102ff101112131415161718191aa0",
            "ä00102ff1011121314151617181910",
        ] {
            assert_eq!(FileId::parse(bad), None, "{bad}");
        }
    }
}
