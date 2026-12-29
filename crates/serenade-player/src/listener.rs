use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use serenade_core::{VideoId, account::AccountId, catalogue::Song, listen::Track};
use serenade_services::{Accounts, Loan, Scrobbler};

/// What the player needs to know about the one who listens.
pub trait Listener: Send + Sync {
    /// The account whose sign-in works, if one listens.
    fn account(&self) -> Option<AccountId>;

    fn dislikes(&self, song: &VideoId) -> bool;

    /// Adds a play to the history of an account, or to the one on this computer.
    fn keep_play(&self, account: Option<AccountId>, song: Arc<Song>);

    /// The sign-in for YouTube's own player. Nobody else may renew it until the pass is
    /// dropped.
    fn lend(&self) -> Option<Pass>;
}

pub struct Pass {
    pub account: AccountId,
    pub loan: Loan,
    pub auth_user: u32,
    pub page_id: Option<String>,
}

/// Tells the listening websites what is heard. It hears nothing in private mode.
pub trait Reporter: Send + Sync {
    fn starts(&self, song: &Song, length: Option<Duration>);

    /// Enough of a song was heard, which started a while ago.
    fn counts(&self, song: &Song, length: Option<Duration>, since: Instant);
}

impl Reporter for Scrobbler {
    fn starts(&self, song: &Song, length: Option<Duration>) {
        if let Some(track) = Track::of(song, length) {
            self.tell_playing(track);
        }
    }

    fn counts(&self, song: &Song, length: Option<Duration>, since: Instant) {
        if let Some(track) = Track::of(song, length) {
            self.add_listen(track, since);
        }
    }
}

impl Listener for Accounts {
    fn account(&self) -> Option<AccountId> {
        self.listening()
    }

    fn dislikes(&self, song: &VideoId) -> bool {
        Accounts::dislikes(self, song)
    }

    fn keep_play(&self, account: Option<AccountId>, song: Arc<Song>) {
        Accounts::keep_play(self, account, song);
    }

    fn lend(&self) -> Option<Pass> {
        let (loan, account) = Accounts::lend(self)?;
        Some(Pass {
            account: account.id,
            loan,
            auth_user: account.channel.auth_user,
            page_id: account.channel.page_id,
        })
    }
}
