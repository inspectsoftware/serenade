mod drawn;

use std::{
    env,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use bytes::Bytes;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, KeyBinding, Modifiers, PlatformInput, ScrollDelta,
    ScrollEvent, ScrollSource, TouchPhase, Window, actions, point, px,
};
use serde_json::json;
use serenade_audio::PlayState;
use serenade_core::{
    PageId, PlaylistId, VideoId,
    account::{Marks, Tier},
    catalogue::{
        Collection, CollectionKind, Continuation, Cover, Found, Header, Item, Page, PageLink,
        Shelf, Song, SongKind, Suggestions, UpNext,
    },
    lyrics::{Lyrics, LyricsSource, LyricsText, Shift, Sung, TimedLine, TimedWord},
    provider::{Advice, Failed, ResolveError, Resolved, SimilarTo, StreamProvider, Want},
    rules::Rules,
    stream::{WayId, Why},
};
use serenade_innertube::{Resolver, request::catalogue::SearchFilter};
use serenade_player::Reporter;
use serenade_services::{DiscordLine, LyricsMatch, Scrobbler, SongLyrics};
use serenade_store::Folders;
use serenade_win::{ContrastColours, WindowId};
use url::Url;

use crate::{
    catalogue::{Answer, Catalogue},
    desk::Desk,
    household, main_window,
    router::{self, Shown},
    songbook::{OnlineSongbook, Songbook},
    texts,
    theme::WindowsLook,
};

const DATA_VARIABLE: &str = "SERENADE_DATA";
const DRAWN_COVERS_VARIABLE: &str = "SERENADE_DRAWN_COVERS";
const LONG_TEXTS_VARIABLE: &str = "SERENADE_LONG_TEXTS";
const SAMPLE_PLAYLISTS_VARIABLE: &str = "SERENADE_SAMPLE_PLAYLISTS";
const TEST_LYRICS_VARIABLE: &str = "SERENADE_TEST_LYRICS";
const DISCORD_VARIABLE: &str = "SERENADE_DISCORD";
const CRASH_VARIABLE: &str = "SERENADE_CRASH";
const NO_MEDIA_KEYS_VARIABLE: &str = "SERENADE_NO_MEDIA_KEYS";
const TRAY_VARIABLE: &str = "SERENADE_IN_TRAY";
const IN_TRAY: Duration = Duration::from_secs(20);
const BEFORE_CRASH: Duration = Duration::from_secs(3);
const OFFICIAL_ONLY_VARIABLE: &str = "SERENADE_OFFICIAL_ONLY";
/// `contrast` for the black high contrast theme of Windows, and a text size in percent.
const LOOK_VARIABLE: &str = "SERENADE_LOOK";
const TEST_LINES: u32 = 100;
const WORD_MS: u32 = 300;
const WORDS: [&str; 8] = [
    "One ", "word ", "after ", "another ", "for ", "every ", "line ", "here",
];
const SAMPLE_PLAYLISTS: [&str; 10] = [
    "Late night drive",
    "Rainy Sunday",
    "Songs from the car",
    "Focus",
    "Old favourites",
    "Party",
    "Acoustic",
    "To sort out",
    "Summer",
    "Sleep",
];
const LONG_LIST: &str = "VLPLserenade-long-test-list";
const SONGS_IN_LONG_LIST: usize = 5_000;
const FRAMES_IN_ROLL: usize = 600;
const PIXELS_IN_FRAME: f32 = 90.0;

static USES_ONLY_OFFICIAL: AtomicBool = AtomicBool::new(false);
static PLAYER_CRASHES: AtomicU32 = AtomicU32::new(0);

actions!(
    workbench,
    [
        OpenLongList,
        RollPage,
        TellFrames,
        ToggleDirectWays,
        ShowBehind,
        IntoTray
    ]
);

pub struct Stage(pub Arc<dyn Catalogue>);

pub struct Prompter(pub OnlineSongbook);

pub struct Understudy(pub Resolver);

pub struct Fuse(pub Scrobbler);

