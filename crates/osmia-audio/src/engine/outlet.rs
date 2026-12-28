use std::time::{Duration, Instant};

use crate::{
    DeviceState,
    output::{Closed, DeviceChoice, DeviceId, Devices, Output},
    speaker::Speaker,
};

const SETTLE: Duration = Duration::from_millis(300);
const REOPEN: Duration = Duration::from_millis(100);
const BUSY_RETRY: Duration = Duration::from_secs(5);

struct Open {
    device: DeviceId,
    output: Box<dyn Output>,
    has_vanished: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reaction {
    pub must_pause: bool,
    pub state: Option<DeviceState>,
}

impl Reaction {
    fn pause(state: DeviceState) -> Self {
        Self {
            must_pause: true,
            state: Some(state),
        }
    }

    fn tell(state: DeviceState) -> Self {
        Self {
            must_pause: false,
            state: Some(state),
        }
    }
}

pub struct Outlet<D> {
    devices: D,
    choice: DeviceChoice,
    pauses_on_loss: bool,
    is_wanted: bool,
    speaker: Option<Speaker>,
    open: Option<Open>,
    look_again_at: Option<Instant>,
    try_again_at: Option<Instant>,
}

impl<D: Devices> Outlet<D> {
    pub fn new(devices: D, speaker: Speaker) -> Self {
        Self {
            devices,
            choice: DeviceChoice::default(),
            pauses_on_loss: true,
            is_wanted: false,
            speaker: Some(speaker),
            open: None,
            look_again_at: None,
            try_again_at: None,
        }
    }

