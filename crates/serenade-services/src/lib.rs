#![forbid(unsafe_code)]

pub mod accounts;
pub mod feed;
mod keys;
pub mod lyrics;
mod sponsorblock;

use serenade_core::brand;
pub use serenade_innertube::Loan;

pub use accounts::{Account, AccountNews, Accounts, AccountsView, SignInError, Standing};
pub use feed::{Cause, Feed, FeedError};
pub use keys::{BrokenKey, Keys};
pub use lyrics::{LyricsFinder, LyricsMatch, SongLyrics};
pub use sponsorblock::SponsorBlock;

fn user_agent() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("{}/{version} ({})", brand::NAME, brand::REPOSITORY)
}
