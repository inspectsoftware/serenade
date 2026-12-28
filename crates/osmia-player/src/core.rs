use std::{
    hash::{BuildHasher, Hasher, RandomState},
    mem,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use osmia_audio::{self as audio, DeviceChoice, DeviceId, Engine, Event, Join, PlayState};
use osmia_core::{
    VideoId, Volume,
    catalogue::{Continuation, Named, Song, UpNext},
    provider::{Failed, Next, Reason, ResolveError, Resolved, SimilarTo, StreamProvider, Tried},
    queue::{AddedBy, Batch, Cleared, EntryId, Queue, Repeat, Step},
    settings::Settings,
    stream::{LoadId, Why},
};
use osmia_services::{Cause, Feed, FeedError};
use osmia_store::Store;
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    task::spawn_blocking,
    time::{interval, sleep},
};

use crate::{
    Command, Message, Now, Parts, Position, View,
    finder::{Finder, Found},
    player::{Input, Outputs},
    slot::{Slot, Stage, Task},
};

const FAILURES_IN_A_ROW: usize = 5;
const REPLACEMENTS: usize = 5;
const REPLACEMENTS_WITHIN: Duration = Duration::from_mins(10);
const PREVIOUS_RESTARTS_AFTER: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub between_jumps: Duration,
    pub before_moving_on: Duration,
    pub before_trying_offline_again: Duration,
    pub longest_offline: Duration,
    pub between_replacements: Duration,
    pub between_saves: Duration,
    pub between_feed_checks: Duration,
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
        }
    }
}

