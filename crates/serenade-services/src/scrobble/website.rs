use std::time::Duration;

use serenade_core::listen::{ListenService, Track};
use serenade_net::NetError;

/// Why a website did not take something.
#[derive(Debug)]
pub enum Refusal {
    /// The sign-in was taken back.
    Ended,
    NotWanted,
    Later(Option<Duration>),
}

pub struct Listen<'a> {
    pub track: &'a Track,
    pub started_at: u64,
}

pub trait Website: Send + Sync + 'static {
    const SERVICE: ListenService;
    const MOST_AT_ONCE: usize;

    fn tell_playing(
        &self,
        key: &str,
        track: &Track,
    ) -> impl Future<Output = Result<(), Refusal>> + Send;

    fn add(
        &self,
        key: &str,
        listens: &[Listen<'_>],
    ) -> impl Future<Output = Result<(), Refusal>> + Send;

    fn love(
        &self,
        key: &str,
        track: &Track,
        is_loved: bool,
    ) -> impl Future<Output = Result<(), Refusal>> + Send;
}

impl From<NetError> for Refusal {
    fn from(error: NetError) -> Self {
        match error {
            NetError::Status(401) => Self::Ended,
            NetError::Status(400..=499) => Self::NotWanted,
            NetError::RateLimited { retry_after } => Self::Later(retry_after),
            _ => Self::Later(None),
        }
    }
}
