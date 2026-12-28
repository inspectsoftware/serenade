use std::time::Duration;

use serenade_core::provider::{Reason, ResolveError};
use serenade_net::NetError;

use crate::solver::SolverError;

#[derive(Debug, thiserror::Error)]
pub enum TubeError {
    #[error(transparent)]
    Net(#[from] NetError),
    #[error(transparent)]
    Solver(#[from] SolverError),
    #[error("YouTube's answer has changed: {0}")]
    Changed(&'static str),
    #[error("this page does not exist or is private")]
    NotFound,
    #[error("this needs a signed-in account")]
    SignedOut,
    #[error("the sign-in has ended")]
    Expired,
    #[error("YouTube did not make the change")]
    NotDone,
    #[error("YouTube refused the change: {0}")]
    Refused(String),
    #[error("cookies must not be sent to {0}")]
    CookiesRefused(String),
}

pub(crate) const LEAST_SLOWDOWN: Duration = Duration::from_mins(15);

impl From<TubeError> for ResolveError {
    fn from(error: TubeError) -> Self {
        match error {
            TubeError::Net(NetError::Offline) => Self::Offline,
            TubeError::Net(NetError::Untrusted) => Self::Untrusted,
            TubeError::Net(NetError::TimedOut | NetError::Failed(_)) => Self::TimedOut,
            TubeError::Net(NetError::RateLimited { retry_after }) => Self::RateLimited {
                retry_after: retry_after.unwrap_or_default().max(LEAST_SLOWDOWN),
            },
            TubeError::Net(NetError::BudgetUsed { retry_in }) => Self::TooManySongs { retry_in },
            TubeError::Net(NetError::Status(_)) => Self::Refused,
            TubeError::NotFound => Self::Unavailable(Reason::Gone),
            TubeError::SignedOut | TubeError::Expired => Self::NeedsAccount(Reason::Private),
            other => Self::Changed(other.to_string()),
        }
    }
}