pub struct Core<P> {
    finder: Arc<Finder<P>>,
    engine: Engine,
    store: Store,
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
    wants_to_play: bool,
    engine_state: PlayState,
    failed_in_a_row: usize,
    jumped_at: Option<Instant>,
    similar: Similar,
    asks: u64,
    has_told_full_folder: bool,
    now: Now,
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
    ) -> (Self, UnboundedReceiver<Event>) {
        let finder = Finder {
            provider: parts.provider,
            songs: parts.songs,
            network: parts.network,
        };
        let View { queue, now } = outputs.view.borrow().clone();
        let position = outputs.position.borrow().at;
        let core = Self {
            finder: Arc::new(finder),
            engine: parts.engine,
            store: parts.store,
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
            wants_to_play: false,
            engine_state: PlayState::Idle,
            failed_in_a_row: 0,
            jumped_at: None,
            similar: Similar::default(),
            asks: 0,
            has_told_full_folder: false,
            now,
        };
        (core, parts.events)
    }

    pub async fn run(
        mut self,
        mut inputs: UnboundedReceiver<Input>,
        mut events: UnboundedReceiver<Event>,
    ) {
        self.set_up();
        let mut saves = interval(self.pace.between_saves);
        let mut feed_checks = interval(self.pace.between_feed_checks);
        loop {
            tokio::select! {
                input = inputs.recv() => match input {
                    None | Some(Input::Quit) => break,
                    Some(input) => self.take(input),
                },
                event = events.recv() => match event {
                    None => break,
                    Some(event) => self.hear(event),
                },
                _ = saves.tick() => self.save_position(),
                _ = feed_checks.tick() => self.ask_feed(Cause::NewDay),
            }
            self.publish();
        }
        self.save_position();
        let engine = self.engine;
        let _ = spawn_blocking(move || drop(engine)).await;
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
        self.engine.send(audio::Command::ListDevices);
        self.publish();
    }

    fn take(&mut self, input: Input) {
        match input {
            Input::Command(command) => self.obey(command),
            Input::Found { load, found } => self.follow_search(load, found),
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
            Command::Toggle if self.wants_to_play => self.pause(),
            Command::Toggle | Command::Play => self.play(),
            Command::Pause => self.pause(),
            Command::Seek(to) => self.seek(to),
            Command::Next => self.go_forward(),
            Command::Previous => self.go_back(),
            Command::Shuffle(true) => self.edit(|queue| queue.shuffle(seed())),
            Command::Shuffle(false) => self.edit(Queue::unshuffle),
            Command::Repeat(repeat) => self.edit(|queue| queue.set_repeat(repeat)),
            Command::SetVolume(volume) => self.set_volume(volume, false),
            Command::Mute(is_muted) => self.set_volume(self.now.volume, is_muted),
            Command::UseSettings(settings) => {
                self.settings = settings;
                self.apply_settings();
                self.look_ahead();
            }
            Command::ListDevices => self.engine.send(audio::Command::ListDevices),
            Command::LookForFixes => self.ask_feed(Cause::Trouble),
        }
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Position { load, at } => {
                let slot = self.current.as_ref();
                if slot.is_some_and(|slot| slot.load == load && !slot.is_over) {
                    self.set_position(at);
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
                        self.advance(Step::SongEnded);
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
        if let Some(entry) = self.queue.next(Step::Asked) {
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
        let restarts = self.position > PREVIOUS_RESTARTS_AFTER;
        if restarts || self.queue.previous().is_none() {
            return self.seek(Duration::ZERO);
        }
        self.expect_to_play();
        let wait = self.wait_before_a_jump();
        if let Some(entry) = Arc::make_mut(&mut self.queue).go_back() {
            self.begin(entry, Duration::ZERO, wait);
        }
    }

    fn play(&mut self) {
        if self.wants_to_play {
            return;
        }
        let after = self.queue.next(Step::SongEnded);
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
            Stage::Loaded | Stage::Replacing(_) => {
                self.engine.send(audio::Command::Play);
                self.look_ahead();
            }
        }
    }

    fn pause(&mut self) {
        self.wants_to_play = false;
        self.engine.send(audio::Command::Pause);
        self.save_position();
    }

    fn seek(&mut self, to: Duration) {
        let Some(slot) = &mut self.current else {
            return;
        };
        slot.is_over = false;
        slot.start = to;
        if slot.is_in_engine() {
            self.engine.send(audio::Command::Seek(to));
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
        if let Some(entry) = self.queue.next(step) {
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
        self.set_position(Duration::ZERO);
        if let Some(slot) = &mut self.current {
            slot.is_over = true;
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
            self.engine.send(audio::Command::Skip);
            if self.wants_to_play {
                self.engine.send(audio::Command::Play);
            }
        } else {
            self.engine.send(audio::Command::Stop);
        }
        self.put_first(next);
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

    fn look_ahead(&mut self) {
        let wanted = self.queue.next(Step::SongEnded);
        if self
            .next
            .take_if(|next| Some(next.entry) != wanted)
            .is_some_and(|next| next.is_in_engine())
        {
            self.engine.send(audio::Command::Unprepare);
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
            let load = self.next.as_ref().map(|next| next.load);
            load.into_iter()
                .for_each(|load| self.search(load, Duration::ZERO));
        }
    }

    fn search(&mut self, load: LoadId, wait: Duration) {
        let (finder, inputs) = (self.finder.clone(), self.inputs.clone());
        let quality = self.settings.quality;
        let Some(slot) = self.slot(load) else {
            return;
        };
        if !slot.is_in_engine() {
            slot.stage = Stage::Searching;
        }
        let (song, skip) = (slot.song.clone(), slot.skip.clone());
        let task = tokio::spawn(async move {
            sleep(wait).await;
            let found = finder.find(&song, quality, &skip).await;
            let _ = inputs.send(Input::Found { load, found });
        });
        slot.task = Some(task.into());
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
        match found.outcome {
            Ok(resolved) => self.use_stream(load, resolved),
            Err(failed) if self.is_current(load) => self.current_failed(failed.error, failed.tried),
            Err(failed) => self.next_failed(load, &failed),
        }
    }

    fn use_stream(&mut self, load: LoadId, resolved: Resolved) {
        let (is_current, join) = (self.is_current(load), self.join());
        let play = self.wants_to_play;
        let Some(slot) = self.slot(load) else {
            return;
        };
        let Resolved { stream, tried, .. } = resolved;
        let before = mem::replace(&mut slot.stage, Stage::Loaded);
        let start = slot.start;
        slot.task = None;
        slot.offline_since = None;
        slot.tried = tried;
        slot.stream = Some(stream.clone());
        self.engine.send(match before {
            Stage::Replacing(_) => audio::Command::Replace { load, stream },
            _ if is_current => audio::Command::Load {
                load,
                stream,
                start,
                play,
            },
            _ => audio::Command::Prepare { load, stream, join },
        });
        self.look_ahead();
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
        let Some(way) = slot.stream.as_ref().map(|stream| stream.way.clone()) else {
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
                let since = *slot.offline_since.get_or_insert(now);
                if !self.wants_to_play || now - since >= self.pace.longest_offline {
                    self.give_up(Message::Offline);
                } else {
                    self.search(load, self.pace.before_trying_offline_again);
                }
            }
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
            self.engine.send(audio::Command::Unprepare);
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
        self.engine.send(audio::Command::Stop);
        self.next.take_if(|next| next.is_in_engine());
        if let Some(slot) = &mut self.current {
            slot.wait_at(self.position);
        }
    }

    fn find_similar(&mut self) {
        let is_wanted = self.settings.similar_songs_at_end || self.similar.is_station;
        let is_last = self.queue.repeat() == Repeat::Off && self.queue.songs_ahead() == 0;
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
                let is_new = |song: &Song| song.playable && !self.queue.has_song(&song.id);
                found.songs.retain(is_new);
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

    fn apply_volume(&self) {
        let volume = if self.now.is_muted {
            Volume::from(0)
        } else {
            self.now.volume
        };
        self.engine.send(audio::Command::SetVolume(volume));
    }

    fn apply_settings(&self) {
        let settings = &self.settings;
        let choice = match &settings.output_device {
            Some(id) => DeviceChoice::Chosen(DeviceId(id.clone())),
            None => DeviceChoice::WindowsDefault,
        };
        self.engine.send(audio::Command::SetDevice(choice));
        let pauses = settings.pause_on_unplug;
        self.engine.send(audio::Command::PauseOnLoss(pauses));
        self.finder.songs.set_limit(settings.song_cache_mb);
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
                Err(FeedError::NotYet | FeedError::NoKey | FeedError::NotNewer { .. }) => {}
                Err(error) => tracing::warn!(%error, "the fixes feed was not used"),
            }
        });
    }

    fn expect_to_play(&mut self) {
        self.wants_to_play = true;
        self.failed_in_a_row = 0;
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

    fn new_slot(&mut self, entry: EntryId, start: Duration) -> Option<Slot> {
        let song = self.queue.entry(entry)?.song.clone();
        self.loads += 1;
        Some(Slot::new(LoadId(self.loads), entry, song, start))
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
        self.now.can_undo_clear = self.cleared.is_some();
        self.now.is_finding_similar = self.similar.asking.is_some();
        let stream = self.current.as_ref().and_then(|slot| slot.stream.as_ref());
        let song = self.current.as_ref().map(|slot| &slot.song);
        self.now.way = stream.map(|stream| stream.way.clone());
        self.now.duration = stream
            .map(|stream| stream.duration)
            .or_else(|| song.and_then(|song| song.duration));
        let tried = self.current.as_ref().map(|slot| slot.tried.clone());
        self.now.tried = tried.unwrap_or_default();
        self.outputs.view.send_if_modified(|view| {
            let is_new = !Arc::ptr_eq(&view.queue, &self.queue) || view.now != self.now;
            if is_new {
                view.queue = self.queue.clone();
                view.now = self.now.clone();
            }
            is_new
        });
        let position = Position {
            entry: self.current.as_ref().map(|slot| slot.entry),
            at: self.position,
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

fn seed() -> u64 {
    RandomState::new().build_hasher().finish()
}
