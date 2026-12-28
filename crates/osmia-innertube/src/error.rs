use osmia_net::NetError;

use crate::solver::SolverError;

#[derive(Debug, thiserror::Error)]
pub enum TubeError {
    #[error(transparent)]
    Net(#[from] NetError),
    #[error(transparent)]
    Solver(#[from] SolverError),
    #[error("YouTube's answer has changed: {0}")]
    Changed(&'static str),
    #[error("cookies must not be sent to {0}")]
    CookiesRefused(String),
}
