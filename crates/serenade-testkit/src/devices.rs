use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serenade_audio::{
    CHANNELS, Closed, Device, DeviceId, DeviceNews, Devices, Notice, Output, Speaker,
};

const BLOCK: usize = 480;
const LENGTH_OF_A_BLOCK: Duration = Duration::from_millis(10);
const NAP: Duration = Duration::from_millis(1);
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub struct FakeDevices {
    state: Arc<Mutex<State>>,
    notice: Arc<Mutex<Option<Notice>>>,
}

#[derive(Default)]
struct State {
    plugged: Vec<DeviceId>,
    default: Option<DeviceId>,
    played: Vec<(DeviceId, Vec<f32>)>,
    changes_format: bool,
    is_busy: bool,
    is_as_slow_as_real_ones: bool,
}

impl FakeDevices {
    pub fn plugged(names: &[&str]) -> Self {
        let devices = Self::default();
        for name in names {
            devices.plug(name);
        }
        devices
    }

    pub fn in_real_time(self) -> Self {
        self.lock().is_as_slow_as_real_ones = true;
        self
    }

    pub fn with_notice(&self, notice: Notice) -> Self {
        *self.notice.lock().unwrap_or_else(PoisonError::into_inner) = Some(notice);
        self.clone()
    }

    pub fn plug(&self, name: &str) {
        let device = DeviceId(name.to_owned());
        let mut state = self.lock();
        state.plugged.push(device.clone());
        state.default.get_or_insert(device);
        drop(state);
        self.tell_change();
    }

    pub fn unplug(&self, name: &str) {
        let mut state = self.lock();
        state.plugged.retain(|device| device.0 != name);
        state.default = state.plugged.first().cloned();
        drop(state);
        self.tell_change();
    }

    pub fn make_default(&self, name: &str) {
        self.lock().default = Some(DeviceId(name.to_owned()));
        self.tell_change();
    }

    pub fn change_format(&self) {
        self.lock().changes_format = true;
    }

    pub fn hold_exclusively(&self, held: bool) {
        self.lock().is_busy = held;
    }

    pub fn played_on(&self, name: &str) -> Vec<f32> {
        let state = self.lock();
        let on_device = state.played.iter().filter(|(device, _)| device.0 == name);
        on_device.flat_map(|(_, sound)| sound).copied().collect()
    }

    pub fn openings(&self) -> usize {
        self.lock().played.len()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, news: DeviceNews) {
        let notice = self.notice.lock().unwrap_or_else(PoisonError::into_inner);
        let notice = notice.clone();
        if let Some(notice) = notice {
            notice(news);
        }
    }

    fn tell_change(&self) {
        self.tell(DeviceNews::Changed);
    }

    fn play(&self, device: &DeviceId, speaker: &mut Speaker, closing: &AtomicBool) -> Closed {
        if self.lock().is_busy {
            return Closed::Busy;
        }
        let turn = {
            let mut state = self.lock();
            state.played.push((device.clone(), Vec::new()));
            state.played.len() - 1
        };
        self.tell(DeviceNews::Opened);
        let mut block = vec![0.0; BLOCK * CHANNELS];
        let mut waiting_since = Instant::now();
        while !closing.load(Ordering::Acquire) {
            if speaker.is_resting(0) {
                thread::park_timeout(PATIENCE);
                waiting_since = Instant::now();
                continue;
            }
            if !speaker.is_ready(BLOCK) && waiting_since.elapsed() < PATIENCE {
                thread::sleep(NAP);
                continue;
            }
            speaker.fill(&mut block, 0);
            waiting_since = Instant::now();
            let mut state = self.lock();
            if std::mem::take(&mut state.changes_format) || !state.plugged.contains(device) {
                return Closed::Lost;
            }
            state.played[turn].1.extend_from_slice(&block);
            if state.is_as_slow_as_real_ones {
                drop(state);
                thread::sleep(LENGTH_OF_A_BLOCK);
            }
        }
        Closed::Asked
    }
}

impl Devices for FakeDevices {
    fn list(&self) -> Vec<Device> {
        let state = self.lock();
        let device = |id: &DeviceId| Device {
            id: id.clone(),
            name: id.0.clone(),
            is_default: state.default.as_ref() == Some(id),
        };
        state.plugged.iter().map(device).collect()
    }

    fn default_device(&self) -> Option<DeviceId> {
        self.lock().default.clone()
    }

    fn is_active(&self, device: &DeviceId) -> bool {
        self.lock().plugged.contains(device)
    }

    fn open(&self, device: &DeviceId, speaker: Speaker) -> Box<dyn Output> {
        let closing = Arc::new(AtomicBool::new(false));
        let (devices, device, is_closing) = (self.clone(), device.clone(), closing.clone());
        let thread = thread::spawn(move || {
            let mut speaker = speaker;
            let why = devices.play(&device, &mut speaker, &is_closing);
            devices.tell(DeviceNews::Returned { speaker, why });
        });
        Box::new(FakeOutput {
            closing,
            thread: thread.thread().clone(),
        })
    }
}

struct FakeOutput {
    closing: Arc<AtomicBool>,
    thread: thread::Thread,
}

impl Output for FakeOutput {
    fn wake(&self) {
        self.thread.unpark();
    }

    fn close(&self) {
        self.closing.store(true, Ordering::Release);
        self.thread.unpark();
    }
}
