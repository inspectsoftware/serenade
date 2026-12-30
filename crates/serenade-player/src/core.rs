use std::{
    hash::{BuildHasher, Hasher, RandomState},
    mem,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use serenade_audio::{self as audio, DeviceChoice, DeviceId, Event, Join, PlayState};
use serenade_core::{
    VideoId, Volume,
    catalogue::{Continuation, Named, Song, SongKind, UpNext},
    cuts::{Cuts, Part},
    listen,
    provider::{Failed, Next, Reason, ResolveError, Resolved, SimilarTo, StreamProvider, Tried},
    queue::{AddedBy, Batch, Cleared, EntryId, Queue, Repeat, Step},
    settings::Settings,
    stream::{Guise, LoadId, Playable, WayId, Why},
};
use serenade_services::{Cause, Feed, FeedError, FetchError};
use serenade_store::Store;
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    time::{Instant as Moment, interval, sleep, sleep_until},
};

use crate::{
    Command, Message, Now, Parts, Position, View,
    backup::{Backup, BackupNews, End, Patience},
    decks::Decks,
    finder::{Finder, Found, Search},
    listener::{Listener, Reporter},
    player::{Input, Outputs, Stands},
    sleep::{SleepRule, SleepTimer},
    slot::{Hearing, Play, Slot, Stage, Task},
};

const FAILURES_IN_A_ROW: usize = 5;
const REPLACEMENTS: usize = 5;
const REPLACEMENTS_WITHIN: Duration = Duration::from_mins(10);
const COUNTS_AFTER: Duration = Duration::from_secs(30);
const PREVIOUS_RESTARTS_AFTER: Duration = Duration::from_secs(3);
const LONG_AFTER: Duration = Duration::from_hours(24);

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub between_jumps: Duration,
    pub before_moving_on: Duration,
    pub before_trying_offline_again: Duration,
    pub longest_offline: Duration,
    pub between_replacements: Duration,
    pub between_saves: Duration,
    pub between_feed_checks: Duration,
    pub falling_asleep: Duration,
    pub before_asking_for_parts_again: Duration,
    pub with_backup: Patience,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            between_jumps: Duration::from_millis(150),
            before_moving_on: Duration::from_secs(2),
            before_trying_offline_again: Duration::from_secs(5),
            longest_offline: Duration::from_mins(5),
            between_replacements: Duration::from_secs(1),
            between_saves: Duration::from_secs(5),
            between_feed_checks: Duration::from_hours(1),
            falling_asleep: Duration::from_secs(10),
            before_asking_for_parts_again: Duration::from_mins(1),
            with_backup: Patience::default(),
        }
    }
}

pub struct Core<P> {
    finder: Arc<Finder<P>>,
    decks: Decks,
    has_no_consent: bool,
    store: Store,
    listener: Arc<dyn Listener>,
    reporter: Arc<dyn Reporter>,
    settings: Settings,
    feed: Option<Arc<Feed>>,
    pace: Pace,
    inputs: UnboundedSender<Input>,
    outputs: Outputs,
    queue: Arc<Queue>,
    must_save_queue: bool,
    cleared: Option<Cleared>,
    current: Option<Slot>,
    next: Option<Slot>,
    loads: u64,
    position: Duration,
    must_save_position: bool,
    rate: f64,
    sleep_timer: Option<SleepTimer>,
    loudness: f32,
    wants_to_play: bool,
    engine_state: PlayState,
    failed_in_a_row: usize,
    jumped_at: Option<Instant>,
    similar: Similar,
    asks: u64,
    has_told_full_folder: bool,
    aside: Option<Aside>,
    now: Now,
}

/// The song that waits until a video is closed.
struct Aside {
    entry: Option<EntryId>,
    plays_on: bool,
    is_its_video: bool,
}

#[derive(Default)]
struct Similar {
    asking: Option<Asking>,
    more: Option<Continuation>,
    is_station: bool,
    gave_nothing_for: Option<EntryId>,
}

struct Asking {
    number: u64,
    is_new_station: bool,
    _task: Task,
}

impl<P: StreamProvider> Core<P> {
    pub fn new(
        parts: Parts<P>,
        pace: Pace,
        inputs: UnboundedSender<Input>,
        outputs: Outputs,
    ) -> Self {
        let finder = Finder {
            provider: parts.provider,
            songs: parts.songs,
            network: parts.network,
            parts: parts.parts_without_music,
        };
        let View { queue, now } = outputs.view.borrow().clone();
        let position = outputs.position.borrow().at;
        let backup = Backup::new(
            parts.start_helper,
            parts.consent_title,
            parts.listener.clone(),
            pace.with_backup,
        );
        Self {
            finder: Arc::new(finder),
            decks: Decks::new(parts.engine, parts.events, backup),
            has_no_consent: false,
            store: parts.store,
            listener: parts.listener,
            reporter: parts.reporter,
            settings: parts.settings,
            feed: parts.feed,
            pace,
            inputs,
            outputs,
            queue,
            must_save_queue: false,
            cleared: None,
            current: None,
            next: None,
            loads: 0,
            position,
            must_save_position: false,
            rate: 1.0,
            sleep_timer: None,
            loudness: 1.0,
            wants_to_play: false,
            engine_state: PlayState::Idle,
            failed_in_a_row: 0,
            jumped_at: None,
            similar: Similar::default(),
            asks: 0,
            has_told_full_folder: false,
            aside: None,
            now,
        }
    }

    pub async fn run(mut self, mut inputs: UnboundedReceiver<Input>) {
        self.set_up();
        let mut saves = interval(self.pace.between_saves);
        let mut feed_checks = interval(self.pace.between_feed_checks);
        loop {
            let now = Moment::now();
            let next_yawn = self.sleep_timer.and_then(|timer| timer.next_change(now));
            tokio::select! {
                input = inputs.recv() => match input {
                    None | Some(Input::Quit) => break,
                    Some(input) => self.take(input),
                },
                news = self.decks.next() => match news {
                    None => break,
                    Some(BackupNews::Sound(event)) => self.hear(event),
                    Some(news) => self.hear_backup(news),
                },
                () = sleep_until(next_yawn.unwrap_or(now + LONG_AFTER)) => self.get_sleepier(),
                _ = saves.tick() => self.save_position(),
                _ = feed_checks.tick() => self.ask_feed(Cause::NewDay),
            }
            self.publish();
        }
        self.save_position();
        self.decks.close().await;
    }

