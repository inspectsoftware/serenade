mod core;
mod fade;
mod finish;
mod outlet;
mod reel;
mod song;
mod timeline;

use std::{
    io,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};

use crossbeam_channel::{Sender, unbounded};
use serenade_core::{
    Volume,
    cuts::Cuts,
    effects::Effects,
    stream::{LoadId, Stream, Why},
};
use serenade_net::Net;
use serenade_store::SongStore;
use tokio::{
    runtime::Handle,
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
};

use self::core::Core;
use crate::output::{Device, DeviceChoice, DeviceId, DeviceNews, Devices, Notice};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Album,
    Other,
}

#[derive(Clone, Debug)]
pub enum Command {
    Load {
        load: LoadId,
        stream: Stream,
        start: Duration,
        play: bool,
    },
    Prepare {
        load: LoadId,
        stream: Stream,
        join: Join,
    },
    Unprepare,
    Replace {
        load: LoadId,
        stream: Stream,
    },
    Cut {
        load: LoadId,
        cuts: Cuts,
    },
    Play,
    Pause,
    Seek(Duration),
    Skip,
    Stop,
    SetVolume(Volume),
    SetEffects(Effects),
    SetDevice(DeviceChoice),
    PauseOnLoss(bool),
    ListDevices,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Idle,
    Loading,
    Playing,
    Paused,
    Reconnecting,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceState {
    Open(DeviceId),
    NoDevice,
    Vanished,
    Busy(DeviceId),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    NeedStream {
        load: LoadId,
        why: Why,
    },
    NearEnd(LoadId),
    Started(LoadId),
    Ended(LoadId),
    State(PlayState),
    PausedItself,
    Position {
        load: LoadId,
        at: Duration,
        rate: f64,
    },
    Device(DeviceState),
    Devices(Vec<Device>),
}

enum Input {
    Command(Command),
    Trouble { source: u64, why: Why },
    Devices(DeviceNews),
    Quit,
}

pub struct Engine {
    inputs: Sender<Input>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start<D: Devices + 'static>(
        net: Net,
        songs: SongStore,
        runtime: Handle,
        devices: impl FnOnce(Notice) -> D + Send + 'static,
    ) -> io::Result<(Self, UnboundedReceiver<Event>)> {
        let (inputs, arriving) = unbounded();
        let (events, receiver) = unbounded_channel();
        let own_inputs = inputs.clone();
        let thread = thread::Builder::new()
            .name("serenade-engine".to_owned())
            .spawn(move || {
                let news = own_inputs.clone();
                let notice: Notice = Arc::new(move |about| {
                    let _ = news.send(Input::Devices(about));
                });
                Core::new(net, songs, runtime, own_inputs, events, devices(notice)).run(&arriving);
            })?;
        let engine = Self {
            inputs,
            thread: Some(thread),
        };
        Ok((engine, receiver))
    }

    pub fn send(&self, command: Command) {
        let _ = self.inputs.send(Input::Command(command));
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.inputs.send(Input::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
