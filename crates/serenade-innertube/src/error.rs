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