pub fn folders() -> Option<Folders> {
    let folder = env::var_os(DATA_VARIABLE)?;
    Some(Folders::under(Path::new(&folder)))
}

/// The number of an app, and after an `@` the pipe of a stand-in for Discord.
pub fn discord() -> Option<DiscordLine> {
    let chosen = env::var(DISCORD_VARIABLE).ok()?;
    let (application, pipe) = chosen
        .split_once('@')
        .map_or((chosen.as_str(), None), |(number, pipe)| {
            (number, Some(pipe))
        });
    let mut line = DiscordLine::to(application);
    if let Some(pipe) = pipe {
        line.pipe = pipe.to_owned();
    }
    Some(line)
}

/// A test that runs for hours must not take the media keys from the person at the PC.
pub fn leaves_media_keys_alone() -> bool {
    env::var_os(NO_MEDIA_KEYS_VARIABLE).is_some()
}

pub fn pretended(mut look: WindowsLook) -> WindowsLook {
    for word in env::var(LOOK_VARIABLE).unwrap_or_default().split(' ') {
        if word == "contrast" {
            look.contrast = Some(ContrastColours {
                ground: [0, 0, 0],
                text: [255, 255, 255],
                accent: [26, 235, 255],
                on_accent: [0, 0, 0],
            });
        } else if let Ok(percent) = word.parse::<f32>() {
            look.text_scale = percent / 100.0;
        }
    }
    look
}

pub fn start(cx: &mut App) {
    if env::var_os(LONG_TEXTS_VARIABLE).is_some() {
        texts::use_long_test_language();
    }
    if env::var_os(SAMPLE_PLAYLISTS_VARIABLE).is_some() {
        household::with(cx, |household, _| {
            household.borrow_playlists(sample_playlists())
        });
    }
    cx.bind_keys([
        KeyBinding::new("ctrl-alt-f5", OpenLongList, None),
        KeyBinding::new("ctrl-alt-f6", RollPage, None),
        KeyBinding::new("ctrl-alt-f7", TellFrames, None),
        KeyBinding::new("ctrl-alt-f8", ToggleDirectWays, None),
        KeyBinding::new("ctrl-alt-f9", ShowBehind, None),
        KeyBinding::new("ctrl-alt-f10", IntoTray, None),
    ]);
    cx.on_action(|_: &OpenLongList, cx| {
        let link = PageLink {
            id: PageId::fixed(LONG_LIST),
            params: None,
        };
        router::open(link, cx);
    });
    cx.on_action(|_: &RollPage, cx| {
        in_window(cx, |window, _| roll(window, FRAMES_IN_ROLL));
    });
    cx.on_action(|_: &IntoTray, cx| {
        in_window(cx, |window, cx| {
            main_window::hide(window, cx);
            let time = env::var(TRAY_VARIABLE)
                .ok()
                .and_then(|time| time.parse().ok());
            let time = time.map_or(IN_TRAY, Duration::from_secs);
            cx.spawn(async move |cx| {
                cx.background_executor().timer(time).await;
                println!("{}", json!({ "event": "back" }));
                cx.update(main_window::bring).await;
                cx.update(show_behind);
            })
            .detach();
        });
    });
    cx.on_action(|_: &ShowBehind, cx| show_behind(cx));
    cx.on_action(|_: &TellFrames, cx| in_window(cx, |window, _| tell_frames(window)));
    USES_ONLY_OFFICIAL.store(env::var_os(OFFICIAL_ONLY_VARIABLE).is_some(), Relaxed);
    cx.on_action(|_: &ToggleDirectWays, _| {
        let was_on = USES_ONLY_OFFICIAL.fetch_not(Relaxed);
        println!("{}", json!({ "event": "direct_ways", "are_on": was_on }));
    });
    let playing = Desk::of(cx).playing.clone();
    let mut heard = None;
    cx.observe(&playing, move |playing, cx| {
        let playing = playing.read(cx);
        let has_sound = playing.now().state == PlayState::Playing;
        let hears = playing.queue().current().map(|entry| entry.id);
        let hears = hears.filter(|_| has_sound);
        if hears != heard && hears.is_some() {
            println!("{}", json!({ "event": "sound" }));
        }
        heard = hears;
    })
    .detach();
    if env::var_os(TEST_LYRICS_VARIABLE).is_some() {
        tell_lines(cx);
    }
    if let Ok(what) = env::var(CRASH_VARIABLE) {
        crash_soon(what, cx);
    }
}

