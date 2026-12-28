mod wasapi;

use std::sync::Arc;

pub use wasapi::WindowsDevices;

use crate::speaker::Speaker;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeviceId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DeviceChoice {
    #[default]
    WindowsDefault,
    Chosen(DeviceId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Closed {
    Asked,
    Lost,
    Busy,
    Failed(String),
}

pub enum DeviceNews {
    Changed,
    Opened,
    Returned { speaker: Speaker, why: Closed },
}

pub type Notice = Arc<dyn Fn(DeviceNews) + Send + Sync>;

pub trait Devices {
    fn list(&self) -> Vec<Device>;
    fn default_device(&self) -> Option<DeviceId>;
    fn is_active(&self, device: &DeviceId) -> bool;
    fn open(&self, device: &DeviceId, speaker: Speaker) -> Box<dyn Output>;
}

pub trait Output {
    fn wake(&self);
    fn close(&self);
}
