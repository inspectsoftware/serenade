#![forbid(unsafe_code)]

pub mod accounts;
mod discord;
pub mod feed;
mod keys;
mod local;
pub mod lyrics;
mod scrobble;
mod sponsorblock;
mod steady;

use serenade_core::brand;
pub use serenade_innertube::Loan;

pub use accounts::{Account, AccountNews, Accounts, AccountsView, SignInError, Standing};
pub use discord::{DiscordLine, DiscordState};
pub use feed::{Cause, Feed, FeedError};
pub use keys::{BrokenKey, Keys};
pub use local::{Door, LocalCommand, LocalConnection, LocalState};
pub use lyrics::{LyricsFinder, LyricsMatch, SongLyrics};
pub use scrobble::{
    JoinError, LastFmKeys, ListenAccount, ListenAccounts, Pace as ScrobblePace, Scrobbler,
};
pub use sponsorblock::SponsorBlock;

fn user_agent() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("{}/{version} ({})", brand::NAME, brand::REPOSITORY)
}
