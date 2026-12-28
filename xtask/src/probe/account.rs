use std::sync::Arc;

use serenade_core::{Cookie, VideoId, account::AccountId, provider::Purpose};
use serenade_innertube::{
    Session, Tube, TubeError, history,
    parse::{AudioFormat, PlayerAnswer},
    solver::{Challenges, Solver},
};
use serenade_net::Net;
use serenade_services::Accounts;
use serenade_store::{Folders, Secrets, Store};

use super::{
    NORMAL_ITAGS, Question, Questions, TEST_SONG, changes, library, load_all, prepare,
    sooner_or_later,
};
use crate::{Failure, accounts};

const PREMIUM_ITAGS: [u16; 2] = [774, 141];
const NEW_SIGN_INS: [&str; 4] = ["new-1", "new-2", "new-3", "new-4"];

struct Signed {
    tube: Arc<Tube>,
    session: Session,
    song: VideoId,
}

/// Keeps a sign-in before anything can go wrong with it.
pub fn put_aside(secrets: &Secrets, cookies: &[Cookie]) -> Result<(), Failure> {
    for name in NEW_SIGN_INS {
        if secrets.read(name)?.is_none() {
            return Ok(secrets.write(name, &serde_json::to_vec(cookies)?)?);
        }
    }
    Err("too many sign-ins wait to be used".into())
}

async fn use_new(secrets: &Secrets, accounts: &Accounts) -> Result<(), Failure> {
    for name in NEW_SIGN_INS {
        if let Some(cookies) = secrets.read(name)? {
            accounts.add(serde_json::from_slice(&cookies)?, 0).await?;
            secrets.remove(name)?;
        }
    }
    Ok(())
}

pub async fn ask(
    wanted: &Questions,
    folders: &Folders,
    net: Net,
    tube: Arc<Tube>,
    secrets: &Secrets,
) -> Result<(), Failure> {
    let (store, _) = Store::open(&folders.database())?;
    let (accounts, _) = accounts::open(&net, &tube, &store, folders).await?;
    let outcome = match use_new(secrets, &accounts).await {
        Ok(()) => answer(wanted, &net, &tube, &accounts).await,
        Err(error) => Err(error),
    };
    accounts.close();
    outcome
}

async fn answer(
    wanted: &Questions,
    net: &Net,
    tube: &Arc<Tube>,
    accounts: &Accounts,
) -> Result<(), Failure> {
    let asks = |question: Question| wanted.questions.contains(&question);
    if let Some(account) = wanted.account {
        accounts.switch(Some(AccountId(account))).await;
    }
    if asks(Question::Signin) || asks(Question::Accounts) {
        list(tube, accounts).await;
    }
    let signed = Signed {
        tube: tube.clone(),
        session: tube.session().ok_or("no account listens, sign in first")?,
        song: VideoId::parse(TEST_SONG).ok_or("the test song has a wrong id")?,
    };
    if asks(Question::Library) {
        library::ask(tube, wanted.save.as_deref()).await?;
    }
    if asks(Question::Changes) {
        changes::ask(tube, &signed.session).await?;
    }
    if asks(Question::Premium) || asks(Question::FreeAccount) {
        let solver = prepare(net).await?;
        let itags = if asks(Question::Premium) {
            PREMIUM_ITAGS
        } else {
            NORMAL_ITAGS
        };
        signed.play_all(&solver, &itags).await?;
    }
    if asks(Question::History) {
        signed.check_history().await?;
    }
    Ok(())
}

async fn list(tube: &Tube, accounts: &Accounts) {
    let view = accounts.view().borrow().clone();
    for account in &view.accounts {
        let listens = if view.active == Some(account.id) {
            let session = tube.session();
            let tier = match &session {
                Some(session) => tube.tier_of(session).await,
                None => Err(TubeError::Expired),
            };
            match tier {
                Ok(tier) => format!(" (listens, YouTube says {tier:?})"),
                Err(error) => format!(" (listens, but {error})"),
            }
        } else {
            String::new()
        };
        println!("{}{listens}", accounts::describe(account));
    }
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

impl Signed {
    async fn play_all(&self, solver: &Solver, itags: &[u16]) -> Result<(), Failure> {
        let timestamp = Some(solver.signature_timestamp);
        let player = self
            .tube
            .account_player(&self.session, &self.song, timestamp, Purpose::Play)
            .await?;
        describe(&player);
        for itag in itags {
            let result = match player.format(*itag) {
                Some(format) => self
                    .load(solver, format)
                    .await
                    .unwrap_or_else(|error| format!("no answer: {error}")),
                None => "is not offered".to_owned(),
            };
            println!("itag {itag} {result}");
        }
        Ok(())
    }

    async fn load(&self, solver: &Solver, format: &AudioFormat) -> Result<String, Failure> {
        let total = format.length.ok_or("the stream has no length")?;
        let open = solver
            .solve(Challenges {
                n: format.url.n.clone(),
                signature: format.url.signature.clone(),
            })
            .await?;
        let url = format.url.unlock(open.n.as_ref(), open.signature.as_ref());
        Ok(load_all(self.tube.net(), &url, total).await)
    }

    async fn check_history(&self) -> Result<(), Failure> {
        let (tube, song) = (&*self.tube, &self.song);
        let newest = history::recent(tube).await?.into_iter().next();
        if newest.as_ref() == Some(song) {
            changes::forget(tube, song).await?;
        }
        history::record(tube, &self.session, song).await?;
        sooner_or_later("the play in the history", async || {
            Ok(history::recent(tube).await?.first() == Some(song))
        })
        .await?;
        println!("the play is the newest entry in the account's history");
        changes::forget(tube, song).await?;
        println!("the play has left the history again");
        Ok(())
    }
}
