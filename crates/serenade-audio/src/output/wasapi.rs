use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, Thread},
};

use serenade_win::{ProAudio, use_com_on_this_thread};
use wasapi::{
    AudioClient, AudioClientProperties, AudioClock, AudioRenderClient, DeviceEnumerator,
    DeviceEventCallbacks, DeviceEventRegistration, DeviceState, Direction, Handle, SampleType,
    StreamCategory, StreamMode, WasapiError, WaveFormat,
};

use super::{Closed, Device, DeviceId, DeviceNews, Devices, Notice, Output};
use crate::{CHANNELS, RATE, speaker::Speaker};

const BUFFER_IN_100_NS: i64 = 400_000;
const EVENT_WAIT_MS: u32 = 200;
const MISSED_EVENTS_ACCEPTED: u32 = 10;
const BITS: usize = 32;
const BYTES_PER_SAMPLE: usize = BITS / 8;

type Outcome<T> = Result<T, WasapiError>;

pub struct WindowsDevices {
    enumerator: DeviceEnumerator,
    notice: Notice,
    _registration: Option<DeviceEventRegistration>,
}

impl WindowsDevices {
    pub fn new(notice: Notice) -> Outcome<Self> {
        let _ = use_com_on_this_thread();
        let enumerator = DeviceEnumerator::new()?;
        let registration = enumerator.register_notification_callback(callbacks(&notice));
        Ok(Self {
            enumerator,
            notice,
            _registration: registration.ok(),
        })
    }

    fn try_list(&self) -> Outcome<Vec<Device>> {
        let default = self.default_device();
        let collection = self.enumerator.get_device_collection(Direction::Render)?;
        let mut devices = Vec::new();
        for at in 0..collection.get_nbr_devices()? {
            let device = collection.get_device_at_index(at)?;
            let id = DeviceId(device.get_id()?);
            devices.push(Device {
                name: device.get_friendlyname()?,
                is_default: default.as_ref() == Some(&id),
                id,
            });
        }
        Ok(devices)
    }
}

fn callbacks(notice: &Notice) -> DeviceEventCallbacks {
    let mut callbacks = DeviceEventCallbacks::new();
    let [default, state, added, removed] = [(); 4].map(|()| notice.clone());
    callbacks.set_default_device_callback(move |_, _, _| default(DeviceNews::Changed));
    callbacks.set_device_state_callback(move |_, _| state(DeviceNews::Changed));
    callbacks.set_device_added_callback(move |_| added(DeviceNews::Changed));
    callbacks.set_device_removed_callback(move |_| removed(DeviceNews::Changed));
    callbacks
}

impl Devices for WindowsDevices {
    fn list(&self) -> Vec<Device> {
        self.try_list().unwrap_or_default()
    }

    fn default_device(&self) -> Option<DeviceId> {
        let device = self.enumerator.get_default_device(Direction::Render).ok()?;
        device.get_id().ok().map(DeviceId)
    }

    fn is_active(&self, device: &DeviceId) -> bool {
        let state = self
            .enumerator
            .get_device(&device.0)
            .and_then(|device| device.get_state());
        matches!(state, Ok(DeviceState::Active))
    }

    fn open(&self, device: &DeviceId, speaker: Speaker) -> Box<dyn Output> {
        let closing = Arc::new(AtomicBool::new(false));
        let (device, notice, is_closing) = (device.clone(), self.notice.clone(), closing.clone());
        let thread = thread::Builder::new()
            .name("serenade-speaker".to_owned())
            .spawn(move || {
                let mut speaker = speaker;
                let ended = play(&device, &mut speaker, &notice, &is_closing);
                let why = ended.err().map_or(Closed::Asked, reason);
                notice(DeviceNews::Returned { speaker, why });
            })
            .expect("Windows starts a thread");
        Box::new(WindowsOutput {
            closing,
            thread: thread.thread().clone(),
        })
    }
}

struct WindowsOutput {
    closing: Arc<AtomicBool>,
    thread: Thread,
}

impl Output for WindowsOutput {
    fn wake(&self) {
        self.thread.unpark();
    }