fn show_behind(cx: &mut App) {
    in_window(cx, |window, cx| {
        if let Some(window) = WindowId::of(window) {
            cx.spawn(async move |_| window.show_behind()).detach();
        }
    });
}

fn crash_soon(what: String, cx: &App) {
    match what.as_str() {
        "player" => PLAYER_CRASHES.store(1, Relaxed),
        "player-twice" => PLAYER_CRASHES.store(2, Relaxed),
        _ => {}
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(BEFORE_CRASH).await;
        match what.as_str() {
            "main" => panic!("as planned"),
            "native" => drop(fill_the_stack(0)),
            "engine" | "task" => {
                let thread = thread::Builder::new().name(format!("serenade-{what}"));
                let _ = thread.spawn(|| panic!("as planned"));
            }
            "drawing" => cx.background_spawn(async { panic!("as planned") }).await,
            _ => {}
        }
    })
    .detach();
}

fn fill_the_stack(depth: u64) -> u64 {
    let room = std::hint::black_box([depth; 1024]);
    if depth == u64::MAX {
        return 0;
    }
    fill_the_stack(depth + 1) + room[1]
}

impl Fuse {
    fn burn(&self) {
        let left = PLAYER_CRASHES.try_update(Relaxed, Relaxed, |left| left.checked_sub(1));
        assert!(left.is_err(), "as planned");
    }
}

impl Reporter for Fuse {
    fn starts(&self, song: &Song, length: Option<Duration>) {
        self.burn();
        self.0.starts(song, length);
    }

    fn counts(&self, song: &Song, length: Option<Duration>, since: Instant) {
        self.0.counts(song, length, since);
    }
}

fn tell_lines(cx: &mut App) {
    let (playing, singing) = (Desk::of(cx).playing.clone(), Desk::of(cx).singing.clone());
    let position = playing.read(cx).position.clone();
    cx.observe(&position, |position, cx| {
        let at = position.read(cx).at.as_millis();
        println!("{}", json!({ "event": "position", "at_ms": at }));
    })
    .detach();
    let lyrics = test_lyrics();
    let mut told = Sung::default();
    cx.observe(&singing, move |singing, cx| {
        let sung = singing.read(cx).sung();
        if sung == told {
            return;
        }
        told = sung;
        let LyricsText::Timed(lines) = &lyrics.text else {
            return;
        };
        let words = sung
            .line
            .and_then(|line| lines.get(line))
            .map(|line| &line.words);
        let word = words.and_then(|words| {
            let mut words = words.iter();
            words.find(|word| word.end_in_text == sung.until_in_text)
        });
        if let Some(start) = word.map(|word| word.start_ms) {
            in_window(cx, move |window, _| {
                window.on_next_frame(move |_, _| {
                    println!("{}", json!({ "event": "word", "start_ms": start }));
                });
            });
        }
    })
    .detach();
}

fn test_lyrics() -> Lyrics {
    let lines = (0..TEST_LINES).map(|line| {
        let start_ms = line * WORDS.len() as u32 * WORD_MS;
        let mut text = String::new();
        let words = WORDS.iter().zip(0..).map(|(word, number)| {
            text.push_str(word);
            TimedWord {
                start_ms: start_ms + number * WORD_MS,
                end_in_text: text.len(),
            }
        });
        let words = words.collect();
        TimedLine {
            start_ms,
            text,
            words,
        }
    });
    Lyrics {
        source: LyricsSource::YouTube,
        credit: None,
        text: LyricsText::Timed(lines.collect()),
    }
}

