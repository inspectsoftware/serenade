mod account;
mod backup;
mod browse;
mod changes;
mod library;

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use clap::{Args, ValueEnum};
use serenade_core::SecretUrl;
use serenade_innertube::{
    Place, Tube, TubeError,
    solver::{Challenges, PlayerScript, Scripts, Solver},
};
use serenade_net::{Net, piece};
use serenade_store::{Folders, Secrets};
use tokio::runtime::Runtime;

use crate::{Failure, helper::Helper};

const TEST_SONG: &str = "gAjR4_CbPpQ";
const PIECE: u64 = 1 << 20;
const NORMAL_ITAGS: [u16; 2] = [251, 140];

#[derive(Args)]
pub struct Questions {
    #[arg(required = true)]
    questions: Vec<Question>,
    /// Where the sign-ins for tests are kept, encrypted for this Windows user
    #[arg(long, default_value = "target/probe")]
    folder: PathBuf,
    /// The number of the account to ask with; the one that listens when it is left out
    #[arg(long)]
    account: Option<u64>,
    /// Keeps YouTube's answers here as they are, with everything personal in them
    #[arg(long)]
    save: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Question {
    /// Does every kind of page open and a song play? Needs no account
    Browse,
    /// Does YouTube's script still solve? Needs no account
    Solver,
    /// Does YouTube's own player play in the helper process? Needs no account
    Backup,
    /// Does Google accept the sign-in window? Keeps the account for the other questions
    Signin,
    /// Which accounts are kept, and do their sign-ins still work?
    Accounts,
    /// Do the pages of the library open?
    Library,
    /// Does every change to the library arrive? Undoes them all
    Changes,
    /// Do the 256 kbit/s streams play?
    Premium,
    /// Where do the streams of a free account stop?
    FreeAccount,
    /// Does a play reach the account's history, and leave it again?
    History,
}

impl Question {
    fn needs_account(self) -> bool {
        !matches!(self, Self::Browse | Self::Solver | Self::Backup)
    }
}

pub fn run(wanted: &Questions) -> Result<(), Failure> {
    let asks = |question: Question| wanted.questions.contains(&question);
    let folders = Folders::under(&wanted.folder);
    let net = Net::new()?;
    let runtime = Runtime::new()?;
    if asks(Question::Browse) {
        runtime.block_on(browse::ask(net.clone()))?;
    }
    if asks(Question::Backup) {
        backup::ask(folders.data())?;
    }
    if asks(Question::Solver) {
        runtime.block_on(ask_solver(&net))?;
    }
    if !wanted.questions.iter().any(|it| it.needs_account()) {
        return Ok(());
    }
    let secrets = Secrets::new(folders.secrets());
    if asks(Question::Signin) {
        println!("sign in with the account to test; the window closes by itself");
        let cookies = Helper::start(folders.data())?.sign_in()?;
        account::put_aside(&secrets, &cookies)?;
    }
    let tube = Arc::new(Tube::new(net.clone(), Place::default(), None));
    runtime.block_on(account::ask(wanted, &folders, net, tube, &secrets))
}

async fn prepare(net: &Net) -> Result<Solver, TubeError> {
    let started = Instant::now();
    let version = PlayerScript::newest_version(net).await?;
    let script = PlayerScript::fetch(net, version).await?;
    let solver = Solver::prepare(script, Scripts::built_in()).await?;
    println!(
        "solver: player {} with timestamp {}, prepared in {:.1} s",
        solver.version,
        solver.signature_timestamp,
        started.elapsed().as_secs_f32()
    );
    Ok(solver)
}

async fn ask_solver(net: &Net) -> Result<(), TubeError> {
    let solver = prepare(net).await?;
    let started = Instant::now();
    let signature: String = (b'!'..=b'~').chain(b'0'..=b'9').map(char::from).collect();
    let open = solver
        .solve(Challenges {
            n: Some(serenade_core::Token::new("ZdZIqFPQK-Ty8wId")),
            signature: Some(serenade_core::Token::new(signature)),
        })
        .await?;
    println!(
        "solver: n {}, signature {}, solved in {:.2} s",
        open.n.is_some(),
        open.signature.is_some(),
        started.elapsed().as_secs_f32()
    );
    Ok(())
}

async fn load_all(net: &Net, url: &SecretUrl, total: u64) -> String {
    let started = Instant::now();
    let mut loaded = 0;
    while loaded < total {
        let wanted = PIECE.min(total - loaded);
        let problem = match piece(net, url.expose(), loaded..loaded + wanted).await {
            Ok(body) if body.len() as u64 == wanted => {
                loaded += wanted;
                continue;
            }
            Ok(body) => format!("{} instead of {wanted} bytes", body.len()),
            Err(error) => error.to_string(),
        };
        return format!("STOPS at {loaded} of {total} bytes: {problem}");
    }
    format!(
        "loads completely: {total} bytes in {:.1} s",
        started.elapsed().as_secs_f32()
    )
}

fn report(name: &str, outcome: Result<String, Failure>) -> bool {
    match &outcome {
        Ok(text) => println!("{name:15} {text}"),
        Err(error) => println!("{name:15} FAILED: {error}"),
    }
    outcome.is_ok()
}

fn verdict(failed: usize) -> Result<(), Failure> {
    match failed {
        0 => Ok(()),
        _ => Err(format!("{failed} of the checks failed").into()),
    }
}

/// YouTube shows a change a moment after it accepted it.
async fn sooner_or_later<F>(what: &str, mut is_so: impl FnMut() -> F) -> Result<(), Failure>
where
    F: Future<Output = Result<bool, Failure>>,
{
    const CHECKS: u32 = 10;
    const WAIT: Duration = Duration::from_secs(3);
    for _ in 0..CHECKS {
        if is_so().await? {
            return Ok(());
        }
        tokio::time::sleep(WAIT).await;
    }
    Err(format!("{what}: not within {:?}", WAIT * CHECKS).into())
}