    fn close(&self) {
        self.closing.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

fn play(
    device: &DeviceId,
    speaker: &mut Speaker,
    notice: &Notice,
    closing: &AtomicBool,
) -> Outcome<()> {
    let _priority = ProAudio::for_this_thread();
    let _ = use_com_on_this_thread();
    let mut line = Line::open(device)?;
    notice(DeviceNews::Opened);
    let mut missed = 0;
    while !closing.load(Ordering::Acquire) {
        let queued = line.queued()?;
        if speaker.is_resting(queued) {
            line.client.stop_stream()?;
            while speaker.is_resting(queued) && !closing.load(Ordering::Acquire) {
                thread::park();
            }
            line.restart()?;
            continue;
        }
        line.top_up(speaker, queued)?;
        match line.event.wait_for_event(EVENT_WAIT_MS) {
            Ok(()) => missed = 0,
            Err(error) if missed >= MISSED_EVENTS_ACCEPTED => return Err(error),
            Err(_) => missed += 1,
        }
    }
    line.client.stop_stream()
}

struct Line {
    client: AudioClient,
    render: AudioRenderClient,
    clock: AudioClock,
    ticks_per_second: u64,
    event: Handle,
    written: u64,
    samples: Vec<f32>,
    bytes: Vec<u8>,
}

impl Line {
    fn open(device: &DeviceId) -> Outcome<Self> {
        let device = DeviceEnumerator::new()?.get_device(&device.0)?;
        let mut client = device.get_iaudioclient()?;
        let music = AudioClientProperties::new().set_category(StreamCategory::Media);
        let _ = client.set_properties(music);
        let rate = RATE as usize;
        let format = WaveFormat::new(BITS, BITS, SampleType::Float, rate, CHANNELS, None);
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: BUFFER_IN_100_NS,
        };
        client.initialize_client(&format, Direction::Render, mode, None)?;
        let clock = client.get_audioclock()?;
        let samples = client.get_buffer_size()? as usize * CHANNELS;
        let line = Self {
            event: client.set_get_eventhandle()?,
            render: client.get_audiorenderclient()?,
            ticks_per_second: clock.get_frequency()?.max(1),
            clock,
            client,
            written: 0,
            samples: vec![0.0; samples],
            bytes: vec![0; samples * BYTES_PER_SAMPLE],
        };
        line.client.start_stream()?;
        Ok(line)
    }

    fn restart(&mut self) -> Outcome<()> {
        self.client.reset_stream()?;
        self.written = 0;
        self.client.start_stream()
    }

    fn queued(&self) -> Outcome<u64> {
        let (position, _) = self.clock.get_position()?;
        let played = u128::from(position) * u128::from(RATE) / u128::from(self.ticks_per_second);
        Ok(self.written.saturating_sub(played as u64))
    }

    fn top_up(&mut self, speaker: &mut Speaker, queued: u64) -> Outcome<()> {
        let frames = self.client.get_available_space_in_frames()? as usize;
        let samples = &mut self.samples[..frames * CHANNELS];
        speaker.fill(samples, queued);
        let bytes = &mut self.bytes[..frames * CHANNELS * BYTES_PER_SAMPLE];
        let slots = bytes.as_chunks_mut::<BYTES_PER_SAMPLE>().0;
        for (slot, sample) in slots.iter_mut().zip(samples) {
            *slot = sample.to_le_bytes();
        }
        self.written += frames as u64;
        self.render.write_to_device(bytes, None)
    }
}

fn reason(error: WasapiError) -> Closed {
    let WasapiError::Windows(windows) = &error else {
        return match error {
            WasapiError::EventTimeout => Closed::Lost,
            other => Closed::Failed(other.to_string()),
        };
    };
    match windows.code() {
        wasapi::AUDCLNT_E_DEVICE_IN_USE | wasapi::AUDCLNT_E_EXCLUSIVE_MODE_ONLY => Closed::Busy,
        wasapi::AUDCLNT_E_DEVICE_INVALIDATED
        | wasapi::AUDCLNT_E_RESOURCES_INVALIDATED
        | wasapi::AUDCLNT_E_SERVICE_NOT_RUNNING => Closed::Lost,
        _ => Closed::Failed(windows.message()),
    }
}
