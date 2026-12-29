use std::{
    ops::Range,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::Bytes;
use serenade_core::{
    SecretUrl,
    stream::{Stream, StreamSource, Why},
};
use serenade_net::{Net, NetError, piece};
use serenade_store::{Lost, SongFile, SongStore};
use symphonia::core::io::MediaSource;
use tokio::{runtime::Handle, sync::Notify};

use super::{
    file::FileReader,
    hls::{self, Segment, SegmentReader},
    padding::TAIL,
};

const PIECE: u64 = 1 << 20;
const FIRST_REQUEST: u64 = PIECE / 4;
const LEAD: Duration = Duration::from_secs(120);
const KEPT_IN_MEMORY: usize = 64 << 20;
const LONGEST_WAIT: Duration = Duration::from_secs(30);
const SERVER_ERRORS_ACCEPTED: u32 = 3;

pub type Report = Arc<dyn Fn(Why) + Send + Sync>;

#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoData {
    #[error("the reader was stopped")]
    Stopped,
    #[error("the source ends here")]
    EndsHere,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Plan {
    File {
        url: Option<SecretUrl>,
        ranges: Vec<Range<u64>>,
        kept: Option<SongFile>,
    },
    Playlist(SecretUrl),
    Segments(Vec<Segment>),
}

impl Plan {
    fn of(stream: &Stream, songs: &SongStore) -> Self {
        let (url, length, kept) = match &stream.source {
            StreamSource::Hls(url) => return Self::Playlist(url.clone()),
            StreamSource::File { url, length } => {
                let kept = stream.keep_in.and_then(|id| songs.file(id));
                let kept = kept.filter(|file| file.length() == *length);
                (Some(url.clone()), *length, kept)
            }
            StreamSource::Stored(id) => {
                let kept = songs.file(*id);
                (None, kept.as_ref().map_or(0, SongFile::length), kept)
            }
        };
        let starts_small = !kept.as_ref().is_some_and(|file| file.has(0));
        Self::File {
            url,
            ranges: ranges(length, starts_small),
            kept,
        }
    }

    fn pieces(&self) -> usize {
        match self {
            Self::File { ranges, .. } => ranges.len(),
            Self::Playlist(_) => 0,
            Self::Segments(segments) => segments.len(),
        }
    }
}

fn slot_of(range: &Range<u64>) -> usize {
    (range.start / PIECE) as usize
}

fn ranges(length: u64, starts_small: bool) -> Vec<Range<u64>> {
    let first = starts_small.then_some(FIRST_REQUEST);
    let first = [0].into_iter().chain(first);
    let starts = first.chain((PIECE..).step_by(PIECE as usize));
    let starts: Vec<u64> = starts.take_while(|start| *start < length).collect();
    let ends = starts.iter().skip(1).copied().chain([length]);
    starts
        .iter()
        .copied()
        .zip(ends)
        .map(|(a, b)| a..b)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Good,
    Stalled,
    NeedsStream,
}

struct State {
    plan: Plan,
    parts: Vec<Option<Bytes>>,
    reader_at: usize,
    awaited: Vec<usize>,
    line: Line,
    ends_at_gap: bool,
    closed: bool,
}

struct Shared {
    songs: SongStore,
    duration: Duration,
    expires_at: Mutex<Option<Instant>>,
    state: Mutex<State>,
    arrived: Condvar,
    changed: Notify,
    report: Report,
}

#[derive(Clone)]
pub struct Pieces(Arc<Shared>);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Job {
    Load { at: usize, what: Load },
    Wait,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Load {
    Kept(SongFile, Range<u64>),
    Range(SecretUrl, Range<u64>),
    Segment(SecretUrl),
    Playlist(SecretUrl),
}

enum Loaded {
    Part(Bytes),
    Playlist(Vec<Segment>),
}

impl Pieces {
    pub fn load(
        net: Net,
        songs: SongStore,
        runtime: &Handle,
        stream: &Stream,
        report: Report,
    ) -> Self {
        let plan = Plan::of(stream, &songs);
        let pieces = Self(Arc::new(Shared {
            songs,
            duration: stream.duration,
            expires_at: Mutex::new(stream.expires_at),
            state: Mutex::new(State {
                parts: vec![None; plan.pieces()],
                plan,
                reader_at: 0,
                awaited: Vec::new(),
                line: Line::Good,
                ends_at_gap: false,
                closed: false,
            }),
            arrived: Condvar::new(),
            changed: Notify::new(),
            report,
        }));
        runtime.spawn(pieces.clone().run(net));
        pieces
    }

    pub fn close(&self) {
        self.state().closed = true;
        self.0.arrived.notify_all();
        self.0.changed.notify_one();
    }

    pub fn stop(&self, reader: &Stop) {
        let state = self.state();
        reader.0.store(true, Ordering::Release);
        drop(state);
        self.0.arrived.notify_all();
    }

    pub fn end_at_gap(&self) {
        self.state().ends_at_gap = true;
        self.0.arrived.notify_all();
    }

    pub fn is_stalled(&self) -> bool {
        self.state().line == Line::Stalled
    }

    pub fn is_complete(&self) -> bool {
        let state = self.state();
        let is_kept = |at: usize| match &state.plan {
            Plan::File {
                kept: Some(file),
                ranges,
                ..
            } => file.has(slot_of(&ranges[at])),
            _ => false,
        };
        let count = state.parts.len();
        count > 0 && (state.reader_at..count).all(|at| state.parts[at].is_some() || is_kept(at))
    }

    pub fn accepts(&self, stream: &Stream) -> bool {
        match (&self.state().plan, &stream.source) {
            (Plan::File { ranges, .. }, StreamSource::File { length, .. }) => {
                ranges.last().is_some_and(|last| last.end == *length)
            }
            (Plan::File { kept, .. }, StreamSource::Stored(id)) => {
                kept.as_ref().is_some_and(|file| file.id() == *id)
            }
            (Plan::Playlist(_) | Plan::Segments(_), StreamSource::Hls(_)) => true,
            _ => false,
        }
    }

    pub fn use_address_of(&self, stream: &Stream) {
        *lock(&self.0.expires_at) = stream.expires_at;
        let new = Plan::of(stream, &self.0.songs);
        let mut state = self.state();
        match (&mut state.plan, new) {
            (
                Plan::File { url, kept, .. },
                Plan::File {
                    url: new_url,
                    kept: new_kept,
                    ..
                },
            ) => {
                *url = new_url;
                *kept = new_kept;
            }
            (plan, new) => *plan = new,
        }
        state.line = Line::Good;
        drop(state);
        self.0.changed.notify_one();
    }

    pub fn reader(
        &self,
        time: Duration,
        stop: &Stop,
    ) -> Result<(Box<dyn MediaSource>, Duration), NoData> {
        let length = match &self.state().plan {
            Plan::File { ranges, .. } => Some(ranges.last().map_or(0, |last| last.end)),
            Plan::Playlist(_) | Plan::Segments(_) => None,
        };
        if let Some(length) = length {
            let reader = FileReader::new(self.clone(), length, stop.clone());
            return Ok((Box::new(reader), Duration::ZERO));
        }
        let (reader, start) = SegmentReader::at(self.clone(), time, stop.clone())?;
        Ok((Box::new(reader), start))
    }

    pub fn end_of_file(&self, stop: &Stop) -> Vec<u8> {
        let length = match &self.state().plan {
            Plan::File { ranges, .. } => ranges.last().map_or(0, |last| last.end),
            Plan::Playlist(_) | Plan::Segments(_) => return Vec::new(),
        };
        let reader = FileReader::new(self.clone(), length, stop.clone());
        reader.last_bytes(TAIL).unwrap_or_default()
    }

    pub(super) fn file_range(&self, byte: u64) -> Option<(usize, u64)> {
        match &self.state().plan {
            Plan::File { ranges, .. } => {
                let at = ranges.partition_point(|range| range.end <= byte);
                Some((at, ranges.get(at)?.start))
            }
            _ => None,
        }
    }

    pub(super) fn segment_at(
        &self,
        time: Duration,
        stop: &Stop,
    ) -> Result<(usize, Duration), NoData> {
        let state = self.wait(stop, |state| matches!(state.plan, Plan::Segments(_)))?;
        let Plan::Segments(segments) = &state.plan else {
            return Err(NoData::EndsHere);
        };
        let after = segments.partition_point(|segment| segment.start <= time);
        let at = after.saturating_sub(1);
        let start = segments.get(at).map(|segment| segment.start);
        Ok((at, start.unwrap_or_default()))
    }

    pub(super) fn part(&self, at: usize, stop: &Stop) -> Result<Option<Bytes>, NoData> {
        let mut state = self.state();
        if stop.is_set() {
            return Err(NoData::Stopped);
        }
        if at >= state.parts.len() {
            return Ok(None);
        }
        let moved = state.reader_at != at;
        state.reader_at = at;
        if let Some(part) = &state.parts[at] {
            let part = part.clone();
            drop(state);
            if moved {
                self.0.changed.notify_one();
            }
            return Ok(Some(part));
        }
        state.awaited.push(at);
        drop(state);
        self.0.changed.notify_one();
        let is_there = |state: &State| state.parts.get(at).is_none_or(Option::is_some);
        let part = self
            .wait(stop, is_there)
            .map(|state| state.parts.get(at).cloned().flatten());
        self.no_longer_await(at);
        part
    }

    fn no_longer_await(&self, part: usize) {
        let mut state = self.state();
        if let Some(at) = state.awaited.iter().position(|awaited| *awaited == part) {
            state.awaited.swap_remove(at);
        }
        drop(state);
        self.0.changed.notify_one();
    }

    fn wait(
        &self,
        stop: &Stop,
        is_ready: impl Fn(&State) -> bool,
    ) -> Result<MutexGuard<'_, State>, NoData> {
        let mut state = self.state();
        loop {
            if stop.is_set() || state.closed {
                return Err(NoData::Stopped);
            }
            if is_ready(&state) {
                return Ok(state);
            }
            if state.ends_at_gap {
                return Err(NoData::EndsHere);
            }
            state = self
                .0
                .arrived
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    async fn run(self, net: Net) {
        let mut failures = 0;
        loop {
            let job = self.next_job();
            let (at, what) = match &job {
                Job::End => return,
                Job::Wait => {
                    self.0.changed.notified().await;
                    continue;
                }
                Job::Load { at, what } => (*at, what),
            };
            let Some(outcome) = self.unless_changed(&job, fetch(&net, what)).await else {
                continue;
            };
            match outcome {
                Ok(loaded) => {
                    failures = 0;
                    self.keep(at, loaded);
                }
                Err(Problem::Lost) if self.has_address() => {}
                Err(problem) => {
                    failures += 1;
                    if let Some(why) = self.reason_to_ask(&problem, failures) {
                        failures = 0;
                        self.state().line = Line::NeedsStream;
                        (self.0.report)(why);
                    } else {
                        self.state().line = Line::Stalled;
                        let wait = Duration::from_secs(1 << (failures - 1).min(5));
                        let pause = tokio::time::sleep(wait.min(LONGEST_WAIT));
                        self.unless_changed(&job, pause).await;
                    }
                }
            }
        }
    }

    async fn unless_changed<T>(&self, job: &Job, work: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                done = &mut work => return Some(done),
                () = self.0.changed.notified() => {
                    if self.next_job() != *job {
                        return None;
                    }
                }
            }
        }
    }

    fn next_job(&self) -> Job {
        let state = self.state();
        if state.closed {
            return Job::End;
        }
        if state.line == Line::NeedsStream {
            return Job::Wait;
        }
        if let Plan::Playlist(url) = &state.plan {
            return Job::Load {
                at: 0,
                what: Load::Playlist(url.clone()),
            };
        }
        let end = self.lead_end(&state);
        let awaited = state.awaited.iter().copied();
        let ahead = state.reader_at..end;
        let missing = awaited
            .chain(ahead)
            .find(|at| state.parts.get(*at).is_some_and(Option::is_none));
        let load = missing.and_then(|at| {
            let what = match &state.plan {
                Plan::File { url, ranges, kept } => {
                    let range = ranges.get(at)?.clone();
                    let is_kept = |file: &&SongFile| url.is_none() || file.has(slot_of(&range));
                    match (kept.as_ref().filter(is_kept), url) {
                        (Some(file), _) => Load::Kept(file.clone(), range),
                        (None, Some(url)) => Load::Range(url.clone(), range),
                        (None, None) => return None,
                    }
                }
                Plan::Segments(segments) => Load::Segment(segments.get(at)?.url.clone()),
                Plan::Playlist(_) => return None,
            };
            Some(Job::Load { at, what })
        });
        load.unwrap_or(Job::Wait)
    }

    fn lead_end(&self, state: &State) -> usize {
        let count = state.parts.len();
        let seconds = self.0.duration.as_secs_f64().max(1.0);
        let lead = LEAD.as_secs_f64() / seconds * count as f64;
        (state.reader_at + 1 + lead.ceil() as usize).min(count)
    }

    fn keep(&self, at: usize, loaded: Loaded) {
        let mut state = self.state();
        state.line = Line::Good;
        match loaded {
            Loaded::Part(bytes) => {
                if let Some(part) = state.parts.get_mut(at) {
                    *part = Some(bytes);
                }
                self.keep_slot(&state, at);
                state.forget_heard_parts();
            }
            Loaded::Playlist(segments) => {
                state.parts.resize(segments.len(), None);
                state.plan = Plan::Segments(segments);
            }
        }
        drop(state);
        self.0.arrived.notify_all();
    }

    fn keep_slot(&self, state: &State, at: usize) {
        let Plan::File {
            kept: Some(file),
            ranges,
            ..
        } = &state.plan
        else {
            return;
        };
        let slot = slot_of(&ranges[at]);
        let of_slot = ranges.iter().zip(&state.parts);
        let of_slot = of_slot.filter(|(range, _)| slot_of(range) == slot);
        let parts: Option<Vec<_>> = of_slot.map(|(_, part)| part.clone()).collect();
        let Some(parts) = parts.filter(|_| !file.has(slot)) else {
            return;
        };
        let (pieces, file) = (self.clone(), file.clone());
        tokio::task::spawn_blocking(move || {
            if let Err(error) = file.write(slot, &parts) {
                tracing::warn!(%error, "a song is played but not kept");
                if let Plan::File { kept, .. } = &mut pieces.state().plan {
                    *kept = None;
                }
            }
        });
    }

    fn has_address(&self) -> bool {
        matches!(self.state().plan, Plan::File { url: Some(_), .. })
    }

    fn reason_to_ask(&self, problem: &Problem, failures: u32) -> Option<Why> {
        let is_line_problem = matches!(
            problem,
            Problem::Net(NetError::Offline | NetError::TimedOut | NetError::Failed(_))
        );
        let is_server_problem = matches!(problem, Problem::Net(NetError::Status(500..)) if failures <= SERVER_ERRORS_ACCEPTED);
        if is_line_problem || is_server_problem {
            return None;
        }
        let has_expired = lock(&self.0.expires_at).is_some_and(|at| at <= Instant::now());
        let has_parts = self.state().parts.iter().any(Option::is_some);
        Some(match problem {
            Problem::Lost => Why::Damaged,
            _ if has_expired => Why::Expired,
            Problem::Short => Why::Cut,
            Problem::Net(NetError::Status(_)) if has_parts => Why::Cut,
            _ => Why::Refused,
        })
    }
}

impl State {
    fn forget_heard_parts(&mut self) {
        let mut kept: usize = self.parts.iter().flatten().map(Bytes::len).sum();
        for part in self.parts.iter_mut().take(self.reader_at).skip(1) {
            if kept <= KEPT_IN_MEMORY {
                return;
            }
            kept -= part.take().map_or(0, |bytes| bytes.len());
        }
    }
}

enum Problem {
    Net(NetError),
    Short,
    NoSound,
    Lost,
}

impl From<NetError> for Problem {
    fn from(error: NetError) -> Self {
        Self::Net(error)
    }
}

async fn fetch(net: &Net, what: &Load) -> Result<Loaded, Problem> {
    match what {
        Load::Kept(file, range) => {
            let (file, slot) = (file.clone(), slot_of(range));
            let read = tokio::task::spawn_blocking(move || file.read(slot)).await;
            let bytes = read.unwrap_or(Err(Lost)).map_err(|Lost| Problem::Lost)?;
            let start = (range.start % PIECE) as usize;
            let end = start + (range.end - range.start) as usize;
            Ok(Loaded::Part(bytes.slice(start..end)))
        }
        Load::Range(url, range) => {
            let bytes = piece(net, url.expose(), range.clone()).await?;
            if bytes.len() as u64 != range.end - range.start {
                return Err(Problem::Short);
            }
            Ok(Loaded::Part(bytes))
        }
        Load::Segment(url) => Ok(Loaded::Part(hls::get(net, url).await?)),
        Load::Playlist(url) => {
            let segments = hls::segments(net, url).await?;
            segments.map(Loaded::Playlist).ok_or(Problem::NoSound)
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::{fs, io, sync::mpsc, thread};

    use serenade_testkit::{SoundServer, Trouble, song};

    use super::*;

    const LENGTH: usize = 3 * PIECE as usize + 1_000;

    fn sound() -> Vec<u8> {
        (0..LENGTH).map(|at| (at * 31 / 7) as u8).collect()
    }

    fn load(server: &SoundServer, stream: &Stream) -> (Pieces, mpsc::Receiver<Why>) {
        let (send, reports) = mpsc::channel();
        let net = Net::with_stand_in(server.address()).unwrap();
        let report: Report = Arc::new(move |why| send.send(why).unwrap());
        let songs = server.songs().clone();
        let pieces = Pieces::load(net, songs, server.runtime(), stream, report);
        (pieces, reports)
    }

    fn read_from(pieces: &Pieces, byte: u64) -> io::Result<Vec<u8>> {
        let (mut reader, _) = pieces.reader(Duration::ZERO, &Stop::default()).unwrap();
        reader.seek(io::SeekFrom::Start(byte))?;
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    #[test]
    fn a_file_arrives_whole_and_in_order() {
        let server = SoundServer::start();
        let (pieces, _reports) = load(&server, &server.file("x", sound()));
        assert!(read_from(&pieces, 0).unwrap() == sound());
        assert!(pieces.is_complete());
        assert_eq!(pieces.end_of_file(&Stop::default()).len() as u64, TAIL);
        let asked = server.asked();
        assert_eq!(
            asked,
            [
                "x 0-262143",
                "x 262144-1048575",
                "x 1048576-2097151",
                "x 2097152-3145727",
                "x 3145728-3146727"
            ]
        );
    }

    #[test]
    fn a_jump_loads_that_place_first() {
        let server = SoundServer::start();
        let stream = server.file("x", sound());
        server.trouble("x", Trouble::Slow(Duration::from_millis(80)));
        let (pieces, _reports) = load(&server, &stream);
        let start = 2 * PIECE + 5;
        assert!(read_from(&pieces, start).unwrap() == sound()[start as usize..]);
        let asked = server.asked();
        let jump = asked.iter().position(|piece| piece == "x 2097152-3145727");
        assert!(jump.unwrap() <= 1, "{asked:?}");
    }

    fn wait_until(is_so: impl Fn() -> bool) {
        for _ in 0..1_000 {
            if is_so() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("it did not happen in time");
    }

    fn kept(server: &SoundServer, stream: &Stream) -> (Stream, SongFile) {
        let id = server.songs().keep(&song("gAjR4_CbPpQ"), stream);
        let mut stream = stream.clone();
        stream.keep_in = id.unwrap();
        let file = server.songs().file(stream.keep_in.unwrap()).unwrap();
        (stream, file)
    }

    #[test]
    fn a_kept_song_needs_no_server_the_next_time() {
        let server = SoundServer::start();
        let (stream, file) = kept(&server, &server.file("x", sound()));
        let (pieces, _reports) = load(&server, &stream);
        assert!(read_from(&pieces, 0).unwrap() == sound());
        wait_until(|| file.is_complete());
        let asked = server.asked().len();
        for stream in [&stream, &file.stream()] {
            let (pieces, _reports) = load(&server, stream);
            assert!(read_from(&pieces, 0).unwrap() == sound());
            assert!(pieces.is_complete());
        }
        assert_eq!(server.asked().len(), asked);
    }

    #[test]
    fn a_damaged_part_is_asked_for_once_and_repaired() {
        let server = SoundServer::start();
        let (stream, file) = kept(&server, &server.file("x", sound()));
        let (pieces, _reports) = load(&server, &stream);
        assert!(read_from(&pieces, 0).unwrap() == sound());
        wait_until(|| file.is_complete());
        let damage = || {
            let mut bytes = fs::read(file.path()).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            fs::write(file.path(), bytes).unwrap();
        };

        damage();
        let before = server.asked().len();
        let (pieces, reports) = load(&server, &stream);
        assert!(read_from(&pieces, 0).unwrap() == sound());
        assert!(reports.try_recv().is_err());
        assert_eq!(server.asked().len(), before + 1);
        wait_until(|| file.is_complete());

        damage();
        let (pieces, reports) = load(&server, &file.stream());
        let reader = pieces.clone();
        let read = thread::spawn(move || read_from(&reader, 0));
        assert_eq!(reports.recv().unwrap(), Why::Damaged);
        assert!(pieces.accepts(&stream));
        pieces.use_address_of(&stream);
        assert!(read.join().unwrap().unwrap() == sound());
        wait_until(|| file.is_complete());
        assert_eq!(server.asked().len(), before + 2);
    }

    #[test]
    fn a_song_plays_on_when_it_cannot_be_kept() {
        let server = SoundServer::start();
        let (stream, file) = kept(&server, &server.file("x", sound()));
        fs::remove_file(file.path()).unwrap();
        fs::create_dir(file.path()).unwrap();
        let (pieces, _reports) = load(&server, &stream);
        assert!(read_from(&pieces, 0).unwrap() == sound());
        assert!(!file.is_complete());
    }

    #[test]
    fn a_long_song_is_not_loaded_at_once() {
        let server = SoundServer::start();
        let mut stream = server.file("x", sound());
        stream.duration = Duration::from_hours(1);
        let (pieces, _reports) = load(&server, &stream);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(server.asked().len(), 2);
        assert!(!pieces.is_complete());
    }

    #[test]
    fn a_cut_song_goes_on_with_a_new_address() {
        let server = SoundServer::start();
        let stream = server.file("x", sound());
        server.trouble("x", Trouble::StatusFrom(PIECE, 403));
        let (pieces, reports) = load(&server, &stream);
        let reader = pieces.clone();
        let read = thread::spawn(move || read_from(&reader, 0));
        assert_eq!(reports.recv().unwrap(), Why::Cut);
        server.no_trouble("x");
        assert!(pieces.accepts(&stream));
        pieces.use_address_of(&stream);
        assert!(read.join().unwrap().unwrap() == sound());
    }

    #[test]
    fn every_refusal_gets_its_reason() {
        let server = SoundServer::start();
        let mut stream = server.file("x", sound());
        server.trouble("x", Trouble::Status(403));
        assert_eq!(load(&server, &stream).1.recv().unwrap(), Why::Refused);
        stream.expires_at = Some(Instant::now());
        assert_eq!(load(&server, &stream).1.recv().unwrap(), Why::Expired);
        stream.expires_at = None;
        server.trouble("x", Trouble::HalfOfThePiece);
        assert_eq!(load(&server, &stream).1.recv().unwrap(), Why::Cut);
        let empty = server.segments(&[]);
        assert_eq!(load(&server, &empty).1.recv().unwrap(), Why::Refused);
    }

    #[test]
    fn a_server_error_passes_by_itself() {
        let server = SoundServer::start();
        let stream = server.file("x", sound());
        server.trouble("x", Trouble::Status(503));
        let (pieces, reports) = load(&server, &stream);
        while !pieces.is_stalled() {
            thread::sleep(Duration::from_millis(5));
        }
        server.no_trouble("x");
        assert!(read_from(&pieces, 0).unwrap() == sound());
        assert!(!pieces.is_stalled() && reports.try_recv().is_err());
    }

    #[test]
    fn waiting_readers_can_be_freed() {
        let server = SoundServer::start();
        let stream = server.file("x", sound());
        server.trouble("x", Trouble::Slow(Duration::from_mins(1)));
        let (pieces, _reports) = load(&server, &stream);
        let ways: [fn(&Pieces, &Stop); 2] = [
            |pieces, stop| pieces.stop(stop),
            |pieces, _| pieces.end_at_gap(),
        ];
        let reasons = ways.map(|free| {
            let (stop, waiting) = (Stop::default(), pieces.clone());
            let reader = stop.clone();
            let read = thread::spawn(move || waiting.part(0, &reader));
            thread::sleep(Duration::from_millis(30));
            free(&pieces, &stop);
            read.join().unwrap()
        });
        assert_eq!(reasons, [Err(NoData::Stopped), Err(NoData::EndsHere)]);
        pieces.close();
        let after = pieces.part(0, &Stop::default());
        assert_eq!(after, Err(NoData::Stopped));
    }

    #[test]
    fn a_song_is_asked_for_in_aligned_pieces() {
        let end = 2 * PIECE + 10;
        assert_eq!(
            ranges(end, true),
            [
                0..FIRST_REQUEST,
                FIRST_REQUEST..PIECE,
                PIECE..2 * PIECE,
                2 * PIECE..end
            ]
        );
        assert_eq!(
            ranges(end, false),
            [0..PIECE, PIECE..2 * PIECE, 2 * PIECE..end]
        );
        assert_eq!(ranges(100, true), [Range { start: 0, end: 100 }]);
        assert_eq!(ranges(FIRST_REQUEST, true).len(), 1);
        assert_eq!(ranges(0, true), []);
    }

    #[test]
    fn a_long_mix_does_not_fill_the_memory() {
        let part = Bytes::from(vec![0; PIECE as usize]);
        let mut state = State {
            plan: Plan::Segments(Vec::new()),
            parts: vec![Some(part); 100],
            reader_at: 90,
            awaited: Vec::new(),
            line: Line::Good,
            ends_at_gap: false,
            closed: false,
        };
        state.forget_heard_parts();
        let kept = state.parts.iter().flatten().count();
        assert_eq!(kept, KEPT_IN_MEMORY / PIECE as usize);
        assert!(state.parts[0].is_some() && state.parts[90..].iter().all(Option::is_some));
    }
}