impl StreamProvider for Understudy {
    async fn resolve(&self, song: &Song, want: &Want, skip: &[WayId]) -> Result<Resolved, Failed> {
        if !USES_ONLY_OFFICIAL.load(Relaxed) {
            return self.0.resolve(song, want, skip).await;
        }
        let rules = Rules::built_in();
        let listeners = [None, Some(Tier::Free), Some(Tier::Premium)];
        let mut direct = listeners.map(|tier| rules.order_for(tier)).concat();
        direct.retain(|way| *way != WayId::Official);
        let skip = [skip, &direct, &[WayId::Store]].concat();
        let mut resolved = self.0.resolve(song, want, &skip).await?;
        let refused = direct.into_iter().map(|way| (way, ResolveError::Refused));
        resolved.tried = refused.collect();
        Ok(resolved)
    }

    async fn similar(&self, to: &SimilarTo) -> Result<UpNext, ResolveError> {
        self.0.similar(to).await
    }

    async fn album_version(&self, video: &Song) -> Result<Option<Song>, ResolveError> {
        self.0.album_version(video).await
    }

    fn report(&self, song: &VideoId, way: &WayId, why: Why) -> Advice {
        self.0.report(song, way, why)
    }

    fn pause_before_next(&self) -> Duration {
        self.0.pause_before_next()
    }

    fn use_rules(&self, rules: Rules) {
        self.0.use_rules(rules);
    }
}

impl Songbook for Prompter {
    fn find(
        &self,
        song: &Song,
        length: Option<Duration>,
        may_ask_lrclib: bool,
    ) -> Answer<SongLyrics> {
        if env::var_os(TEST_LYRICS_VARIABLE).is_none() {
            return self.0.find(song, length, may_ask_lrclib);
        }
        let lyrics = SongLyrics {
            lyrics: Some(test_lyrics()),
            ..SongLyrics::default()
        };
        Box::pin(async { Ok(lyrics) })
    }

    fn search(&self, text: &str) -> Answer<Vec<LyricsMatch>> {
        self.0.search(text)
    }

    fn choose(&self, song: &VideoId, lyrics: &Lyrics) {
        self.0.choose(song, lyrics);
    }

    fn shift(&self, song: &VideoId, shift: Shift) {
        self.0.shift(song, shift);
    }

    fn start_over(&self, song: &VideoId) {
        self.0.start_over(song);
    }
}

pub fn tell_when_ready(window: &Window) {
    window.on_next_frame(|window, cx| {
        let desk = Desk::of(cx);
        let is_ready = match desk.router.read(cx).shown() {
            _ if !desk.preferences.read(cx).settings().is_set_up => true,
            Some(Shown::Page(page)) => page.read(cx).is_ready(),
            _ => false,
        };
        if is_ready {
            println!("{}", json!({ "event": "ready" }));
        } else {
            window.refresh();
            tell_when_ready(window);
        }
    });
}

fn in_window(cx: &mut App, act: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.defer(|cx| {
        let window: Option<AnyWindowHandle> = cx.windows().first().copied();
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, cx| act(window, cx));
        }
    });
}

fn roll(window: &Window, frames_left: usize) {
    if frames_left == 0 {
        println!("{}", json!({ "event": "rolled" }));
        return;
    }
    window.on_next_frame(move |window, cx| {
        let size = window.viewport_size();
        let step = PlatformInput::Scroll(ScrollEvent {
            position: point(size.width * 0.5, size.height * 0.5),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-PIXELS_IN_FRAME))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::default(),
        });
        window.dispatch_event(step, cx);
        roll(window, frames_left - 1);
    });
}

