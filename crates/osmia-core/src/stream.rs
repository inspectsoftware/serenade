use std::time::{Duration, Instant};

use crate::SecretUrl;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoadId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WayId {
    AccountHigh,
    GuestFile,
    GuestHls,
    Account,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    Opus,
    Aac,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamSource {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Expired,
    Cut,
    Refused,
    Damaged,
}
