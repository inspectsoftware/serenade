#![forbid(unsafe_code)]

pub mod accounts;
mod discord;
pub mod feed;
mod keys;
mod local;
pub mod lyrics;
mod scrobble;
mod signed;
mod sponsorblock;
mod steady;
pub mod update;

use serenade_core::{Version, brand};
pub use serenade_innertube::Loan;

pub use accounts::{Account, AccountNews, Accounts, AccountsView, SignInError, Standing};
pub use discord::{DiscordLine, DiscordState};
pub use feed::{Feed, FeedError};
pub use keys::{BrokenKey, Keys};
pub use local::{Door, LocalCommand, LocalConnection, LocalState};
pub use lyrics::{LyricsFinder, LyricsMatch, SongLyrics};
pub use scrobble::{
    JoinError, LastFmKeys, ListenAccount, ListenAccounts, Pace as ScrobblePace, Scrobbler,
};
pub use signed::{Cause, FetchError};
pub use sponsorblock::SponsorBlock;
pub use update::{Update, UpdateError, Updates};

fn user_agent() -> String {
    format!("{}/{} ({})", brand::NAME, Version::own(), brand::REPOSITORY)
}
