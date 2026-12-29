#![forbid(unsafe_code)]

mod decode;
mod download;
mod effects;
mod engine;
mod opus;
mod output;
mod resample;
mod source;
mod speaker;
mod track;

pub use download::{CannotDownload, Downloads};
pub use engine::{Command, DeviceState, Engine, Event, Join, PlayState};
pub use output::{
    Closed, Device, DeviceChoice, DeviceId, DeviceNews, Devices, Notice, Output, WindowsDevices,
};
pub use speaker::Speaker;

pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
