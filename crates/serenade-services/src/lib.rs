#![forbid(unsafe_code)]

pub mod accounts;
pub mod feed;
mod keys;
pub mod lyrics;

pub use serenade_innertube::Loan;

pub use accounts::{Account, AccountNews, Accounts, AccountsView, SignInError, Standing};
pub use feed::{Cause, Feed, FeedError};
pub use keys::{BrokenKey, Keys};
pub use lyrics::{LyricsFinder, LyricsMatch, SongLyrics};
