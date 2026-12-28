mod backup;
mod browse;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use clap::ValueEnum;
use serenade_core::{SecretUrl, VideoId};
use serenade_innertube::{
    CookieJar, Place, Session, Tube, TubeError, history, parse,
    parse::{AudioFormat, PlayerAnswer},
    solver::{Challenges, PlayerScript, Solver},
};
use serenade_net::{Net, piece};
use tokio::runtime::Runtime;

use crate::{Failure, helper::Helper};

const TEST_SONG: &str = "gAjR4_CbPpQ";
const PIECE: u64 = 1 << 20;
const PREMIUM_ITAGS: [u16; 2] = [774, 141];
const NORMAL_ITAGS: [u16; 2] = [251, 140];
const HISTORY_CHECKS: u32 = 6;
const HISTORY_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Question {
    /// Does every kind of page open and a song play? Needs no account
    Browse,
    /// Does YouTube's script still solve? Needs no account
    Solver,
    /// Does YouTube's own player play in the helper process? Needs no account
    Backup,
    /// Does Google accept the sign-in window? (U1)
    Signin,
    /// Do the 256 kbit/s streams play? (U2)
    Premium,
    /// Where do the streams of a free account stop? (U3)
    FreeAccount,
    /// Does a play reach the account's history? (U4)
    History,
}

struct Signed {
    tube: Tube,
    solver: Solver,
}

pub fn run(questions: &[Question]) -> Result<(), Failure> {
    let asks = |wanted: &[Question]| questions.iter().any(|it| wanted.contains(it));
    let net = Net::new()?;
    let runtime = Runtime::new()?;
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/probe");
    if asks(&[Question::Browse]) {
        runtime.block_on(browse::ask(net.clone()))?;
    }
    if asks(&[Question::Backup]) {
        backup::ask(&data)?;
    }
    let needs_account = asks(&[
        Question::Signin,
        Question::Premium,
        Question::FreeAccount,
        Question::History,
    ]);
    if !needs_account && !asks(&[Question::Solver]) {
        return Ok(());
    }
    let solver = runtime.block_on(prepare(&net))?;
    if asks(&[Question::Solver]) {
        runtime.block_on(ask_solver(&solver))?;
    }
    if !needs_account {
        return Ok(());
    }
    println!("sign in with the account to test; the window closes by itself");
    let jar = CookieJar::new(Helper::start(&data)?.sign_in()?);
    println!(
        "cookies: signed in {}, LOGIN_INFO {}",
        jar.is_signed_in(),
        jar.has("LOGIN_INFO")
    );
    let signed = Signed {
        tube: Tube::new(net, Place::default(), Some(Session::new(jar))),
        solver,
    };
    runtime.block_on(signed.answer(questions))
}

async fn prepare(net: &Net) -> Result<Solver, TubeError> {
    let started = Instant::now();
    let solver = Solver::prepare(PlayerScript::fetch(net).await?).await?;
    println!(
        "solver: player {} with timestamp {}, prepared in {:.1} s",
        solver.version,
        solver.signature_timestamp,
        started.elapsed().as_secs_f32()
    );
    Ok(solver)
}

async fn ask_solver(solver: &Solver) -> Result<(), TubeError> {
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

fn describe(player: &PlayerAnswer) {
    println!(
        "player: {} {}",
        player.status,
        player.reason.as_deref().unwrap_or_default()
    );
    println!(
        "audio streams without an address: {}",
        player.audio_without_address
    );
    for format in &player.audio {
        println!(
            "  itag {:3}  {:>4} kbit/s  {:>9} bytes  signature {}  {}",
            format.itag,
            format.bitrate / 1000,
            format.length.unwrap_or_default(),
            format.url.signature.is_some(),
            format.mime
        );
    }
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

impl Signed {
    async fn answer(&self, questions: &[Question]) -> Result<(), Failure> {
        match self.sees_account().await {
            Ok(seen) => println!("U1: YouTube Music sees a signed-in account: {seen}"),
            Err(error) => println!("U1: no answer: {error}"),
        }
        let song = VideoId::parse(TEST_SONG).ok_or("the test song has a wrong id")?;
        let player = self
            .tube
            .account_player(&song, self.solver.signature_timestamp)
            .await?;
        describe(&player);
        if questions.contains(&Question::Premium) {
            self.play_all("U2", &player, &PREMIUM_ITAGS).await;
        }
        if questions.contains(&Question::FreeAccount) {
            self.play_all("U3", &player, &NORMAL_ITAGS).await;
        }
        if questions.contains(&Question::History)
            && let Err(error) = self.check_history(&song, &player).await
        {
            println!("U4: no answer: {error}");
        }
        Ok(())
    }

    async fn sees_account(&self) -> Result<bool, TubeError> {
        parse::is_signed_in(&self.tube.account_menu().await?)
    }

    async fn play_all(&self, question: &str, player: &PlayerAnswer, itags: &[u16]) {
        for itag in itags {
            let result = match player.format(*itag) {
                Some(format) => self
                    .load(format)
                    .await
                    .unwrap_or_else(|error| format!("no answer: {error}")),
                None => "is not offered".to_owned(),
            };
            println!("{question}: itag {itag} {result}");
        }
    }

    async fn load(&self, format: &AudioFormat) -> Result<String, Failure> {
        let total = format.length.ok_or("the stream has no length")?;
        let open = self
            .solver
            .solve(Challenges {
                n: format.url.n.clone(),
                signature: format.url.signature.clone(),
            })
            .await?;
        let url = format.url.unlock(open.n.as_ref(), open.signature.as_ref());
        Ok(load_all(self.tube.net(), &url, total).await)
    }

    async fn check_history(&self, song: &VideoId, player: &PlayerAnswer) -> Result<(), Failure> {
        let newest = history::recent(&self.tube).await?.into_iter().next();
        if newest.as_ref() == Some(song) {
            println!("U4: the test song is already the newest entry, play something else first");
            return Ok(());
        }
        let url = player
            .history_url
            .as_ref()
            .ok_or("the player answer has no history address")?;
        history::record(&self.tube, url).await?;
        for _ in 0..HISTORY_CHECKS {
            tokio::time::sleep(HISTORY_WAIT).await;
            if history::recent(&self.tube).await?.first() == Some(song) {
                println!("U4: the play is the newest entry in the account's history");
                return Ok(());
            }
        }
        println!("U4: the play did NOT reach the history within 30 s");
        Ok(())
    }
}
