#![forbid(unsafe_code)]

mod devices;
mod fixtures;
mod provider;
mod songs;
mod sound_server;
mod store;
mod tones;

pub use devices::FakeDevices;
pub use fixtures::{fixture, fixture_names, save_fixture};
pub use provider::FakeProvider;
pub use songs::song;
pub use sound_server::{SoundServer, Trouble};
pub use store::TemporaryStore;
pub use tones::{FRAMES_IN_A, FRAMES_IN_BOTH, noise_db, perfect_tone, tone};
