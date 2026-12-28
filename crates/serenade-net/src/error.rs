use std::{error::Error, io, time::Duration};

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("no connection")]
    Offline,
    #[error("no answer in time")]
    TimedOut,
    #[error("the certificate of the server is not valid today")]
    Untrusted,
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
        } else if has_certificate_problem(&error) {
            Self::Untrusted
        } else if error.is_connect() {
            Self::Offline
        } else {
            Self::Failed(error.without_url())
        }
    }
}

fn has_certificate_problem(error: &(dyn Error + 'static)) -> bool {
    let mut next = Some(error);
    while let Some(error) = next {
        let carried = error.downcast_ref().and_then(io::Error::get_ref);
        let problem = match carried {
            Some(carried) => carried.downcast_ref(),
            None => error.downcast_ref(),
        };
        if let Some(rustls::Error::InvalidCertificate(_)) = problem {
            return true;
        }
        next = error.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use rustls::CertificateError;

    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("the request failed")]
    struct Outer(#[source] io::Error);

    #[test]
    fn a_wrong_clock_is_not_a_missing_connection() {
        let failed = |error| has_certificate_problem(&Outer(io::Error::other(error)));
        let expired = rustls::Error::InvalidCertificate(CertificateError::Expired);
        assert!(failed(expired));
        assert!(!failed(rustls::Error::HandshakeNotComplete));
        let cut = Outer(io::ErrorKind::ConnectionReset.into());
        assert!(!has_certificate_problem(&cut));
    }
}
