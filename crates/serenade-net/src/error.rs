use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("no connection")]
    Offline,
    #[error("no answer in time")]
    TimedOut,
    #[error("{0} is not on the list of allowed hosts")]
    HostRefused(String),
    #[error("the server answered with status {0}")]
    Status(u16),
    #[error("the server asked to slow down")]
    RateLimited { retry_after: Option<Duration> },
    #[error("too many songs requested, next one in {} s", .retry_in.as_secs())]
    BudgetUsed { retry_in: Duration },
    #[error("the answer could not be read")]
    Unreadable,
    #[error("the answer is too large")]
    TooLarge,
    #[error("the request failed: {0}")]
    Failed(#[source] reqwest::Error),
}

impl NetError {
    pub(crate) fn may_pass(&self) -> bool {
        matches!(
            self,
            Self::Offline | Self::TimedOut | Self::Status(500 | 502..=504)
        )
    }
}

impl From<reqwest::Error> for NetError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::TimedOut
        } else if error.is_connect() {
            Self::Offline
        } else {
            Self::Failed(error.without_url())
        }
    }
}
