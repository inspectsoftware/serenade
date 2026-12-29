use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use serenade_core::{
    Volume,
    cuts::Cuts,
    effects::Effects,
    stream::{LoadId, Stream, Why},
};
use serenade_net::Net;
use serenade_store::SongStore;
use tokio::{runtime::Handle, sync::mpsc::UnboundedSender};

use super::{
    Command, Event, Input, Join, PlayState,
    fade::Fade,
    finish::Finish,
    outlet::{Outlet, Reaction},
    song::{NumberedSource, Song, entry_at},
    timeline::{Heard, Position, Timeline, frame_at, time_at},
};
use crate::{
    CHANNELS,
    output::{DeviceNews, Devices},
    source::Pieces,
    speaker::{Entry, Feed, feed_and_speaker},
    track::Source,
};

const BLOCK: usize = 480;
const TICK: Duration = Duration::from_millis(40);
const TICK_WHILE_WAITING: Duration = Duration::from_millis(5);
const IMPATIENCE: Duration = Duration::from_secs(2);
const SETTLE: Duration = Duration::from_millis(500);
const SHORT_PAUSE: Duration = Duration::from_millis(200);
const POSITION_EVERY: Duration = Duration::from_millis(200);
const NEAR_END: Duration = Duration::from_secs(30);
const GIVE_UP: Duration = Duration::from_mins(5);
const LONGEST_CLOSE: Duration = Duration::from_millis(500);

pub struct Core<D> {
    net: Net,
    songs: SongStore,
    runtime: Handle,
    inputs: Sender<Input>,
    events: UnboundedSender<Event>,
    outlet: Outlet<D>,
    feed: Feed,
    finish: Finish,
    timeline: Timeline,
    previous: Option<Song>,
    current: Option<Song>,
    next: Option<Song>,
    fade: Option<Fade>,
    effects: Effects,
    wants_to_play: bool,
    has_mixed_the_end: bool,
    state: PlayState,
    silent_since: Option<Instant>,
    settled_at: Instant,
    position_told_at: Instant,
    position_told: Option<Position>,
    sources: u64,
    block: Vec<f32>,
}

impl<D: Devices> Core<D> {
    pub fn new(
        net: Net,
        songs: SongStore,
        runtime: Handle,
        inputs: Sender<Input>,
        events: UnboundedSender<Event>,
        devices: D,
    ) -> Self {
        let (feed, speaker) = feed_and_speaker();
        let now = Instant::now();
        Self {
            net,
            songs,
            runtime,
            inputs,
            events,
            outlet: Outlet::new(devices, speaker),
            feed,
            finish: Finish::new(),
            timeline: Timeline::default(),
            previous: None,
            current: None,
            next: None,
            fade: None,
            effects: Effects::default(),
            wants_to_play: false,
            has_mixed_the_end: false,
            state: PlayState::Idle,
            silent_since: None,
            settled_at: now,
            position_told_at: now,
            position_told: None,
            sources: 0,
            block: vec![0.0; BLOCK * CHANNELS],
        }
    }

