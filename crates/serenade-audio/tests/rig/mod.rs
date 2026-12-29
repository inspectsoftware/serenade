#![allow(dead_code)]

use std::time::{Duration, Instant};

use serenade_audio::{CHANNELS, Command, Engine, Event, Join, PlayState};
use serenade_core::{
    effects::Effects,
    stream::{LoadId, Stream},
};
use serenade_net::Net;
use serenade_testkit::{FakeDevices, SoundServer};
use tokio::sync::mpsc::UnboundedReceiver;

const LONGEST: Duration = Duration::from_secs(20);
const STEEPEST_TONE_STEP: f32 = 0.0145;
const ENCODER_SETTLES: usize = 2_000;
pub const ONE: LoadId = LoadId(1);
pub const TWO: LoadId = LoadId(2);

pub struct Rig {
    pub engine: Engine,
    pub events: UnboundedReceiver<Event>,
    pub server: SoundServer,
    pub devices: FakeDevices,
}

impl Rig {
    pub fn new() -> Self {
        Self::on(FakeDevices::plugged(&["speakers"]))
    }

    pub fn on(devices: FakeDevices) -> Self {
        let server = SoundServer::start();
        let net = Net::with_stand_in(server.address()).unwrap();
        let for_engine = devices.clone();
        let make = move |notice| for_engine.with_notice(notice);
        let (songs, runtime) = (server.songs().clone(), server.runtime().clone());
        let (engine, events) = Engine::start(net, songs, runtime, make).unwrap();
        Self {
            server,
            devices,
            engine,
            events,
        }
    }

    pub fn load(&self, load: LoadId, stream: &Stream) {
        self.load_at(load, stream, Duration::ZERO);
    }

    pub fn load_at(&self, load: LoadId, stream: &Stream, start: Duration) {
        self.engine.send(Command::Load {
            load,
            stream: stream.clone(),
            start,
            play: true,
        });
    }

    pub fn prepare(&self, load: LoadId, stream: &Stream, join: Join) {
        let stream = stream.clone();
        self.engine.send(Command::Prepare { load, stream, join });
    }

    pub fn set_effects(&self, effects: Effects) {
        self.engine.send(Command::SetEffects(effects));
    }

    pub fn next(&mut self) -> Event {
        let event = self.next_before(Instant::now() + LONGEST);
        event.expect("no event in time")
    }

    pub fn until(&mut self, wanted: &Event) -> Vec<Event> {
        let mut seen = Vec::new();
        let deadline = Instant::now() + LONGEST;
        while seen.last() != Some(wanted) {
            match self.next_before(deadline) {
                Some(event) => seen.push(event),
                None => panic!("{wanted:?} missing in {seen:?}"),
            }
        }
        seen
    }

    fn next_before(&mut self, deadline: Instant) -> Option<Event> {
        loop {
            if let Ok(event) = self.events.try_recv() {
                return Some(event);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn until_idle(&mut self) -> Vec<Event> {
        self.until(&Event::State(PlayState::Idle))
    }

    pub fn heard(&self) -> Vec<f32> {
        trimmed(&self.devices.played_on("speakers"))
    }
}

pub fn trimmed(sound: &[f32]) -> Vec<f32> {
    let block = 480 * CHANNELS;
    let is_silent = |block: &&[f32]| block.iter().all(|sample| *sample == 0.0);
    let before = sound.chunks(block).take_while(is_silent).count() * block;
    let after = sound.iter().rev().take_while(|sample| **sample == 0.0);
    let end = sound.len() - after.count();
    sound[before..end.max(before)].to_vec()
}

pub fn alone(stream: impl Fn(&SoundServer) -> Stream) -> Vec<f32> {
    let mut rig = Rig::new();
    let stream = stream(&rig.server);
    rig.load(ONE, &stream);
    rig.until_idle();
    rig.heard()
}

pub fn has_click(sound: &[f32]) -> bool {
    let after_the_encoder_settled = sound.iter().skip(ENCODER_SETTLES * CHANNELS);
    let left: Vec<f32> = after_the_encoder_settled
        .step_by(CHANNELS)
        .copied()
        .collect();
    left.windows(2)
        .any(|pair| (pair[1] - pair[0]).abs() > STEEPEST_TONE_STEP * 1.6)
}
