#![forbid(unsafe_code)]

mod accounts;
mod covers;
mod db;
mod error;
mod folders;
mod lyrics;
mod outbox;
mod pages;
mod player;
mod seal;
mod searches;
mod secrets;
mod settings_file;
mod song_file;
mod songs;
mod store;
mod taste;
pub mod whole_file;

pub use accounts::{AccountRecord, AccountsRecord};
pub use covers::CoverStore;
pub use db::Recovery;
pub use error::StoreError;
pub use folders::Folders;
pub use lyrics::LyricsRecord;
pub use outbox::WaitingWish;
pub use pages::KeptPage;
pub use player::PlayerRecord;
pub use secrets::Secrets;
pub use settings_file::SettingsFile;
pub use song_file::{Lost, Pin, PinKind, SongFile};
pub use songs::SongStore;
pub use store::Store;
pub use taste::Play;
