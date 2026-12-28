#![forbid(unsafe_code)]

mod covers;
mod db;
mod error;
mod folders;
mod lyrics;
mod pages;
mod player;
mod seal;
mod searches;
mod secrets;
mod settings_file;
mod song_file;
mod songs;
mod store;
pub mod whole_file;

pub use covers::CoverStore;
pub use db::Recovery;
pub use error::StoreError;
pub use folders::Folders;
pub use lyrics::LyricsRecord;
pub use pages::KeptPage;
pub use player::PlayerRecord;
pub use secrets::Secrets;
pub use settings_file::SettingsFile;
pub use song_file::{Lost, Pin, PinKind, SongFile};
pub use songs::SongStore;
pub use store::Store;