    fn set_up(&mut self) {
        if let Some(entry) = self.queue.current().map(|entry| entry.id) {
            self.current = self.new_slot(entry, self.position);
        }
        if let Some(feed) = &self.feed {
            self.finder.provider.use_rules(feed.best_known());
        }
        self.apply_volume();
        self.apply_settings();
        self.decks.engine().send(audio::Command::ListDevices);
        self.publish();
    }

    fn take(&mut self, input: Input) {
        match input {
            Input::Command(command) => self.obey(command),
            Input::Found { load, found } => self.follow_search(load, found),
            Input::StaysAVideo(load) => self.ask_for_parts(load, Duration::ZERO),
            Input::Parts { load, parts } => self.take_parts(load, parts),
            Input::MoveOn(load) => {
                if let Some(slot) = self.current.as_mut().filter(|slot| slot.load == load) {
                    slot.is_over = true;
                    self.advance(Step::Asked);
                }
            }
            Input::Similar { number, answer } => self.take_similar(number, answer),
            Input::NewRules(rules) => {
                self.tell(Message::NewRules(rules.serial));
                self.finder.provider.use_rules(rules);
            }
            Input::Quit => {}
        }
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::PlaySongs {
                songs,
                origin,
                first,
                from,
            } => self.play_songs(chosen(songs, origin), first, from),
            Command::PlaySimilar(to) => self.ask_similar(to, true),
            Command::AddNext { songs, origin } => {
                self.edit(|queue| queue.add_next(chosen(songs, origin)));
            }
            Command::AddLast { songs, origin } => {
                self.edit(|queue| queue.add_last(chosen(songs, origin)));
            }
            Command::PlayEntry(entry) => self.jump(entry),
            Command::MoveEntry { entry, place } => self.edit(|queue| queue.move_to(entry, place)),
            Command::Remove(entries) => self.edit(|queue| queue.remove(&entries)),
            Command::Clear => self.clear(),
            Command::UndoClear => {
                if let Some(cleared) = self.cleared.take() {
                    self.edit(|queue| queue.undo_clear(cleared));
                }
            }
            Command::Toggle if self.is_sounding() => self.pause(),
            Command::Toggle | Command::Play => self.play(),
            Command::Pause => self.pause(),
            Command::Seek(to) => self.seek(to),
            Command::Next => {
                self.leave_video();
                self.go_forward();
            }
            Command::Previous => {
                let sounded = self.is_sounding();
                self.leave_video();
                self.go_back();
                if sounded {
                    self.play();
                }
            }
            Command::Shuffle(true) => self.edit(|queue| queue.shuffle(seed())),
            Command::Shuffle(false) => self.edit(Queue::unshuffle),
            Command::Repeat(repeat) => self.edit(|queue| queue.set_repeat(repeat)),
            Command::SetVolume(volume) => self.set_volume(volume, false),
            Command::Mute(is_muted) => self.set_volume(self.now.volume, is_muted),
            Command::SetTune(tune) => {
                self.now.tune = tune;
                self.store.save_tune(tune);
                self.apply_effects();
            }
            Command::SetSleepTimer(rule) => self.set_sleep_timer(rule),
            Command::UseSettings(settings) => self.use_settings(settings),
            Command::ChangeListener => {
                self.edit(Queue::unblock_all);
            }
            Command::ReviewQueue => self.look_ahead(),
            Command::ListDevices => self.decks.engine().send(audio::Command::ListDevices),
            Command::LookForFixes => self.ask_feed(Cause::Trouble),
            Command::OpenVideo {
                video,
                of,
                from,
                stands,
            } => self.open_video(video, &of, from, stands),
            Command::StandVideo(stands) => self.decks.backup.stand_video(stands),
            Command::PlaceVideo(place) => self.decks.backup.place_video(place),
            Command::LeaveVideoKeyboard => self.decks.backup.leave_video_keyboard(),
            Command::CloseVideo => {
                self.decks.backup.close_video();
                self.come_back(End::Closed);
            }
        }
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Position { load, at, rate } => {
                let slot = self.current.as_ref();
                if slot.is_some_and(|slot| slot.load == load && !slot.is_over) {
                    self.rate = rate;
                    if self.leaves_a_part_out_of_the_backup(at) {
                        return;
                    }
                    self.set_position(at);
                    self.count_play(at);
                }
            }
            Event::NearEnd(load) => {
                if let Some(slot) = self.current.as_mut().filter(|slot| slot.load == load) {
                    slot.is_near_end = true;
                    self.look_ahead();
                }
            }
            Event::Started(load) => self.song_started(load),
            Event::Ended(load) => {
                if let Some(slot) = self.current.as_mut().filter(|slot| slot.load == load) {
                    slot.is_over = true;
                    if !self.is_next_in_engine() {
                        self.advance(self.step_after_song());
                    }
                }
            }
            Event::State(state) => {
                self.engine_state = state;
                if state == PlayState::Idle {
                    self.enter_the_prepared_song();
                }
            }
            Event::PausedItself => {
                self.wants_to_play = false;
                self.save_position();
            }
            Event::NeedStream { load, why } => self.replace_stream(load, why),
            Event::Device(state) => self.now.device = Some(state),
            Event::Devices(devices) => self.now.devices = devices,
        }
    }

    fn hear_backup(&mut self, news: BackupNews) {
        match news {
            BackupNews::Sound(_) | BackupNews::Changed => {}
            BackupNews::CannotPlay { load, why } => {
                if let Some(slot) = self.current.as_mut().filter(|slot| slot.load == load) {
                    let mut tried = mem::take(&mut slot.tried);
                    tried.push((WayId::Official, why.clone()));
                    self.current_failed(why, tried);
                }
            }
            BackupNews::Broke(load) => self.replace_stream(load, Why::Refused),
            BackupNews::MissingWebview(load) => {
                if load.is_some_and(|load| self.is_current(load)) {
                    self.fail(Message::NeedsWebview);
                } else {
                    self.tell(Message::NeedsWebview);
                }
            }
            BackupNews::AsksConsent => self.tell(Message::AsksConsent),
            BackupNews::NoConsent(load) => {
                self.has_no_consent = true;
                let slot = self.current.as_ref().filter(|slot| slot.load == load);
                if let Some(song) = slot.map(|slot| slot.song.clone()) {
                    self.fail(Message::NoConsent(song));
                }
            }
            BackupNews::CannotOpenVideo => self.tell(Message::CannotOpenVideo),
            BackupNews::VideoNeedsOwnWindow => self.tell(Message::VideoNeedsOwnWindow),
            BackupNews::VideoOver(_) if self.decks.backup.has_video() => {}
            BackupNews::VideoOver(end) => self.come_back(end),
            BackupNews::OpenLink(url) => self.tell(Message::OpenLink(url)),
        }
    }

    fn play_songs(&mut self, batch: Batch, first: usize, from: Duration) {
        if batch.songs.is_empty() {
            return;
        }
        self.similar = Similar::default();
        self.cleared = None;
        Arc::make_mut(&mut self.queue).replace(batch, first, seed());
        self.must_save_queue = true;
        self.expect_to_play();
        let wait = self.wait_before_a_jump();
        if let Some(entry) = self.queue.current().map(|entry| entry.id) {
            self.begin(entry, from, wait);
        }
    }

    fn jump(&mut self, entry: EntryId) {
        let Some(song) = self.queue.entry(entry).map(|entry| entry.song.id.clone()) else {
            return;
        };
        Arc::make_mut(&mut self.queue).block(&song, None);
        self.expect_to_play();
        let wait = self.wait_before_a_jump();
        self.enter(entry, wait);
    }

    fn go_forward(&mut self) {
        if let Some(entry) = self.upcoming(Step::Asked) {
            return self.jump(entry);
        }
        self.find_similar();
        match &mut self.current {
            Some(slot) if self.similar.asking.is_some() => {
                slot.is_over = true;
                self.expect_to_play();
            }
            _ => self.tell(Message::NothingLeftToPlay),
        }
    }

    fn go_back(&mut self) {
        let left_out = self.cuts().before(self.position);
        let restarts = self.position.saturating_sub(left_out) > PREVIOUS_RESTARTS_AFTER;
        if restarts || self.queue.previous().is_none() {
            return self.seek(Duration::ZERO);
        }
        self.expect_to_play();
        let wait = self.wait_before_a_jump();
        if let Some(entry) = Arc::make_mut(&mut self.queue).go_back() {
            self.begin(entry, Duration::ZERO, wait);
        }
    }

    fn open_video(&mut self, video: Arc<Song>, of: &VideoId, from: Duration, stands: Stands) {
        let current = self.current.as_ref();
        let is_its_video = current.is_some_and(|slot| slot.song.id == *of);
        let entry = current.map(|slot| slot.entry);
        let plays_on = match &self.aside {
            Some(aside) => aside.plays_on && aside.entry == entry,
            None => self.wants_to_play,
        };
        if self.wants_to_play {
            self.pause();
        }
        self.wake_up();
        self.aside = Some(Aside {
            entry,
            plays_on,
            is_its_video,
        });
        let load = self.new_load();
        if !self.decks.backup.open_video(load, video, from, stands) {
            self.come_back(End::Closed);
        }
    }

    /// Closes the video because something else is about to play.
    fn leave_video(&mut self) {
        self.aside = None;
        self.decks.backup.close_video();
    }

    /// Goes on with the song that stepped aside for a video.
    fn come_back(&mut self, end: End) {
        if end == End::Broke {
            self.tell(Message::VideoBroke);
        }
        let Some(aside) = self.aside.take() else {
            return;
        };
        let current = self.current.as_mut();
        let Some(slot) = current.filter(|slot| Some(slot.entry) == aside.entry) else {
            return;
        };
        if end == End::Ran && aside.is_its_video {
            slot.is_over = true;
            self.expect_to_play();
            self.advance(self.step_after_song());
        } else if aside.plays_on {
            self.play();
        }
    }

    /// Whether the song plays, or the video that is open instead.
    fn is_sounding(&self) -> bool {
        let clock = self.decks.backup.video_clock();
        clock.map_or(self.wants_to_play, |clock| clock.state != PlayState::Paused)
    }

    fn play(&mut self) {
        if self.wants_to_play {
            return;
        }
        self.wake_up();
        if self.decks.backup.has_video() {
            return self.decks.backup.play_video();
        }
        let after = self.upcoming(self.step_after_song());
        let position = self.position;
        let Some(slot) = &mut self.current else {
            return;
        };
        self.wants_to_play = true;
        self.failed_in_a_row = 0;
        if mem::take(&mut slot.is_over)
            && let Some(entry) = after
        {
            return self.enter(entry, Duration::ZERO);
        }
        let load = slot.load;
        match slot.stage {
            Stage::Waiting | Stage::Failed => {
                slot.start = position;
                self.search(load, Duration::ZERO);
            }
            Stage::Searching => {}
            Stage::Found => self.load_what_was_found(),
            Stage::Loaded | Stage::Replacing(_) => {
                self.decks.play();
                self.look_ahead();
            }
        }
    }

    fn pause(&mut self) {
        if self.decks.backup.has_video() {
            return self.decks.backup.pause_video();
        }
        self.wants_to_play = false;
        self.decks.pause();
        self.save_position();
    }

    fn seek(&mut self, to: Duration) {
        if self.decks.backup.has_video() {
            return self.decks.backup.seek_video(to);
        }
        let Some(slot) = &mut self.current else {
            return;
        };
        if self.decks.backup.ad().is_some() {
            return;
        }
        slot.is_over = false;
        slot.start = to;
        if let Play::Counting(hearing) = &mut slot.play {
            hearing.at = to;
        }
        if slot.is_in_engine() {
            self.decks.seek(to);
        }
        self.set_position(to);
        self.save_position();
    }

    fn clear(&mut self) {
        self.similar = Similar::default();
        self.cleared = Some(Arc::make_mut(&mut self.queue).clear());
        self.edit(|_| {});
    }

    fn edit(&mut self, change: impl FnOnce(&mut Queue)) {
        change(Arc::make_mut(&mut self.queue));
        self.must_save_queue = true;
        let wanted = self.queue.current().map(|entry| entry.id);
        if wanted != self.current.as_ref().map(|slot| slot.entry) {
            match wanted {
                Some(entry) => self.enter(entry, Duration::ZERO),
                None => self.stop(),
            }
        }
        self.look_ahead();
    }

    fn stop(&mut self) {
        self.silence();
        self.current = None;
        self.wants_to_play = false;
        self.set_position(Duration::ZERO);
        self.save_position();
    }

    fn advance(&mut self, step: Step) {
        if step != Step::Asked && self.sleeps_after_song() {
            return self.finish();
        }
        if let Some(entry) = self.upcoming(step) {
            return self.enter(entry, Duration::ZERO);
        }
        self.find_similar();
        if self.similar.asking.is_none() {
            if step == Step::Asked {
                self.tell(Message::NothingLeftToPlay);
            }
            self.finish();
        }
    }

    fn finish(&mut self) {
        self.wants_to_play = false;
        self.sleep_timer
            .take_if(|timer| !matches!(timer, SleepTimer::At { .. }));
        self.set_position(Duration::ZERO);
        if let Some(slot) = &mut self.current {
            slot.is_over = true;
            slot.play = Play::NotStarted;
            if !slot.is_in_engine() {
                slot.wait_at(Duration::ZERO);
            }
        }
        self.save_position();
    }

    fn enter(&mut self, entry: EntryId, wait: Duration) {
        Arc::make_mut(&mut self.queue).go_to(entry);
        let Some(next) = self.next.take_if(|next| next.entry == entry) else {
            return self.begin(entry, Duration::ZERO, wait);
        };
        if next.is_in_engine() {
            self.decks.skip();
            if self.wants_to_play {
                self.decks.play();
            }
        } else {
            self.decks.stop();
        }
        self.put_first(next);
        self.load_what_was_found();
    }

    fn begin(&mut self, entry: EntryId, start: Duration, wait: Duration) {
        self.silence();
        self.next = None;
        let Some(slot) = self.new_slot(entry, start) else {
            return;
        };
        let load = slot.load;
        self.put_first(slot);
        if self.wants_to_play {
            self.search(load, wait);
        }
    }

    fn put_first(&mut self, slot: Slot) {
        self.set_position(slot.start);
        self.current = Some(slot);
        self.save_position();
        self.look_ahead();
    }

    fn song_started(&mut self, load: LoadId) {
        if self.is_current(load) {
            self.failed_in_a_row = 0;
        } else if let Some(next) = self.next.take_if(|next| next.load == load) {
            self.failed_in_a_row = 0;
            Arc::make_mut(&mut self.queue).go_to(next.entry);
            self.put_first(next);
        } else if self.current.as_ref().is_some_and(|slot| slot.is_over)
            && !self.enter_the_prepared_song()
        {
            self.silence();
        }
    }

    fn enter_the_prepared_song(&mut self) -> bool {
        let is_over = self.current.as_ref().is_some_and(|slot| slot.is_over);
        let prepared = self.next.as_ref().filter(|next| next.is_in_engine());
        let Some(entry) = prepared.filter(|_| is_over).map(|next| next.entry) else {
            return false;
        };
        self.enter(entry, Duration::ZERO);
        true
    }

    fn upcoming(&self, step: Step) -> Option<EntryId> {
        self.queue.next(step, |song| self.is_unwanted(song))
    }

    fn is_unwanted(&self, song: &Song) -> bool {
        let is_disliked = self.settings.skip_disliked && self.listener.dislikes(&song.id);
        is_disliked || self.settings.never_play.forbid(song)
    }

    fn step_after_song(&self) -> Step {
        match self.sleep_timer {
            Some(SleepTimer::EndOfQueue) => Step::SongEndedWithoutRepeat,
            _ => Step::SongEnded,
        }
    }

    fn sleeps_after_song(&self) -> bool {
        matches!(self.sleep_timer, Some(SleepTimer::EndOfSong))
    }

    fn set_sleep_timer(&mut self, rule: Option<SleepRule>) {
        let now = Moment::now();
        self.sleep_timer = rule.map(|rule| SleepTimer::new(rule, self.pace.falling_asleep, now));
        if self
            .sleep_timer
            .is_some_and(|timer| timer.ends_with_music())
        {
            self.similar.asking.take_if(|asking| !asking.is_new_station);
        }
        self.loudness = self.sleep_timer.map_or(1.0, |timer| timer.loudness(now));
        self.apply_volume();
        self.look_ahead();
    }

    fn get_sleepier(&mut self) {
        let now = Moment::now();
        let Some(timer) = self.sleep_timer else {
            return;
        };
        if self.is_sounding() {
            self.loudness = timer.loudness(now);
            self.apply_volume();
        }
        if timer.is_over(now) {
            self.sleep_timer = None;
            if let Some(aside) = &mut self.aside {
                aside.plays_on = false;
            }
            if self.is_sounding() {
                self.pause();
            }
        }
    }

    fn wake_up(&mut self) {
        if self.sleep_timer.is_none() && self.loudness < 1.0 {
            self.loudness = 1.0;
            self.apply_volume();
        }
    }

    fn look_ahead(&mut self) {
        let wanted = if self.sleeps_after_song() {
            None
        } else {
            self.upcoming(self.step_after_song())
        };
        if self
            .next
            .take_if(|next| Some(next.entry) != wanted)
            .is_some_and(|next| next.is_in_engine())
        {
            self.decks.unprepare();
        }
        self.find_similar();
        let (Some(current), Some(entry)) = (&self.current, wanted) else {
            return;
        };
        if current.is_over && self.wants_to_play && !self.is_next_in_engine() {
            return self.enter(entry, Duration::ZERO);
        }
        let may_prepare = current.is_near_end && current.failed_successors < FAILURES_IN_A_ROW;
        if may_prepare && self.next.is_none() {
            self.next = self.new_slot(entry, Duration::ZERO);
            let wait = self.until_jumps_settle();
            let load = self.next.as_ref().map(|next| next.load);
            load.into_iter().for_each(|load| self.search(load, wait));
        }
    }

    fn search(&mut self, load: LoadId, wait: Duration) {
        let (finder, inputs) = (self.finder.clone(), self.inputs.clone());
        let (quality, has_no_consent) = (self.settings.quality, self.has_no_consent);
        let may_be_recorded = self.settings.may_record_plays();
        let prefers_albums = self.settings.prefer_album_version;
        let Some(slot) = self.slot(load) else {
            return;
        };
        if !slot.is_in_engine() {
            slot.stage = Stage::Searching;
        }
        let is_new_video = slot.song.kind == SongKind::Video
            && slot.start.is_zero()
            && !matches!(slot.stage, Stage::Replacing(_));
        let looks_on_albums = prefers_albums && is_new_video;
        let mut skip = slot.skip.clone();
        if has_no_consent {
            skip.push(WayId::Official);
        }
        let search = Search {
            song: slot.song.clone(),
            quality,
            may_be_recorded,
            skip,
        };
        let task = tokio::spawn(async move {
            sleep(wait).await;
            let mut found = None;
            if looks_on_albums {
                found = finder.find_on_an_album(&search).await;
                if found.is_none() {
                    let _ = inputs.send(Input::StaysAVideo(load));
                }
            }
            let found = match found {
                Some(found) => found,
                None => finder.find(&search).await,
            };
            let _ = inputs.send(Input::Found { load, found });
        });
        slot.task = Some(task.into());
        if !looks_on_albums {
            self.ask_for_parts(load, wait);
        }
    }

    fn ask_for_parts(&mut self, load: LoadId, wait: Duration) {
        if !self.settings.skip_parts_without_music {
            return;
        }
        let (finder, inputs) = (self.finder.clone(), self.inputs.clone());
        let retry_after = self.pace.before_asking_for_parts_again;
        let Some(slot) = self.slot(load) else {
            return;
        };
        let is_known = slot.parts.is_some() || slot.asking_parts.is_some();
        if is_known || slot.song.kind != SongKind::Video {
            return;
        }
        let video = slot.song.id.clone();
        let task = tokio::spawn(async move {
            sleep(wait).await;
            let parts = finder.parts_without_music(&video, retry_after).await;
            let _ = inputs.send(Input::Parts { load, parts });
        });
        slot.asking_parts = Some(task.into());
    }

    fn take_parts(&mut self, load: LoadId, parts: Arc<[Part]>) {
        if let Some(slot) = self.slot(load) {
            slot.asking_parts = None;
            slot.parts = Some(parts);
            self.leave_parts_out(load);
        }
    }

    fn leave_parts_out(&mut self, load: LoadId) {
        let slot = self.slot(load).filter(|slot| slot.is_in_engine());
        let Some(slot) = slot.filter(|slot| slot.parts.is_some()) else {
            return;
        };
        let cuts = slot.cuts(None);
        self.decks.leave_out(load, cuts);
    }

    fn leaves_a_part_out_of_the_backup(&mut self, at: Duration) -> bool {
        if !self.decks.backup.is_on_air() {
            return false;
        }
        let cuts = self.cuts();
        let Some(part) = cuts.entered(self.position, at) else {
            return false;
        };
        self.seek(part.end);
        true
    }

    fn cuts(&self) -> Cuts {
        let slot = self.current.as_ref();
        slot.map(|slot| slot.cuts(self.now.duration))
            .unwrap_or_default()
    }

    fn follow_search(&mut self, load: LoadId, found: Found) {
        if found.is_folder_full && !mem::replace(&mut self.has_told_full_folder, true) {
            self.tell(Message::CannotKeepSongs);
        }
        let must_ask = match &found.outcome {
            Ok(resolved) => resolved.ask_feed,
            Err(failed) => failed.ask_feed,
        };
        if must_ask {
            self.ask_feed(Cause::Trouble);
        }
        self.use_version(load, found.song);
        match found.outcome {
            Ok(resolved) => self.use_sound(load, resolved),
            Err(failed) if self.is_current(load) => self.current_failed(failed.error, failed.tried),
            Err(failed) => self.next_failed(load, &failed),
        }
    }

    fn use_version(&mut self, load: LoadId, song: Arc<Song>) {
        let Some(slot) = self.slot(load).filter(|slot| slot.song.id != song.id) else {
            return;
        };
        slot.song = song.clone();
        let entry = slot.entry;
        Arc::make_mut(&mut self.queue).exchange(entry, song);
        self.must_save_queue = true;
    }

    fn use_sound(&mut self, load: LoadId, resolved: Resolved) {
        let (is_current, join, at) = (self.is_current(load), self.join(), self.position);
        let can_prepare = self.decks.can_prepare();
        let as_account = resolved.playable == Playable::Official(Guise::Account);
        if as_account && !self.settings.may_record_plays() {
            return self.search(load, Duration::ZERO);
        }
        let Some(slot) = self.slot(load) else {
            return;
        };
        let Resolved {
            playable, tried, ..
        } = resolved;
        let before = slot.stage;
        let was_stream = slot.playable.as_ref().and_then(Playable::stream).is_some();
        slot.task = None;
        slot.offline_since = None;
        slot.tried = tried;
        slot.playable = Some(playable.clone());
        slot.stage = Stage::Loaded;
        match (before, playable) {
            (Stage::Replacing(_), Playable::Stream(stream)) if can_prepare && was_stream => {
                self.decks.replace(load, stream);
            }
            (_, Playable::Stream(stream)) if can_prepare && !is_current => {
                self.decks.prepare(load, stream, join);
            }
            _ => {
                slot.stage = Stage::Found;
                if matches!(before, Stage::Replacing(_)) {
                    slot.start = if is_current { at } else { slot.start };
                    if !is_current {
                        self.decks.unprepare();
                    }
                }
                self.load_what_was_found();
            }
        }
        self.leave_parts_out(load);
        self.look_ahead();
    }

    fn load_what_was_found(&mut self) {
        let play = self.wants_to_play;
        let slot = self.current.as_mut();
        let Some(slot) = slot.filter(|slot| slot.stage == Stage::Found) else {
            return;
        };
        let Some(playable) = slot.playable.clone() else {
            return;
        };
        if play || playable.stream().is_some() {
            slot.stage = Stage::Loaded;
            let load = slot.load;
            self.decks
                .load(load, &slot.song.id, playable, slot.start, play);
            self.leave_parts_out(load);
        }
    }

    fn join(&self) -> Join {
        let page = |slot: &Option<Slot>| slot.as_ref()?.song.album.as_ref()?.page.clone();
        let (current, next) = (page(&self.current), page(&self.next));
        if current.is_some() && current == next {
            Join::Album
        } else {
            Join::Other
        }
    }

    fn replace_stream(&mut self, load: LoadId, why: Why) {
        let provider = self.finder.provider.clone();
        let Some(slot) = self
            .slot(load)
            .filter(|slot| matches!(slot.stage, Stage::Loaded))
        else {
            return;
        };
        let Some(way) = slot.playable.as_ref().map(|it| it.way().clone()) else {
            return;
        };
        let times = slot.replacements_within(REPLACEMENTS_WITHIN, Instant::now());
        let advice = provider.report(&slot.song.id, &way, why);
        slot.stage = Stage::Replacing(why);
        if advice.next == Next::NextWay {
            slot.skip.push(way);
        }
        if advice.ask_feed {
            self.ask_feed(Cause::Trouble);
        }
        if times <= REPLACEMENTS {
            let wait = self.pace.between_replacements * (times.saturating_sub(2) as u32);
            self.search(load, wait);
        } else if self.is_current(load) {
            self.current_failed(ResolveError::Refused, Tried::new());
        } else {
            let failed = Failed {
                error: ResolveError::Refused,
                tried: Tried::new(),
                ask_feed: false,
            };
            self.next_failed(load, &failed);
        }
    }

    fn current_failed(&mut self, error: ResolveError, tried: Tried) {
        let now = Instant::now();
        let Some(slot) = &mut self.current else {
            return;
        };
        slot.tried = tried;
        let (load, song) = (slot.load, slot.song.clone());
        match error {
            ResolveError::Offline if slot.stage == Stage::Replacing(Why::Damaged) => {
                self.fail(Message::SavedSongDamaged(song));
            }
            ResolveError::Offline => {
                slot.skip.retain(|way| *way != WayId::Official);
                let since = *slot.offline_since.get_or_insert(now);
                if !self.wants_to_play || now - since >= self.pace.longest_offline {
                    self.give_up(Message::Offline);
                } else {
                    self.search(load, self.pace.before_trying_offline_again);
                }
            }
            ResolveError::Untrusted => self.give_up(Message::Untrusted),
            ResolveError::TooManySongs { retry_in } => {
                self.tell(Message::TooManySongs { retry_in });
                self.search(load, retry_in);
            }
            why => {
                self.block(&song.id, &why);
                self.fail(Message::CannotPlay { song, why });
            }
        }
    }

    fn next_failed(&mut self, load: LoadId, failed: &Failed) {
        let Some(next) = self.next.take_if(|next| next.load == load) else {
            return;
        };
        if next.is_in_engine() {
            self.decks.unprepare();
        }
        let is_blocked = self.block(&next.song.id, &failed.error);
        if let Some(slot) = &mut self.current {
            slot.failed_successors += if is_blocked { 1 } else { FAILURES_IN_A_ROW };
        }
        self.look_ahead();
    }

    fn block(&mut self, song: &VideoId, why: &ResolveError) -> bool {
        let reason: Option<Reason> = match why {
            ResolveError::Unavailable(reason) | ResolveError::NeedsAccount(reason) => Some(*reason),
            _ => None,
        };
        if reason.is_some() {
            Arc::make_mut(&mut self.queue).block(song, reason);
        }
        reason.is_some()
    }

    fn fail(&mut self, message: Message) {
        self.failed_in_a_row += 1;
        if self.failed_in_a_row >= FAILURES_IN_A_ROW {
            self.tell(message);
            return self.give_up(Message::StoppedAfterFailures);
        }
        if !self.wants_to_play {
            return self.give_up(message);
        }
        self.tell(message);
        self.silence();
        let (inputs, wait) = (self.inputs.clone(), self.pace.before_moving_on);
        if let Some(slot) = &mut self.current {
            let load = slot.load;
            let task = tokio::spawn(async move {
                sleep(wait).await;
                let _ = inputs.send(Input::MoveOn(load));
            });
            slot.stage = Stage::Failed;
            slot.task = Some(task.into());
        }
    }

    fn give_up(&mut self, message: Message) {
        self.tell(message);
        self.wants_to_play = false;
        self.silence();
        self.save_position();
    }

    fn silence(&mut self) {
        self.decks.stop();
        self.next.take_if(|next| next.is_in_engine());
        if let Some(slot) = &mut self.current {
            slot.wait_at(self.position);
        }
    }

    fn find_similar(&mut self) {
        let is_wanted = self.settings.similar_songs_at_end || self.similar.is_station;
        let ends_with_music = |timer: SleepTimer| timer.ends_with_music();
        if self.sleep_timer.is_some_and(ends_with_music) {
            return;
        }
        let is_last = self.queue.repeat() == Repeat::Off
            && self.queue.songs_ahead(|song| self.is_unwanted(song)) == 0;
        let Some(slot) = &self.current else {
            return;
        };
        if !is_wanted
            || !is_last
            || !(slot.is_in_engine() || slot.is_over)
            || self.similar.asking.is_some()
            || self.similar.gave_nothing_for == Some(slot.entry)
        {
            return;
        }
        let to = match self.similar.more.take() {
            Some(more) => SimilarTo::More(more),
            None => SimilarTo::Song(slot.song.id.clone()),
        };
        self.ask_similar(to, false);
    }

    fn ask_similar(&mut self, to: SimilarTo, is_new_station: bool) {
        self.asks += 1;
        let number = self.asks;
        let (provider, inputs) = (self.finder.provider.clone(), self.inputs.clone());
        let task = tokio::spawn(async move {
            let answer = provider.similar(&to).await;
            let _ = inputs.send(Input::Similar { number, answer });
        });
        self.similar.asking = Some(Asking {
            number,
            is_new_station,
            _task: task.into(),
        });
    }

    fn take_similar(&mut self, number: u64, answer: Result<UpNext, ResolveError>) {
        let asking = &mut self.similar.asking;
        let Some(asking) = asking.take_if(|asking| asking.number == number) else {
            return;
        };
        match answer {
            Ok(found) if asking.is_new_station => {
                self.play_songs(similar(found.songs), found.current, Duration::ZERO);
                self.similar.more = found.next;
                self.similar.is_station = true;
            }
            Ok(mut found) => {
                let bans = &self.settings.never_play;
                let is_new = |song: &Song| song.playable && !self.queue.has_song(song);
                found
                    .songs
                    .retain(|song| is_new(song) && !bans.forbid(song));
                self.similar.more = found.next;
                if found.songs.is_empty() {
                    self.find_nothing_similar();
                } else {
                    self.edit(|queue| queue.add_last(similar(found.songs)));
                }
            }
            Err(error) if asking.is_new_station => self.tell(Message::NothingSimilar(error)),
            Err(_) => self.find_nothing_similar(),
        }
    }

    fn find_nothing_similar(&mut self) {
        let Some(slot) = &mut self.current else {
            return;
        };
        self.similar.gave_nothing_for = Some(slot.entry);
        if !slot.is_over {
            return;
        }
        if slot.is_in_engine() && self.engine_state != PlayState::Idle {
            slot.is_over = false;
            return;
        }
        if !slot.is_in_engine() {
            self.tell(Message::NothingLeftToPlay);
        }
        self.finish();
    }

    fn set_volume(&mut self, volume: Volume, is_muted: bool) {
        self.now.volume = volume;
        self.now.is_muted = is_muted;
        self.apply_volume();
        self.store.save_volume(volume, is_muted);
    }

    fn apply_volume(&mut self) {
        let volume = if self.now.is_muted {
            Volume::from(0)
        } else {
            self.now.volume.softened(self.loudness)
        };
        self.decks.set_volume(volume);
    }

    fn apply_effects(&self) {
        let effects = self.settings.effects(self.now.tune);
        let engine = self.decks.engine();
        engine.send(audio::Command::SetEffects(effects));
    }

    fn use_settings(&mut self, settings: Settings) {
        let before = mem::replace(&mut self.settings, settings);
        self.apply_settings();
        if before.is_private && !self.settings.is_private {
            self.must_save_queue = true;
            self.must_save_position = true;
        }
        self.ask_for_parts_or_play_them();
        self.leave_a_song_that_was_banned(&before);
        self.look_ahead();
    }

    fn ask_for_parts_or_play_them(&mut self) {
        let skips = self.settings.skip_parts_without_music;
        let slots = self.current.iter().chain(&self.next);
        let loads: Vec<_> = slots.map(|slot| slot.load).collect();
        for load in loads {
            if skips {
                self.ask_for_parts(load, Duration::ZERO);
            } else if let Some(slot) = self.slot(load) {
                slot.asking_parts = None;
                let had_parts = slot.parts.take().is_some();
                if had_parts && slot.is_in_engine() {
                    self.decks.leave_out(load, Cuts::default());
                }
            }
        }
    }

    fn leave_a_song_that_was_banned(&mut self, before: &Settings) {
        let Some(song) = self.current.as_ref().map(|slot| &slot.song) else {
            return;
        };
        if !self.settings.never_play.forbid(song) || before.never_play.forbid(song) {
            return;
        }
        if let Some(entry) = self.upcoming(Step::Asked) {
            return self.enter(entry, Duration::ZERO);
        }
        self.silence();
        if let Some(slot) = &mut self.current {
            slot.is_over = true;
        }
        self.advance(Step::Asked);
    }

    fn apply_settings(&mut self) {
        self.decks.backup.be_private(self.settings.is_private);
        if self.settings.is_private
            && let Some(slot) = &mut self.current
            && matches!(slot.play, Play::Counting(_))
        {
            slot.play = Play::Over;
        }
        if !self.settings.may_record_plays() {
            self.leave_the_account();
        }
        let settings = &self.settings;
        let choice = match &settings.output_device {
            Some(id) => DeviceChoice::Chosen(DeviceId(id.clone())),
            None => DeviceChoice::WindowsDefault,
        };
        let engine = self.decks.engine();
        engine.send(audio::Command::SetDevice(choice));
        let pauses = settings.pause_on_unplug;
        engine.send(audio::Command::PauseOnLoss(pauses));
        self.finder.songs.set_limit(settings.song_cache_mb);
        self.apply_effects();
    }

    /// YouTube's page adds what an account plays to its history, so a signed-in page has to
    /// go as soon as nothing may be recorded. Its song goes on another way, if there is one.
    fn leave_the_account(&mut self) {
        let is_signed_in = |slot: &Slot| {
            let as_account = Playable::Official(Guise::Account);
            slot.playable.as_ref() == Some(&as_account)
        };
        self.next.take_if(|next| is_signed_in(next));
        self.decks.backup.sign_out();
        let start = self.position;
        let is_affected = |slot: &&mut Slot| is_signed_in(slot) && slot.stage != Stage::Failed;
        let Some(slot) = self.current.as_mut().filter(is_affected) else {
            return;
        };
        let was_wanted = slot.stage != Stage::Waiting;
        slot.playable = None;
        slot.wait_at(start);
        let load = slot.load;
        if was_wanted && self.wants_to_play {
            self.search(load, Duration::ZERO);
        }
    }

    fn count_play(&mut self, now: Duration) {
        let is_recorded_there = self.decks.backup.is_signed_in();
        let may_record = self.settings.may_record_plays();
        let length = self.now.duration;
        let Some(slot) = &mut self.current else {
            return;
        };
        let hearing = match &mut slot.play {
            Play::Counting(hearing) => hearing,
            Play::Over => return,
            Play::NotStarted if self.settings.is_private => {
                slot.play = Play::Over;
                return;
            }
            Play::NotStarted => {
                slot.play = Play::Counting(Hearing::starts(self.listener.account(), now));
                return self.reporter.starts(&slot.song, length);
            }
        };
        hearing.goes_to(now);
        let for_history = length.map_or(COUNTS_AFTER, |length| COUNTS_AFTER.min(length / 2));
        if hearing.heard >= for_history
            && !mem::replace(&mut hearing.is_in_history, true)
            && may_record
            && !is_recorded_there
        {
            self.listener.keep_play(hearing.account, slot.song.clone());
        }
        let for_reports = length.and_then(listen::enough_of);
        if for_reports.is_some_and(|enough| hearing.heard >= enough)
            && !mem::replace(&mut hearing.is_reported, true)
        {
            self.reporter.counts(&slot.song, length, hearing.since);
        }
    }

    fn ask_feed(&self, cause: Cause) {
        let feed = self.feed.clone().filter(|_| self.settings.fetch_fixes);
        let Some(feed) = feed else {
            return;
        };
        let inputs = self.inputs.clone();
        tokio::spawn(async move {
            match feed.look(cause, SystemTime::now()).await {
                Ok(rules) => {
                    let _ = inputs.send(Input::NewRules(rules));
                }
                Err(
                    FeedError::NotFetched(FetchError::NotYet)
                    | FeedError::NoKey
                    | FeedError::NotNewer { .. },
                ) => {}
                Err(error) => tracing::warn!(%error, "the fixes feed was not used"),
            }
        });
    }

    fn expect_to_play(&mut self) {
        self.wake_up();
        self.wants_to_play = true;
        self.failed_in_a_row = 0;
        self.leave_video();
    }

    fn wait_before_a_jump(&mut self) -> Duration {
        let now = Instant::now();
        let last = self.jumped_at.replace(now);
        let is_quick = last.is_some_and(|at| now - at < self.pace.between_jumps);
        let wait = self.finder.provider.pause_before_next();
        if is_quick {
            wait.max(self.pace.between_jumps)
        } else {
            wait
        }
    }

    fn until_jumps_settle(&self) -> Duration {
        let since = self.jumped_at.map(|at| at.elapsed());
        since.map_or(Duration::ZERO, |since| {
            self.pace.between_jumps.saturating_sub(since)
        })
    }

    fn new_slot(&mut self, entry: EntryId, start: Duration) -> Option<Slot> {
        let song = self.queue.entry(entry)?.song.clone();
        Some(Slot::new(self.new_load(), entry, song, start))
    }

    fn new_load(&mut self) -> LoadId {
        self.loads += 1;
        LoadId(self.loads)
    }

    fn slot(&mut self, load: LoadId) -> Option<&mut Slot> {
        let mut slots = self.current.iter_mut().chain(&mut self.next);
        slots.find(|slot| slot.load == load)
    }

    fn is_current(&self, load: LoadId) -> bool {
        self.current.as_ref().is_some_and(|slot| slot.load == load)
    }

    fn is_next_in_engine(&self) -> bool {
        self.next.as_ref().is_some_and(Slot::is_in_engine)
    }

    fn set_position(&mut self, at: Duration) {
        self.position = at;
        self.must_save_position = true;
    }

    fn save_position(&mut self) {
        if mem::take(&mut self.must_save_position) {
            let entry = self.current.as_ref().map(|slot| slot.entry);
            self.store.save_position(entry, self.position);
        }
    }

    fn tell(&self, message: Message) {
        let _ = self.outputs.messages.send(message);
    }

    fn state(&self) -> PlayState {
        let Some(slot) = &self.current else {
            return PlayState::Idle;
        };
        match (self.wants_to_play, slot.stage) {
            (false, _) if slot.is_over => PlayState::Idle,
            (false, _) => PlayState::Paused,
            (true, Stage::Loaded | Stage::Replacing(_)) => match self.engine_state {
                PlayState::Idle | PlayState::Paused => PlayState::Loading,
                state => state,
            },
            (true, _) if slot.offline_since.is_some() => PlayState::Reconnecting,
            (true, _) => PlayState::Loading,
        }
    }

    fn publish(&mut self) {
        if mem::take(&mut self.must_save_queue) {
            self.store.save_queue(self.queue.saved());
        }
        self.now.state = self.state();
        self.now.watched = self.decks.backup.watched();
        self.now.can_undo_clear = self.cleared.is_some();
        self.now.is_finding_similar = self.similar.asking.is_some();
        self.now.sleep = self.sleep_timer.map(|timer| timer.view(Moment::now()));
        let playable = self
            .current
            .as_ref()
            .and_then(|slot| slot.playable.as_ref());
        let stream = playable.and_then(Playable::stream);
        let song = self.current.as_ref().map(|slot| &slot.song);
        self.now.way = playable.map(|playable| playable.way().clone());
        self.now.ad = self.decks.backup.ad().map(whole_seconds);
        self.now.duration = stream
            .map(|stream| stream.duration)
            .or_else(|| self.decks.backup.length())
            .or_else(|| song.and_then(|song| song.duration));
        self.now.cuts = self.cuts();
        let tried = self.current.as_ref().map(|slot| slot.tried.clone());
        self.now.tried = tried.unwrap_or_default();
        let video = self.decks.backup.video_clock();
        if let Some(clock) = video {
            self.now.state = clock.state;
            self.now.duration = clock.length;
            self.now.ad = clock.ad.map(whole_seconds);
            self.now.cuts = Cuts::default();
            self.now.way = None;
        }
        self.outputs.view.send_if_modified(|view| {
            let is_new = !Arc::ptr_eq(&view.queue, &self.queue) || view.now != self.now;
            if is_new {
                view.queue = self.queue.clone();
                view.now = self.now.clone();
            }
            is_new
        });
        let position = match video {
            Some(clock) => Position {
                entry: None,
                at: clock.at,
                rate: 1.0,
            },
            None => Position {
                entry: self.current.as_ref().map(|slot| slot.entry),
                at: self.position,
                rate: self.rate,
            },
        };
        self.outputs
            .position
            .send_if_modified(|told| mem::replace(told, position) != position);
    }
}

fn chosen(songs: Vec<Song>, origin: Option<Named>) -> Batch {
    Batch {
        songs,
        origin,
        added_by: AddedBy::Listener,
    }
}

fn similar(songs: Vec<Song>) -> Batch {
    Batch {
        songs,
        origin: None,
        added_by: AddedBy::Radio,
    }
}

fn whole_seconds(time: Duration) -> Duration {
    Duration::from_secs(time.as_millis().div_ceil(1_000) as u64)
}

fn seed() -> u64 {
    RandomState::new().build_hasher().finish()
}
