#![forbid(unsafe_code)]

pub mod feed;
mod keys;
pub mod lyrics;

pub use feed::{Cause, Feed, FeedError};
pub use keys::{BrokenKey, Keys};
pub use lyrics::{LyricsFinder, LyricsMatch, SongLyrics};
