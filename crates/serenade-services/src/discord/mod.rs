mod activity;
mod pipe;

use std::{io, time::Duration};

use serenade_core::{broadcast::Broadcast, settings::DiscordChoice};
use tokio::{
    runtime::Handle,
    sync::watch,
    time::{Instant, sleep, sleep_until, timeout},
};

use self::{activity::Activity, pipe::Pipe};
use crate::steady::steadily;

const DISCORD: &str = r"\\?\pipe\discord-ipc-";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiscordState {
    /// There is nothing to show.
    #[default]
    Resting,
    NotFound,
    Connected,
}

/// How to reach Discord, and how often.
#[derive(Clone, Debug)]
pub struct DiscordLine {
    /// The public number of this app at Discord.
    pub application: String,
    pub pipe: String,
    pub before_asking_again: Duration,
    pub between_updates: Duration,
    pub longest_answer: Duration,
}

#[derive(Clone)]
struct Wanted {
    broadcast: watch::Receiver<Broadcast>,
    choice: watch::Receiver<DiscordChoice>,
}

struct Closed;

impl DiscordLine {
    pub fn to(application: &str) -> Self {
        Self {
            application: application.to_owned(),
            pipe: DISCORD.to_owned(),
            before_asking_again: Duration::from_secs(30),
            between_updates: Duration::from_secs(5),
            longest_answer: Duration::from_secs(10),
        }
    }

    /// Shows on Discord what plays, for as long as somebody tells it.
    pub fn open(
        self,
        work: &Handle,
        broadcast: watch::Receiver<Broadcast>,
        choice: watch::Receiver<DiscordChoice>,
    ) -> watch::Receiver<DiscordState> {
        let (tell, told) = watch::channel(DiscordState::default());
        let wanted = Wanted { broadcast, choice };
        work.spawn(async move {
            steadily("discord", || async {
                let _ = self.keep(wanted.clone(), &tell).await;
            })
            .await;
        });
        told
    }

    async fn keep(
        &self,
        mut wanted: Wanted,
        state: &watch::Sender<DiscordState>,
    ) -> Result<(), Closed> {
        let mut next_update = Instant::now();
        loop {
            while wanted.now().is_none() {
                state.send_replace(DiscordState::Resting);
                wanted.changed().await?;
            }
            let opening = Pipe::open(&self.pipe, &self.application);
            let opened = timeout(self.longest_answer, opening).await;
            if let Ok(Ok(pipe)) = opened {
                state.send_replace(DiscordState::Connected);
                match self.talk(pipe, &mut wanted, &mut next_update).await? {
                    Ok(()) => continue,
                    Err(error) => tracing::info!(%error, "Discord is gone"),
                }
            }
            state.send_replace(DiscordState::NotFound);
            let again = sleep(self.before_asking_again);
            tokio::pin!(again);
            while wanted.now().is_some() {
                tokio::select! {
                    () = &mut again => break,
                    changed = wanted.changed() => changed?,
                }
            }
        }
    }

    /// Tells Discord every change until there is nothing left to show.
    async fn talk(
        &self,
        mut pipe: Pipe,
        wanted: &mut Wanted,
        next_update: &mut Instant,
    ) -> Result<io::Result<()>, Closed> {
        let mut shown = None;
        loop {
            let Some(activity) = wanted.now() else {
                return Ok(pipe.show(None).await);
            };
            let is_new = shown.as_ref() != Some(&activity);
            if is_new && Instant::now() >= *next_update {
                if let Err(error) = pipe.show(Some(activity.to_json())).await {
                    return Ok(Err(error));
                }
                *next_update = Instant::now() + self.between_updates;
                shown = Some(activity);
                continue;
            }
            tokio::select! {
                changed = wanted.changed() => changed?,
                () = sleep_until(*next_update), if is_new => {}
                said = pipe.hear() => match said {
                    Ok(said) if said.evt.as_deref() == Some("ERROR") => {
                        tracing::warn!(why = %said.data, "Discord does not take the status");
                    }
                    Ok(_) => {}
                    Err(error) => return Ok(Err(error)),
                },
            }
        }
    }
}

impl Wanted {
    fn now(&mut self) -> Option<Activity> {
        let choice = *self.choice.borrow_and_update();
        Activity::of(&self.broadcast.borrow_and_update(), choice)
    }

    async fn changed(&mut self) -> Result<(), Closed> {
        let changed = tokio::select! {
            changed = self.broadcast.changed() => changed,
            changed = self.choice.changed() => changed,
        };
        changed.map_err(|_| Closed)
    }
}
