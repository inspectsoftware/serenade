#![forbid(unsafe_code)]

mod devices;
mod fixtures;
mod sound_server;
mod tones;

pub use devices::FakeDevices;
pub use fixtures::{fixture, fixture_names, save_fixture};
pub use sound_server::{SoundServer, Trouble};
pub use tones::{FRAMES_IN_A, FRAMES_IN_BOTH, noise_db, perfect_tone, tone};