fn tell_frames(window: &Window) {
    let frames = window.frame_duration_snapshot();
    let told = [
        ("draw", &frames.draw_duration_histogram),
        ("change_to_screen", &frames.dirty_to_present_histogram),
        ("between_frames", &frames.present_interval_histogram),
    ]
    .map(|(name, times)| {
        let at = |share| times.value_at_quantile(share) as f64 / 1e6;
        let values = json!({
            "frames": times.len(),
            "median_ms": at(0.5),
            "p95_ms": at(0.95),
            "most_ms": at(1.0),
        });
        (name.to_owned(), values)
    });
    let told: serde_json::Map<_, _> = told.into_iter().collect();
    println!("{}", json!({ "event": "frames", "times": told }));
}

fn sample_playlists() -> Vec<Collection> {
    let playlist = |(number, name): (usize, &str)| {
        let cover = format!("https://lh3.googleusercontent.com/sample-{number}");
        Collection {
            kind: CollectionKind::Playlist,
            link: PageLink {
                id: PageId::fixed(LONG_LIST),
                params: None,
            },
            title: name.to_owned(),
            note: Some(format!("{} songs", 12 + 17 * number)),
            cover: Url::parse(&cover).ok().map(Cover::new),
            explicit: false,
            plays: None,
            tie: None,
        }
    };
    SAMPLE_PLAYLISTS
        .into_iter()
        .enumerate()
        .map(playlist)
        .collect()
}

fn long_list() -> Page {
    let songs = (0..SONGS_IN_LONG_LIST).map(|number| {
        Item::Song(Song {
            id: VideoId::parse(&format!("long-{number:06}")).expect("a valid test id"),
            title: format!("Song number {number}"),
            artists: Vec::new(),
            album: None,
            duration: Some(Duration::from_secs(90 + number as u64 % 300)),
            cover: None,
            kind: SongKind::Song,
            explicit: number % 7 == 0,
            playable: number % 50 != 49,
            note: None,
            counterpart: None,
            marks: Marks::default(),
        })
    });
    Page {
        header: Some(Header {
            title: "Five thousand songs".to_owned(),
            by: Vec::new(),
            notes: Vec::new(),
            description: None,
            cover: None,
            explicit: false,
            plays: None,
            radio: None,
            tie: None,
        }),
        chips: Vec::new(),
        countries: Vec::new(),
        shelves: vec![Shelf {
            title: None,
            more: None,
            items: songs.collect(),
            next: None,
        }],
        next: None,
        skipped: Vec::new(),
    }
}

impl Catalogue for Stage {
    fn page(&self, link: &PageLink) -> Answer<Page> {
        if link.id.as_str() == LONG_LIST {
            return Box::pin(async { Ok(long_list()) });
        }
        self.0.page(link)
    }

    fn charts(&self, country: &str) -> Answer<Page> {
        self.0.charts(country)
    }

    fn more_of_page(&self, next: &Continuation) -> Answer<Page> {
        self.0.more_of_page(next)
    }

    fn search(&self, text: &str, filter: Option<SearchFilter>) -> Answer<Found> {
        self.0.search(text, filter)
    }

    fn more_of_search(&self, next: &Continuation) -> Answer<Found> {
        self.0.more_of_search(next)
    }

    fn more_from_youtube(&self, next: &Continuation) -> Answer<Found> {
        self.0.more_from_youtube(next)
    }

    fn is_music(&self, video: &VideoId) -> Answer<bool> {
        self.0.is_music(video)
    }

    fn suggestions(&self, text: &str) -> Answer<Suggestions> {
        self.0.suggestions(text)
    }

    fn songs(&self, song: Option<&VideoId>, list: &PlaylistId) -> Answer<UpNext> {
        self.0.songs(song, list)
    }

    fn more_songs(&self, next: &Continuation) -> Answer<UpNext> {
        self.0.more_songs(next)
    }

    fn channel(&self, address: &Url) -> Answer<PageLink> {
        self.0.channel(address)
    }

    fn cover(&self, cover: &Cover, pixels: u32) -> Answer<Bytes> {
        if env::var_os(DRAWN_COVERS_VARIABLE).is_some() {
            let address = cover.sized(1).to_string();
            return Box::pin(async move { Ok(drawn::cover(&address, pixels)) });
        }
        self.0.cover(cover, pixels)
    }
}