    pub fn devices(&self) -> &D {
        &self.devices
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn deadline(&self) -> Option<Instant> {
        let retry = self.try_again_at.filter(|_| self.is_wanted);
        self.look_again_at.into_iter().chain(retry).min()
    }

    pub fn pause_on_loss(&mut self, pauses: bool) {
        self.pauses_on_loss = pauses;
    }

    pub fn choose(&mut self, choice: DeviceChoice) {
        self.choice = choice;
        self.look_again_at = Some(Instant::now());
        self.try_again_at = None;
    }

    pub fn play(&mut self) -> Reaction {
        self.is_wanted = true;
        match &self.open {
            Some(open) => {
                open.output.wake();
                Reaction::default()
            }
            None => self.open_if_due(Instant::now()),
        }
    }

    pub fn pause(&mut self) {
        self.is_wanted = false;
    }

    pub fn close(&mut self) {
        if let Some(open) = &self.open {
            open.output.close();
        }
    }

    pub fn devices_changed(&mut self, now: Instant) {
        self.look_again_at.get_or_insert(now + SETTLE);
    }

    pub fn returned(&mut self, speaker: Speaker, why: Closed, now: Instant) -> Reaction {
        self.speaker = Some(speaker);
        let Some(open) = self.open.take() else {
            return Reaction::default();
        };
        match why {
            _ if open.has_vanished => self.open_if_due(now),
            Closed::Asked => self.open_if_due(now),
            Closed::Lost if self.devices.is_active(&open.device) => {
                self.try_again_at = Some(now + REOPEN);
                Reaction::default()
            }
            Closed::Lost => self.vanished(now),
            Closed::Busy => {
                self.try_again_at = Some(now + BUSY_RETRY);
                Reaction::tell(DeviceState::Busy(open.device))
            }
            Closed::Failed(text) => {
                self.try_again_at = Some(now + BUSY_RETRY);
                Reaction::tell(DeviceState::Failed(text))
            }
        }
    }

    pub fn tick(&mut self, now: Instant) -> Reaction {
        if self.look_again_at.is_some_and(|at| at <= now) {
            self.look_again_at = None;
            return self.look_again(now);
        }
        if self.is_wanted && self.try_again_at.is_some_and(|at| at <= now) {
            return self.open_if_due(now);
        }
        Reaction::default()
    }

    fn look_again(&mut self, now: Instant) -> Reaction {
        let target = self.target();
        let Some(open) = &mut self.open else {
            return self.open_if_due(now);
        };
        if open.has_vanished {
            return Reaction::default();
        }
        if !self.devices.is_active(&open.device) {
            open.has_vanished = true;
            open.output.close();
            return self.vanished(now);
        }
        if target.is_some_and(|target| target != open.device) {
            open.output.close();
        }
        Reaction::default()
    }

    fn vanished(&mut self, now: Instant) -> Reaction {
        if self.pauses_on_loss && self.is_wanted {
            self.is_wanted = false;
            return Reaction::pause(DeviceState::Vanished);
        }
        self.open_if_due(now)
    }

    fn open_if_due(&mut self, now: Instant) -> Reaction {
        let is_early = self.try_again_at.is_some_and(|at| at > now);
        if !self.is_wanted || self.open.is_some() || is_early || self.speaker.is_none() {
            return Reaction::default();
        }
        self.try_again_at = None;
        let Some(device) = self.target() else {
            self.is_wanted = false;
            return Reaction::pause(DeviceState::NoDevice);
        };
        if let Some(speaker) = self.speaker.take() {
            self.open = Some(Open {
                output: self.devices.open(&device, speaker),
                device,
                has_vanished: false,
            });
        }
        Reaction::default()
    }

    pub fn opened(&self) -> Reaction {
        let device = self.open.as_ref().map(|open| open.device.clone());
        device.map_or_else(Reaction::default, |device| {
            Reaction::tell(DeviceState::Open(device))
        })
    }

    fn target(&self) -> Option<DeviceId> {
        match &self.choice {
            DeviceChoice::Chosen(device) if self.devices.is_active(device) => Some(device.clone()),
            _ => self.devices.default_device(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::{output::Device, speaker::feed_and_speaker};

    #[derive(Default)]
    struct Desk {
        active: RefCell<Vec<&'static str>>,
        opened: RefCell<Vec<(String, Speaker)>>,
    }

    struct Plug;

    impl Output for Plug {
        fn wake(&self) {}
        fn close(&self) {}
    }

    impl Devices for Desk {
        fn list(&self) -> Vec<Device> {
            Vec::new()
        }

        fn default_device(&self) -> Option<DeviceId> {
            self.active.borrow().first().map(|name| id(name))
        }

        fn is_active(&self, device: &DeviceId) -> bool {
            self.active.borrow().iter().any(|name| *name == device.0)
        }

        fn open(&self, device: &DeviceId, speaker: Speaker) -> Box<dyn Output> {
            let opening = (device.0.clone(), speaker);
            self.opened.borrow_mut().push(opening);
            Box::new(Plug)
        }
    }

    fn id(name: &str) -> DeviceId {
        DeviceId(name.to_owned())
    }

    fn outlet(active: &[&'static str]) -> Outlet<Desk> {
        let desk = Desk::default();
        *desk.active.borrow_mut() = active.to_vec();
        Outlet::new(desk, feed_and_speaker().1)
    }

    impl Outlet<Desk> {
        fn on(&self) -> Option<String> {
            let opened = self.devices.opened.borrow();
            opened.last().map(|(device, _)| device.clone())
        }

        fn end(&mut self, why: Closed, now: Instant) -> Reaction {
            let (_, speaker) = self.devices.opened.borrow_mut().pop().unwrap();
            self.returned(speaker, why, now)
        }
    }

    #[test]
    fn a_device_held_by_another_app_is_tried_every_five_seconds() {
        let mut outlet = outlet(&["speakers"]);
        let now = Instant::now();
        outlet.play();
        let reaction = outlet.end(Closed::Busy, now);
        assert_eq!(reaction, Reaction::tell(DeviceState::Busy(id("speakers"))));
        outlet.tick(now + Duration::from_secs(4));
        assert_eq!(outlet.on(), None);
        assert_eq!(outlet.deadline(), Some(now + BUSY_RETRY));
        outlet.tick(now + BUSY_RETRY);
        assert_eq!(outlet.on().as_deref(), Some("speakers"));
    }

    #[test]
    fn a_new_format_reopens_the_same_device_within_a_second() {
        let mut outlet = outlet(&["speakers", "headphones"]);
        outlet.choose(DeviceChoice::Chosen(id("headphones")));
        outlet.play();
        let now = Instant::now();
        assert_eq!(outlet.end(Closed::Lost, now), Reaction::default());
        outlet.tick(now + REOPEN);
        assert_eq!(outlet.on().as_deref(), Some("headphones"));
    }

    #[test]
    fn a_new_default_is_followed_only_when_the_old_device_is_still_there() {
        let mut outlet = outlet(&["headphones", "speakers"]);
        let now = Instant::now();
        outlet.play();
        outlet.devices_changed(now);
        *outlet.devices.active.borrow_mut() = vec!["speakers"];
        let reaction = outlet.tick(now + SETTLE);
        assert_eq!(reaction, Reaction::pause(DeviceState::Vanished));
        outlet.end(Closed::Asked, now + SETTLE);
        assert_eq!(outlet.on(), None);
        outlet.play();
        *outlet.devices.active.borrow_mut() = vec!["headphones", "speakers"];
        outlet.devices_changed(now);
        assert_eq!(outlet.tick(now + SETTLE), Reaction::default());
        outlet.end(Closed::Asked, now + SETTLE);
        assert_eq!(outlet.on().as_deref(), Some("headphones"));
    }

    #[test]
    fn the_chosen_device_is_used_whenever_it_is_there() {
        let mut outlet = outlet(&["speakers"]);
        let now = Instant::now();
        outlet.choose(DeviceChoice::Chosen(id("headphones")));
        outlet.play();
        assert_eq!(outlet.on().as_deref(), Some("speakers"));
        *outlet.devices.active.borrow_mut() = vec!["speakers", "headphones"];
        outlet.devices_changed(now);
        outlet.tick(now + SETTLE);
        outlet.end(Closed::Asked, now + SETTLE);
        assert_eq!(outlet.on().as_deref(), Some("headphones"));
    }
}