    pub fn run(mut self, inputs: &Receiver<Input>) {
        loop {
            let input = match self.longest_wait() {
                Some(wait) => inputs.recv_timeout(wait),
                None => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let first = match input {
                Ok(input) => Some(input),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            for input in first.into_iter().chain(inputs.try_iter()) {
                match input {
                    Input::Command(command) => self.obey(command),
                    Input::Trouble { source, why } => self.report_trouble(source, why),
                    Input::Devices(news) => self.hear_about_devices(news),
                    Input::Quit => return self.shut_down(inputs),
                }
            }
            self.tick(Instant::now());
        }
    }

    fn shut_down(mut self, inputs: &Receiver<Input>) {
        self.set_playing(false);
        self.outlet.close();
        let deadline = Instant::now() + LONGEST_CLOSE;
        while self.outlet.is_open()
            && let Ok(input) = inputs.recv_deadline(deadline)
        {
            if let Input::Devices(news) = input {
                self.hear_about_devices(news);
            }
        }
    }

    fn longest_wait(&self) -> Option<Duration> {
        let now = Instant::now();
        let is_moving = self.wants_to_play && self.state != PlayState::Idle;
        let is_new_silence = self
            .silent_since
            .is_some_and(|since| now - since < IMPATIENCE);
        let tick = (is_moving || now < self.settled_at).then_some(if is_new_silence {
            TICK_WHILE_WAITING
        } else {
            TICK
        });
        let deadline = self.outlet.deadline();
        let until_deadline = deadline.map(|at| at.saturating_duration_since(now));
        tick.into_iter().chain(until_deadline).min()
    }

    fn obey(&mut self, command: Command) {
        self.settled_at = Instant::now() + SETTLE;
        match command {
            Command::Load {
                load,
                stream,
                start,
                play,
            } => self.load(load, &stream, start, play),
            Command::Prepare { load, stream, join } => self.prepare(load, &stream, join),
            Command::Unprepare => self.next = None,
            Command::Replace { load, stream } => self.replace(load, &stream),
            Command::Cut { load, cuts } => self.cut(load, &cuts),
            Command::Play => self.play(),
            Command::Pause => self.set_playing(false),
            Command::Seek(to) => self.seek(to),
            Command::Skip => self.skip(),
            Command::Stop => self.stop(),
            Command::SetVolume(volume) => self.set_volume(volume),
            Command::SetEffects(effects) => self.set_effects(effects),
            Command::SetDevice(choice) => self.outlet.choose(choice),
            Command::PauseOnLoss(pauses) => self.outlet.pause_on_loss(pauses),
            Command::ListDevices => self.list_devices(),
        }
    }

    fn load(&mut self, load: LoadId, stream: &Stream, start: Duration, play: bool) {
        let song = self.new_song(load, Join::Other, stream, start);
        self.end_fade();
        self.previous = None;
        self.next = None;
        self.current = Some(song);
        self.jump(load);
        self.set_playing(play);
    }

    fn prepare(&mut self, load: LoadId, stream: &Stream, join: Join) {
        let mut song = self.new_song(load, join, stream, Duration::ZERO);
        if let (Join::Album, Some(current)) = (join, &mut self.current) {
            current.share_gain_with(&mut song);
        }
        self.next = Some(song);
        if self.has_mixed_the_end && self.wants_to_play {
            self.begin_next_after_the_end();
        }
    }

    fn replace(&mut self, load: LoadId, stream: &Stream) {
        let mut source = None;
        if self
            .song(load)
            .is_some_and(|song| !song.can_go_on_with(stream))
        {
            source = Some(self.new_source(stream));
        }
        let Some(song) = self.song(load) else {
            return;
        };
        match source {
            Some(source) => song.change_source(source),
            None => song.go_on_with(stream),
        }
    }

    fn cut(&mut self, load: LoadId, cuts: &Cuts) {
        let starts_again = self.song(load).is_some_and(|song| song.leave_out(cuts));
        if starts_again && self.timeline.now() == Some(load) {
            self.jump(load);
        }
    }

    fn play(&mut self) {
        if self.state == PlayState::Idle {
            self.seek(Duration::ZERO);
        }
        self.set_playing(self.current.is_some());
    }

    fn seek(&mut self, to: Duration) {
        let Some(heard) = self.timeline.now() else {
            return;
        };
        if self
            .previous
            .as_ref()
            .is_some_and(|song| song.load == heard)
        {
            if let Some(mut song) = self.current.take() {
                song.play_from(Duration::ZERO);
                self.next = Some(song);
            }
            self.current = self.previous.take();
        }
        self.end_fade();
        let Some(song) = &mut self.current else {
            return;
        };
        let to = to.min(song.duration);
        song.play_from(to);
        let load = song.load;
        self.jump(load);
    }

    fn skip(&mut self) {
        let Some(song) = self.next.take() else {
            return;
        };
        let load = song.load;
        self.end_fade();
        self.previous = None;
        self.current = Some(song);
        self.jump(load);
    }

    fn stop(&mut self) {
        self.set_playing(false);
        self.feed.jump(Entry::Soft);
        self.finish.clear();
        self.timeline.clear();
        self.end_fade();
        self.previous = None;
        self.current = None;
        self.next = None;
        self.has_mixed_the_end = false;
    }

    fn set_volume(&self, volume: Volume) {
        self.feed.set_volume(volume.gain());
    }

    fn set_effects(&mut self, effects: Effects) {
        if effects.curve != self.effects.curve {
            self.finish.set_curve(&effects.curve);
        }
        self.effects = effects;
        let songs = self.current.iter_mut().chain(&mut self.next);
        for song in songs.chain(&mut self.previous) {
            song.set_tune(effects.tune);
        }
        self.skip_silence_outside_fades();
    }

    fn skip_silence_outside_fades(&mut self) {
        let skips = self.effects.skips_silence && self.fade.is_none();
        let songs = self.current.iter_mut().chain(&mut self.next);
        for song in songs.chain(&mut self.previous) {
            song.skip_silence(skips);
        }
    }

    fn list_devices(&self) {
        self.tell(Event::Devices(self.outlet.devices().list()));
    }

    fn set_playing(&mut self, playing: bool) {
        self.wants_to_play = playing;
        self.feed.set_playing(playing);
        self.silent_since = None;
        if playing {
            let reaction = self.outlet.play();
            self.react(reaction);
        } else {
            self.outlet.pause();
        }
    }

    fn jump(&mut self, load: LoadId) {
        let Some(song) = self.song(load) else {
            return;
        };
        let place = song.place();
        self.feed.jump(entry_at(place.frame as u64));
        self.finish.clear();
        self.has_mixed_the_end = false;
        let begins_at = self.feed.written();
        self.timeline.jump(load, begins_at, place);
        self.tell_position();
    }

    fn song(&mut self, load: LoadId) -> Option<&mut Song> {
        let songs = self.current.iter_mut().chain(&mut self.next);
        songs
            .chain(&mut self.previous)
            .find(|song| song.load == load)
    }

    fn new_song(&mut self, load: LoadId, join: Join, stream: &Stream, start: Duration) -> Song {
        let source = self.new_source(stream);
        let mut song = Song::new(load, join, stream, source, start);
        song.set_tune(self.effects.tune);
        song.skip_silence(self.effects.skips_silence);
        song
    }

    fn new_source(&mut self, stream: &Stream) -> NumberedSource {
        self.sources += 1;
        let number = self.sources;
        let inputs = self.inputs.clone();
        let report = Arc::new(move |why| {
            let _ = inputs.send(Input::Trouble {
                source: number,
                why,
            });
        });
        let source = Source {
            pieces: Pieces::load(
                self.net.clone(),
                self.songs.clone(),
                &self.runtime,
                stream,
                report,
            ),
            codec: stream.codec,
        };
        NumberedSource {
            number,
            source: Arc::new(source),
        }
    }

    fn report_trouble(&self, source: u64, why: Why) {
        let songs = self.current.iter().chain(&self.next);
        let mut songs = songs.chain(&self.previous);
        if let Some(song) = songs.find(|song| song.source.number == source) {
            self.tell(Event::NeedStream {
                load: song.load,
                why,
            });
        }
    }

    fn hear_about_devices(&mut self, news: DeviceNews) {
        let now = Instant::now();
        let reaction = match news {
            DeviceNews::Opened => self.outlet.opened(),
            DeviceNews::Returned { speaker, why } => self.outlet.returned(speaker, why, now),
            DeviceNews::Changed => {
                self.outlet.devices_changed(now);
                Reaction::default()
            }
        };
        self.react(reaction);
    }

    fn react(&mut self, reaction: Reaction) {
        if reaction.must_pause {
            self.pause_itself();
        }
        if let Some(state) = reaction.state {
            self.tell(Event::Device(state));
        }
    }

    fn tick(&mut self, now: Instant) {
        if self.outlet.deadline().is_some_and(|at| at <= now) {
            let reaction = self.outlet.tick(now);
            self.react(reaction);
            self.list_devices();
        }
        self.look_after_sources();
        self.mix();
        self.timeline.move_to(self.feed.heard());
        while let Some(news) = self.timeline.next_news() {
            self.follow(news);
        }
        self.tell_near_end();
        self.update_state(now);
        let is_due = now - self.position_told_at >= POSITION_EVERY;
        if is_due && self.timeline.position() != self.position_told {
            self.tell_position();
        }
    }

    fn look_after_sources(&mut self) {
        let mut damaged = Vec::new();
        for song in self.current.iter_mut().chain(&mut self.next) {
            song.prepare_what_follows();
            if song.has_unreported_damage() {
                song.told_damage = true;
                damaged.push(song.load);
            }
        }
        for load in damaged {
            let why = Why::Damaged;
            self.tell(Event::NeedStream { load, why });
        }
    }

    fn mix(&mut self) {
        while self.mix_a_block() || self.mix_the_end() {}
    }

    fn mix_a_block(&mut self) -> bool {
        self.fade_into_next_if_due();
        let at = self.mixed();
        let Some(song) = &mut self.current else {
            return false;
        };
        let frames = song.available(self.feed.room().min(BLOCK));
        if frames == 0 {
            return false;
        }
        self.timeline.song_is_at(at, song.place());
        let sound = &mut self.block[..frames * CHANNELS];
        song.read(sound);
        if let (Some(fade), Some(previous)) = (&mut self.fade, &mut self.previous) {
            fade.mix(previous, sound);
        }
        self.finish.write(sound, &mut self.feed);
        if self.fade.as_ref().is_some_and(Fade::is_over) {
            self.end_fade();
            self.previous = None;
        }
        true
    }

    fn mix_the_end(&mut self) -> bool {
        let has_ended = self.current.as_ref().is_some_and(Song::is_at_end);
        if !has_ended || self.has_mixed_the_end {
            return false;
        }
        self.end_fade();
        if self.next.is_some() {
            self.begin_next();
            return true;
        }
        if self.feed.room() >= self.finish.held() {
            self.finish.write_rest(&mut self.feed);
            self.tell_timeline_the_end();
            self.has_mixed_the_end = true;
            self.feed.set_complete(true);
        }
        false
    }

    fn fade_into_next_if_due(&mut self) {
        let wanted = frame_at(self.effects.crossfade.duration());
        let (Some(current), Some(next)) = (&mut self.current, &self.next) else {
            return;
        };
        let may_fade = wanted > 0 && next.join == Join::Other && self.fade.is_none();
        if may_fade && Fade::is_due(wanted as f64, current, next, BLOCK) {
            self.begin_next();
            self.fade = Some(Fade::default());
            self.skip_silence_outside_fades();
        }
    }

    fn end_fade(&mut self) {
        if self.fade.take().is_some() {
            self.skip_silence_outside_fades();
        }
    }

    fn mixed(&self) -> u64 {
        self.feed.written() + self.finish.held() as u64
    }

    fn tell_timeline_the_end(&mut self) {
        let at = self.mixed();
        if let Some(song) = &self.current {
            self.timeline.song_ends(song.load, at);
        }
    }

    fn begin_next(&mut self) {
        let Some(mut next) = self.next.take() else {
            return;
        };
        if !self.has_mixed_the_end {
            self.tell_timeline_the_end();
        }
        if let (Join::Album, Some(song)) = (next.join, &self.current) {
            next.start_with_gain_of(song);
        }
        let at = self.mixed();
        self.timeline.song_begins(next.load, at);
        self.previous = self.current.replace(next);
    }

    fn begin_next_after_the_end(&mut self) {
        if self.feed.is_drained() {
            self.feed.jump(Entry::Sharp);
        } else {
            self.feed.set_complete(false);
        }
        self.begin_next();
        self.has_mixed_the_end = false;
        self.mix();
    }

    fn follow(&mut self, news: Heard) {
        match news {
            Heard::Started(load) => {
                self.tell(Event::Started(load));
                self.tell_position();
            }
            Heard::Ended(load) => {
                if self.fade.is_none() {
                    self.previous.take_if(|song| song.load == load);
                }
                self.tell(Event::Ended(load));
            }
        }
    }

    fn tell_near_end(&mut self) {
        let Some(Position { load, at, .. }) = self.timeline.position() else {
            return;
        };
        let Some(song) = &mut self.current else {
            return;
        };
        if song.load != load || song.told_near_end {
            return;
        }
        let is_loaded = song.source.source.pieces.is_complete();
        if is_loaded || time_at(song.end()).saturating_sub(at) <= NEAR_END {
            song.told_near_end = true;
            self.tell(Event::NearEnd(load));
        }
    }

    fn update_state(&mut self, now: Instant) {
        let state = self.state_at(now);
        if state != self.state {
            self.state = state;
            self.tell_position();
            self.tell(Event::State(state));
            if state == PlayState::Idle {
                self.set_playing(false);
            }
        }
    }

    fn state_at(&mut self, now: Instant) -> PlayState {
        let Some(song) = &self.current else {
            return PlayState::Idle;
        };
        let has_ended = self.has_mixed_the_end && self.feed.is_drained();
        if has_ended && !self.timeline.has_news_ahead() {
            return PlayState::Idle;
        }
        if !self.wants_to_play {
            return PlayState::Paused;
        }
        if !self.feed.is_starving() || has_ended {
            self.silent_since = None;
            return PlayState::Playing;
        }
        let silent_for = now - *self.silent_since.get_or_insert(now);
        let is_stalled = song.source.source.pieces.is_stalled();
        let state = state_in_silence(self.state, is_stalled, silent_for);
        if state == PlayState::Paused {
            self.pause_itself();
        }
        state
    }

    fn pause_itself(&mut self) {
        self.set_playing(false);
        self.tell(Event::PausedItself);
    }

    fn tell_position(&mut self) {
        self.position_told_at = Instant::now();
        self.position_told = self.timeline.position();
        if let Some(Position { load, at, rate }) = self.position_told {
            self.tell(Event::Position { load, at, rate });
        }
    }

    fn tell(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

fn state_in_silence(before: PlayState, is_stalled: bool, silent_for: Duration) -> PlayState {
    match (is_stalled, before) {
        (true, _) if silent_for >= GIVE_UP => PlayState::Paused,
        (true, _) => PlayState::Reconnecting,
        (false, PlayState::Playing) if silent_for < SHORT_PAUSE => PlayState::Playing,
        (false, _) => PlayState::Loading,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_named_after_its_cause() {
        use PlayState::{Loading, Paused, Playing, Reconnecting};
        let (blink, moment) = (Duration::from_millis(50), Duration::from_secs(1));
        assert_eq!(state_in_silence(Playing, false, blink), Playing);
        assert_eq!(state_in_silence(Playing, false, moment), Loading);
        assert_eq!(state_in_silence(Loading, false, blink), Loading);
        assert_eq!(state_in_silence(Playing, true, moment), Reconnecting);
        assert_eq!(state_in_silence(Reconnecting, true, GIVE_UP), Paused);
    }
}
