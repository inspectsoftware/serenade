mod accounts;
mod adding;
mod artist;
mod clerk;
mod connections;
mod crash;
mod downloads;
mod keyboard;
mod panels;
mod scaling;
mod searching;
mod sound;
mod switchboard;
mod system;
mod tweaks;
mod updates;
mod watching;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicBool, atomic::AtomicUsize, atomic::Ordering::Relaxed},
    time::Duration,
};

use bytes::Bytes;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Role, TestAppContext, Window, WindowBounds,
    WindowOptions, point, px, size,
    test::{ElementSnapshot, TestAppContextExt, TestEventExt, TestQueryExt, TestWindowExt},
};
use serenade_audio::PlayState;
use serenade_core::{
    PageId, PlaylistId, VideoId, Volume,
    catalogue::{
        Continuation, Cover, Found, Item, Named, Page, PageLink, Song, SongKind, Suggestions,
        UpNext,
    },
    cuts::Cuts,
    effects::Tune,
    lyrics::{Lyrics, LyricsSource, LyricsText, Shift, TimedLine},
    provider::{Reason, ResolveError, Tried},
    queue::{AddedBy, Batch, EntryId, Queue},
    settings::{ColourChoice, InterfaceSize, Settings, ThemeChoice},
    stream::WayId,
};
use serenade_innertube::{
    SolverState, parse,
    request::catalogue::{EXPLORE, HOME, MOODS, NEW_RELEASES, OWN_PLAYLISTS, SearchFilter},
};
use serenade_player::{Command, Message, Now, Order, Position, SavingView, View};
use serenade_services::{LyricsMatch, SongLyrics};
use serenade_store::SettingsFile;
use serenade_testkit::{fixture, song};
use tempfile::TempDir;
use tokio::sync::{
    mpsc::{UnboundedSender, unbounded_channel},
    oneshot, watch,
};
use url::Url;

use self::{clerk::Clerk, switchboard::Switchboard, updates::Post};
use crate::{
    arrangement::{Arrangement, Mini},
    catalogue::{Answer, Catalogue, Trouble},
    desk::{Backstage, Desk, Shown},
    downloads::SaverLine,
    frame::TITLE_BAR,
    keys, main_window,
    notices::Notice,
    playing::Remote,
    registry::Reception,
    router::{self, Part, Route},
    songbook::Songbook,
    texts,
    theme::{Hues, Look, WindowsLook, Wishes},
    views::{mini, shell::Shell},
};

const ARTIST: &str = "UCRr1xG_2WIDs18a6cIiCxeA";
const ALBUM: &str = "MPREb_K8qWMWVqXGi";
const LONG_PLAYLIST: &str = "VLPL0long0list";
const SONGS_IN_RECORDING: usize = 4;
const PATIENCE: Duration = Duration::from_secs(5);
const HALF_A_SECOND: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Recorded {
    has_changed: AtomicBool,
    is_offline: AtomicBool,
    asked_for_more: Mutex<usize>,
    pages: Mutex<HashMap<String, Page>>,
    asked_pages: Mutex<Vec<String>>,
    is_youtube_down: AtomicBool,
    youtube: Mutex<Vec<Song>>,
    youtube_waits_for: Mutex<Option<oneshot::Receiver<()>>>,
    asked_youtube_for_more: AtomicUsize,
    is_music: Mutex<Option<bool>>,
    music_waits_for: Mutex<Option<oneshot::Receiver<()>>>,
}

impl Recorded {
    fn videos_of_youtube(&self) -> Answer<Found> {
        if self.is_youtube_down.load(Relaxed) {
            return Box::pin(async { Err(Trouble::Offline) });
        }
        let videos = self.youtube.lock().unwrap().clone();
        let waits_for = self.youtube_waits_for.lock().unwrap().take();
        let answer = self.answer(|| {
            let mut found = parse::youtube_search(&fixture("search_youtube")).unwrap();
            found.shelves[0].items = videos.into_iter().map(Item::Song).collect();
            found
        });
        Box::pin(async move {
            if let Some(waits_for) = waits_for {
                let _ = waits_for.await;
            }
            answer.await
        })
    }

    fn answer<T: Send + 'static>(&self, read: impl FnOnce() -> T + Send + 'static) -> Answer<T> {
        let has_changed = self.has_changed.load(Relaxed);
        let is_offline = self.is_offline.load(Relaxed);
        Box::pin(async move {
            if is_offline {
                Err(Trouble::Offline)
            } else if has_changed {
                Err(Trouble::Changed("the page has no known content".to_owned()))
            } else {
                Ok(read())
            }
        })
    }
}

fn recorded_page(name: &'static str, link: Option<PageLink>) -> Page {
    parse::page(&fixture(name), link.map(|link| link.id).as_ref()).unwrap()
}

impl Catalogue for Recorded {
    fn page(&self, link: &PageLink) -> Answer<Page> {
        let link = link.clone();
        let id = link.id.as_str().to_owned();
        self.asked_pages.lock().unwrap().push(id.clone());
        if let Some(page) = self.pages.lock().unwrap().get(&id).cloned() {
            return self.answer(|| page);
        }
        let name = match link.id.as_str() {
            HOME => "home",
            EXPLORE => "explore",
            MOODS => "moods",
            NEW_RELEASES => "new_releases",
            LONG_PLAYLIST => "long_playlist",
            OWN_PLAYLISTS => "long_playlist_more",
            id if id.starts_with("UC") => "artist",
            id if id.starts_with("MPRE") => "album",
            _ => "playlist",
        };
        self.answer(move || recorded_page(name, Some(link)))
    }

    fn charts(&self, _: &str) -> Answer<Page> {
        self.answer(|| recorded_page("charts", None))
    }

    fn more_of_page(&self, _: &Continuation) -> Answer<Page> {
        let mut asked = self.asked_for_more.lock().unwrap();
        *asked += 1;
        let is_last = *asked >= 3;
        self.answer(move || {
            let mut page = recorded_page("long_playlist_more", None);
            if is_last {
                page.next = None;
                page.shelves.iter_mut().for_each(|shelf| shelf.next = None);
            }
            page
        })
    }

    fn search(&self, text: &str, filter: Option<SearchFilter>) -> Answer<Found> {
        if filter == Some(SearchFilter::YouTube) {
            return self.videos_of_youtube();
        }
        let name = match (text, filter) {
            ("nothing", _) => "search_nothing",
            (_, Some(SearchFilter::Videos)) => "search_videos",
            (_, Some(_)) => "search_songs",
            _ => "search",
        };
        self.answer(move || parse::search(&fixture(name)).unwrap())
    }

    fn more_of_search(&self, _: &Continuation) -> Answer<Found> {
        self.answer(|| parse::search(&fixture("search_nothing")).unwrap())
    }

    fn more_from_youtube(&self, _: &Continuation) -> Answer<Found> {
        self.asked_youtube_for_more.fetch_add(1, Relaxed);
        self.answer(|| parse::youtube_search(&fixture("search_youtube_more")).unwrap())
    }

    fn is_music(&self, _: &VideoId) -> Answer<bool> {
        let is_music = *self.is_music.lock().unwrap();
        let waits_for = self.music_waits_for.lock().unwrap().take();
        Box::pin(async move {
            if let Some(waits_for) = waits_for {
                let _ = waits_for.await;
            }
            is_music.ok_or(Trouble::Offline)
        })
    }

    fn suggestions(&self, _: &str) -> Answer<Suggestions> {
        self.answer(|| parse::suggestions(&fixture("suggestions")).unwrap())
    }

    fn songs(&self, _: Option<&VideoId>, _: &PlaylistId) -> Answer<UpNext> {
        self.answer(|| parse::up_next(&fixture("up_next_playlist")).unwrap())
    }

    fn more_songs(&self, _: &Continuation) -> Answer<UpNext> {
        self.answer(|| parse::up_next(&fixture("up_next_more")).unwrap())
    }

    fn channel(&self, _: &Url) -> Answer<PageLink> {
        self.answer(|| page_link(ARTIST))
    }

    fn cover(&self, _: &Cover, _: u32) -> Answer<Bytes> {
        Box::pin(async { Err(Trouble::Offline) })
    }
}

#[derive(Default)]
struct Lyricist {
    lyrics: Mutex<Option<Lyrics>>,
    others: Mutex<Vec<LyricsMatch>>,
    asked_lrclib: Mutex<Vec<bool>>,
    chosen: Mutex<Vec<Lyrics>>,
    shifts: Mutex<Vec<i32>>,
}

impl Songbook for Arc<Lyricist> {
    fn find(&self, _: &Song, _: Option<Duration>, may_ask_lrclib: bool) -> Answer<SongLyrics> {
        self.asked_lrclib.lock().unwrap().push(may_ask_lrclib);
        let found = SongLyrics {
            lyrics: self.lyrics.lock().unwrap().clone(),
            ..SongLyrics::default()
        };
        Box::pin(async { Ok(found) })
    }

    fn search(&self, _: &str) -> Answer<Vec<LyricsMatch>> {
        let others = self.others.lock().unwrap().clone();
        Box::pin(async { Ok(others) })
    }

    fn choose(&self, _: &VideoId, lyrics: &Lyrics) {
        self.chosen.lock().unwrap().push(lyrics.clone());
    }

    fn shift(&self, _: &VideoId, shift: Shift) {
        self.shifts.lock().unwrap().push(shift.ms());
    }

    fn start_over(&self, _: &VideoId) {
        self.chosen.lock().unwrap().clear();
    }
}

fn timed(lines: &[(u32, &str)]) -> Lyrics {
    let lines = lines.iter().map(|(start_ms, text)| TimedLine {
        start_ms: *start_ms,
        text: (*text).to_owned(),
        words: Vec::new(),
    });
    Lyrics {
        source: LyricsSource::YouTube,
        credit: Some("Somebody".to_owned()),
        text: LyricsText::Timed(lines.collect()),
    }
}

fn three_lines() -> Lyrics {
    timed(&[(1000, "one"), (2000, "two"), (4000, "three")])
}

struct Stand {
    window: AnyWindowHandle,
    catalogue: Arc<Recorded>,
    lyricist: Arc<Lyricist>,
    clerk: Arc<Clerk>,
    switchboard: Switchboard,
    post: Arc<Post>,
    solver: watch::Sender<SolverState>,
    sent: Arc<Mutex<Vec<Command>>>,
    view: watch::Sender<View>,
    messages: UnboundedSender<Message>,
    position: watch::Sender<Position>,
    saver: watch::Sender<SavingView>,
    orders: Arc<Mutex<Vec<Order>>>,
    folder: TempDir,
}

impl Stand {
    async fn new(cx: &mut TestAppContext) -> Self {
        Self::sized([1200.0, 800.0], cx).await
    }

    async fn sized(size: [f32; 2], cx: &mut TestAppContext) -> Self {
        Self::with(size, true, cx).await
    }

    async fn with([width, height]: [f32; 2], is_set_up: bool, cx: &mut TestAppContext) -> Self {
        let folder = TempDir::new().unwrap();
        let mut settings = SettingsFile::open(folder.path().join("settings.json")).unwrap();
        let known = Settings {
            is_set_up,
            ..Settings::default()
        };
        settings.save(&known).unwrap();
        let lyricist = Arc::new(Lyricist::default());
        let clerk = Arc::new(Clerk::default());
        let (switchboard, lines) = Switchboard::new();
        let post = Arc::new(Post::default());
        let (_, no_news) = unbounded_channel();
        let (solver, solver_state) = watch::channel(SolverState::Off);
        let catalogue = Arc::new(Recorded::default());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (view, seen_view) = watch::channel(playing_nothing());
        let (position, seen_position) = watch::channel(Position::default());
        let (messages, told) = unbounded_channel();
        let (saver, seen_saving) = watch::channel(SavingView::default());
        let orders = Arc::new(Mutex::new(Vec::new()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            keys::bind(cx);
            Look::start(
                Wishes {
                    choice: ThemeChoice::Dark,
                    colours: ColourChoice::Serenade,
                    tint_percent: 100,
                    interface_size: InterfaceSize::default(),
                    file_name: None,
                    file: None,
                    hues: Hues::NEUTRAL,
                    windows: WindowsLook::ask(cx),
                    growth: 1.0,
                },
                cx,
            );
            Desk::set_up(
                Backstage {
                    catalogue: catalogue.clone(),
                    store: None,
                    settings,
                    folders: Shown::default(),
                    songbook: Box::new(lyricist.clone()),
                    reception: Reception {
                        registry: clerk.clone(),
                        accounts: clerk.accounts.subscribe(),
                        news: no_news,
                        solver: solver_state,
                    },
                    lines,
                    courier: Box::new(post.clone()),
                    arrangement: Arrangement::default(),
                    start_entry: None,
                },
                cx,
            );
            if is_set_up {
                router::open(Route::Home, cx);
            }
            let remote = Remote {
                send: Box::new({
                    let sent = sent.clone();
                    move |command| sent.lock().unwrap().push(command)
                }),
                view: seen_view,
                position: seen_position,
                messages: told,
            };
            let line = SaverLine {
                send: Box::new({
                    let orders = orders.clone();
                    move |order| orders.lock().unwrap().push(order)
                }),
                view: seen_saving,
            };
            let desk = Desk::of(cx);
            let (playing, downloads) = (desk.playing.clone(), desk.downloads.clone());
            playing.update(cx, |playing, cx| playing.connect(remote, cx));
            downloads.update(cx, |downloads, cx| downloads.connect(line, cx));
            main_window::watch(cx);
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(width), px(height)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Shell::new(window, cx))
            })
            .detach();
        });
        cx.run_until_parked();
        let window = cx.windows()[0];
        Self {
            window,
            catalogue,
            lyricist,
            clerk,
            switchboard,
            post,
            solver,
            sent,
            view,
            messages,
            position,
            saver,
            orders,
            folder,
        }
    }

    /// The window that was opened last, after this stand's window was closed.
    fn look_for_the_window(&mut self, cx: &TestAppContext) {
        self.window = *cx.windows().last().unwrap();
    }

    fn act<R>(&self, cx: &mut TestAppContext, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let outcome = cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                act(window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        outcome
    }

    fn sees_id(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        self.act(cx, |window, _| window.try_find(id).is_some())
    }

    async fn see(&self, id: &'static str, cx: &mut TestAppContext) {
        cx.wait_for(self.window, PATIENCE, |window, _| {
            window.try_find(id).is_some()
        })
        .await;
    }

    fn press(&self, keys: &[&str], cx: &mut TestAppContext) {
        for key in keys {
            self.act(cx, |window, cx| {
                window.key_down(key, false, cx);
                window.key_up(key, cx);
            });
        }
    }

    async fn open(&self, route: Route, cx: &mut TestAppContext) {
        cx.update(|cx| router::open(route, cx));
        cx.wait_for(self.window, PATIENCE, |_, cx| {
            match Desk::of(cx).router.read(cx).shown() {
                Some(router::Shown::Page(page)) => page.read(cx).is_ready(),
                shown => shown.is_some(),
            }
        })
        .await;
    }

    fn sent(&self) -> Vec<Command> {
        std::mem::take(&mut *self.sent.lock().unwrap())
    }

    fn orders(&self) -> Vec<Order> {
        std::mem::take(&mut *self.orders.lock().unwrap())
    }

    fn play_at(&self, at: Duration, cx: &mut TestAppContext) {
        self.view
            .send_modify(|view| view.now.state = PlayState::Playing);
        self.position.send_modify(|position| position.at = at);
        cx.run_until_parked();
    }

    fn play_officially(&self, cx: &mut TestAppContext) {
        self.view.send_modify(|view| {
            let way = "visionos.file".parse().unwrap();
            view.now.state = PlayState::Playing;
            view.now.duration = Some(Duration::from_secs(200));
            view.now.way = Some(WayId::Official);
            view.now.tried = vec![(way, ResolveError::Refused)];
        });
        cx.run_until_parked();
    }

    fn line_after(&self, time: Duration, cx: &mut TestAppContext) -> Option<String> {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
        cx.update(|cx| {
            let singing = Desk::of(cx).singing.read(cx);
            singing.line_now().map(str::to_owned)
        })
    }

    fn unnamed_controls(&self, cx: &mut TestAppContext) -> (usize, Vec<String>) {
        let elements = self.act(cx, |window, _| window.elements());
        let controls: Vec<_> = elements
            .iter()
            .filter(|element| is_control(element))
            .collect();
        let is_named =
            |control: &ElementSnapshot| control.label().is_some_and(|name| !name.trim().is_empty());
        let unnamed = controls.iter().filter(|control| !is_named(control));
        let unnamed = unnamed.map(|control| format!("{:?}", control.path()));
        (controls.len(), unnamed.collect())
    }

    fn queue(&self, songs: &[&str], cx: &mut TestAppContext) {
        self.queue_songs(songs.iter().map(|id| song(id)).collect(), cx);
    }

    fn queue_songs(&self, songs: Vec<Song>, cx: &mut TestAppContext) {
        self.view.send_modify(|view| {
            let mut queue = Queue::default();
            let batch = Batch {
                songs,
                origin: None,
                added_by: AddedBy::Listener,
            };
            queue.replace(batch, 0, 1);
            view.queue = queue.into();
        });
        cx.run_until_parked();
    }
}

fn is_control(element: &ElementSnapshot) -> bool {
    matches!(
        element.role(),
        Some(
            Role::Button
                | Role::Link
                | Role::Slider
                | Role::Switch
                | Role::Tab
                | Role::TextInput
                | Role::ListItem
        )
    )
}

fn entry_number(entry: EntryId) -> usize {
    entry.0 as usize
}

fn playing_nothing() -> View {
    View {
        queue: Arc::default(),
        now: Now {
            state: PlayState::Idle,
            watched: None,
            duration: None,
            cuts: Cuts::default(),
            way: None,
            tried: Tried::new(),
            ad: None,
            volume: Volume::from(50),
            is_muted: false,
            can_undo_clear: false,
            is_finding_similar: false,
            device: None,
            devices: Vec::new(),
            tune: Tune::default(),
            sleep: None,
        },
    }
}

fn page_link(id: &str) -> PageLink {
    PageLink {
        id: PageId::parse(id).unwrap(),
        params: None,
    }
}

fn first_song(command: &Command) -> Option<&Song> {
    match command {
        Command::PlaySongs { songs, first, .. } => songs.get(*first),
        _ => None,
    }
}

#[gpui_kit::test]
async fn music_is_found_and_played_with_the_keyboard_only(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.press(&["ctrl-k"], cx);
    stand.act(cx, |window, cx| window.input("m q", cx));
    stand.press(&["space", "enter"], cx);
    assert_eq!(stand.sent(), [], "letters in the search box only write");
    stand.see("best-0-0", cx).await;
    let route = cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned());
    let text = "m q".to_owned();
    assert_eq!(route, Some(Route::Search { text, filter: None }));
    stand.press(&["down", "down", "down", "enter"], cx);
    let sent = stand.sent();
    let played = sent.iter().find_map(first_song);
    assert!(played.is_some(), "{sent:?}");
    stand.press(&["space"], cx);
    assert_eq!(stand.sent(), [Command::Toggle]);
}

#[gpui_kit::test]
async fn every_control_on_every_page_has_a_name(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&["aaaaaaaaaaa", "bbbbbbbbbbb"], cx);
    stand.press(&["q"], cx);
    let search = |text: &str| Route::Search {
        text: text.to_owned(),
        filter: None,
    };
    let routes = [
        Route::Home,
        Route::Explore,
        Route::Charts,
        Route::Moods,
        Route::NewReleases,
        Route::Page(page_link(ARTIST)),
        Route::Page(page_link(ALBUM)),
        Route::Page(page_link(LONG_PLAYLIST)),
        search("queen"),
        search("nothing"),
        Route::Library(Part::Playlists),
        Route::Library(Part::History),
        Route::Liked,
        Route::Downloads,
        Route::SignIn,
        Route::Settings,
    ];
    for is_signed_in in [false, true] {
        if is_signed_in {
            stand.clerk.sign_in_someone();
            cx.run_until_parked();
        }
        for route in &routes {
            stand.open(route.clone(), cx).await;
            let (count, unnamed) = stand.unnamed_controls(cx);
            assert!(count > 12, "{route:?}: {count}");
            assert_eq!(unnamed, Vec::<String>::new(), "{route:?}");
        }
    }
}

#[gpui_kit::test]
async fn every_control_of_the_lyrics_views_has_a_name(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    *stand.lyricist.lyrics.lock().unwrap() = Some(three_lines());
    stand.queue(&["aaaaaaaaaaa"], cx);
    let no_names = Vec::<String>::new();
    for key in ["y", "f"] {
        stand.press(&[key], cx);
        stand.line_after(HALF_A_SECOND, cx);
        stand.act(cx, |window, _| window.find(("lyric", 2usize)));
        assert_eq!(stand.unnamed_controls(cx).1, no_names, "{key}");
    }
    stand.press(&["ctrl-m"], cx);
    let mini = *cx.windows().last().unwrap();
    assert_ne!(mini, stand.window);
    let stand = Stand {
        window: mini,
        ..stand
    };
    let (count, unnamed) = stand.unnamed_controls(cx);
    assert_eq!(unnamed, no_names);
    assert_eq!(count, 6);
}

#[gpui_kit::test]
async fn a_changed_page_says_so_and_looks_for_a_fix(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.catalogue.has_changed.store(true, Relaxed);
    stand.open(Route::Explore, cx).await;
    stand.see("retry", cx).await;
    assert_eq!(stand.sent(), [Command::LookForFixes]);
    stand.act(cx, |window, _| {
        window.find("browser");
        window.find("details");
    });
    stand.catalogue.has_changed.store(false, Relaxed);
    stand.act(cx, |window, cx| window.click("retry", cx));
    stand.see("card-1-0", cx).await;
}

#[gpui_kit::test]
async fn a_search_without_results_offers_more(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let route = Route::Search {
        text: "nothing".to_owned(),
        filter: Some(SearchFilter::Songs),
    };
    stand.open(route, cx).await;
    stand.act(cx, |window, cx| window.click("all", cx));
    let route = cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned());
    assert!(matches!(route, Some(Route::Search { filter: None, .. })));
}

#[gpui_kit::test]
async fn sorting_a_long_playlist_loads_all_of_it_first(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    *stand.catalogue.asked_for_more.lock().unwrap() = 0;
    stand.open(Route::Page(page_link(LONG_PLAYLIST)), cx).await;
    stand.act(cx, |window, cx| window.click("compact", cx));
    stand.act(cx, |window, cx| window.click(("sort-title", 0usize), cx));
    stand.act(cx, |window, cx| window.render_frame(cx));
    stand.act(cx, |window, cx| window.double_click("row-0-0", cx));
    let sent = stand.sent();
    let Some(Command::PlaySongs { songs, .. }) = sent
        .iter()
        .find(|command| matches!(command, Command::PlaySongs { .. }))
    else {
        panic!("{sent:?}");
    };
    let plays = sent.iter().filter_map(first_song).count();
    assert_eq!(plays, 1, "a double click plays once");
    let titles: Vec<_> = songs.iter().map(|song| song.title.to_lowercase()).collect();
    assert!(titles.is_sorted(), "{titles:?}");
    assert_eq!(titles.len(), SONGS_IN_RECORDING * 4);
}

#[gpui_kit::test]
async fn the_queue_opens_plays_moves_and_removes(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"], cx);
    let entries: Vec<_> = {
        let view = stand.view.borrow();
        view.queue.entries().map(|entry| entry.id).collect()
    };
    stand.press(&["q"], cx);
    assert!(!stand.has("queue-panel", cx));
    stand.press(&["q"], cx);
    stand.act(cx, |window, cx| {
        window.click(("entry", entry_number(entries[1])), cx)
    });
    assert_eq!(stand.sent(), [Command::PlayEntry(entries[1])]);
    stand.press(&["alt-down", "delete"], cx);
    let moved = Command::MoveEntry {
        entry: entries[1],
        place: 2,
    };
    assert_eq!(stand.sent(), [moved, Command::Remove(vec![entries[1]])]);
}

#[gpui_kit::test]
async fn blocked_songs_say_why_and_do_not_play(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.open(Route::Page(page_link(LONG_PLAYLIST)), cx).await;
    let page = recorded_page("long_playlist", None);
    let items = page.shelves.iter().flat_map(|shelf| &shelf.items);
    let blocked = items
        .enumerate()
        .find(|(_, item)| matches!(item, Item::Song(song) if !song.playable));
    let Some((number, _)) = blocked else {
        return;
    };
    let row = format!("row-0-{number}");
    stand.act(cx, |window, cx| window.click(row, cx));
    assert_eq!(stand.sent(), []);
    stand.see("notice", cx).await;
}

#[gpui_kit::test]
async fn header_buttons_fit_in_every_window(cx: &mut TestAppContext) {
    for [width, text_percent] in [
        [760.0, 150.0],
        [760.0, 120.0],
        [760.0, 100.0],
        [900.0, 100.0],
        [1060.0, 100.0],
        [1096.0, 100.0],
        [1920.0, 150.0],
    ] {
        let stand = Stand::sized([width, 700.0], cx).await;
        stand.clerk.sign_in_someone();
        cx.update(|cx| {
            Look::change(cx, |wishes| {
                wishes.windows.text_scale = text_percent / 100.0
            });
        });
        stand.press(&["q"], cx);
        for page in [ALBUM, ARTIST, LONG_PLAYLIST] {
            stand.open(Route::Page(page_link(page)), cx).await;
            let room = stand.act(cx, |window, _| window.find("page").bounds());
            let mut found = 0;
            for id in [
                "play", "shuffle", "radio", "follow", "edit", "download", "more",
            ] {
                let button = stand.act(cx, |window, _| window.within("page").try_find(id));
                let Some(button) = button.map(|button| button.bounds()) else {
                    continue;
                };
                found += 1;
                assert!(
                    button.left() >= room.left() && button.right() <= room.right(),
                    "{id} of {page} at {width}, {text_percent} %: {button:?} in {room:?}"
                );
            }
            assert!(found >= 2, "{page}: {found}");
        }
        cx.update_window(stand.window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn playback_controls_fit_in_every_window(cx: &mut TestAppContext) {
    for [width, height, text_percent] in [
        [760.0, 520.0, 100.0],
        [760.0, 520.0, 150.0],
        [1024.0, 640.0, 125.0],
        [3840.0, 2160.0, 100.0],
    ] {
        let stand = Stand::sized([width, height], cx).await;
        cx.update(|cx| {
            Look::change(cx, |wishes| {
                wishes.windows.text_scale = text_percent / 100.0
            });
        });
        stand.queue(&["aaaaaaaaaaa"], cx);
        stand.press(&["q"], cx);
        stand.play_officially(cx);
        for id in [
            "previous",
            "toggle-play",
            "next",
            "seek",
            "backup-player",
            "queue",
            "shuffle",
            "repeat",
            "mute",
            "settings",
        ] {
            let bounds = stand.act(cx, |window, _| window.find(id).bounds());
            let is_inside = bounds.left() >= px(0.0)
                && bounds.right() <= px(width)
                && bounds.bottom() <= px(height)
                && bounds.size.width >= px(20.0);
            assert!(
                is_inside,
                "{id} at {width}×{height}, {text_percent} %: {bounds:?}"
            );
        }
        let [cover, shuffle, repeat, lyrics, settings, footer] = [
            "playing-cover",
            "shuffle",
            "repeat",
            "lyrics-button",
            "settings",
            "footer",
        ]
        .map(|id| stand.act(cx, |window, _| window.find(id).bounds()));
        assert!(cover.right() <= shuffle.left(), "{width} {text_percent}");
        assert!(repeat.right() <= lyrics.left(), "{width} {text_percent}");
        assert!(settings.bottom() <= footer.top(), "{width} {text_percent}");
        cx.update_window(stand.window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn the_backup_player_says_why_it_is_in_use(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&["aaaaaaaaaaa"], cx);
    let chip = stand.act(cx, |window, _| window.try_find("backup-player"));
    assert!(chip.is_none());
    stand.play_officially(cx);
    stand.act(cx, |window, cx| window.click("backup-player", cx));
    let notice = stand.act(cx, |window, _| window.find("notice"));
    assert!(notice.label().unwrap().contains("refused"));
}

#[gpui_kit::test]
async fn nothing_moves_an_ad(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.play_officially(cx);
    let press_track = |cx: &mut TestAppContext| {
        stand.act(cx, |window, cx| window.click("seek", cx));
        let sent = stand.sent();
        sent.iter().any(|it| matches!(it, Command::Seek(_)))
    };
    assert!(press_track(cx));
    stand.view.send_modify(|view| {
        view.now.ad = Some(Duration::from_secs(12));
    });
    cx.run_until_parked();
    assert!(!press_track(cx));
    stand.act(cx, |window, _| window.find("ad"));
    stand.view.send_modify(|view| view.now.ad = None);
    cx.run_until_parked();
    assert!(press_track(cx));
}

#[gpui_kit::test]
async fn the_music_video_of_a_song_opens(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let video = VideoId::parse("vvvvvvvvvvv").unwrap();
    let opened = |song: Song, cx: &mut TestAppContext| {
        stand.sent();
        cx.update(|cx| Desk::watch(&song, cx));
        cx.run_until_parked();
        let opened = stand
            .sent()
            .into_iter()
            .filter_map(|command| match command {
                Command::OpenVideo { video, from, .. } => Some((video.id.clone(), from)),
                _ => None,
            });
        let opened: Vec<_> = opened.collect();
        assert!(opened.len() < 2, "{opened:?}");
        opened.into_iter().next()
    };
    let with_video = Song {
        counterpart: Some(video.clone()),
        ..song("aaaaaaaaaaa")
    };
    let start = Duration::ZERO;
    assert_eq!(opened(with_video, cx), Some((video.clone(), start)));
    let by_daft_punk = |title: &str| Song {
        title: title.to_owned(),
        artists: vec![Named {
            name: "Daft Punk".to_owned(),
            page: None,
        }],
        ..song("bbbbbbbbbbb")
    };
    let found = opened(by_daft_punk("One More Time (Official Audio)"), cx);
    assert_eq!(found, Some((VideoId::parse("FGBhQbmPwH8").unwrap(), start)));
    let said = |cx: &mut TestAppContext| {
        let notice = cx.update(|cx| Desk::of(cx).notices.read(cx).shown().cloned());
        notice.unwrap().text
    };
    let only_on_youtube = by_daft_punk("Get Lucky");
    assert_eq!(opened(only_on_youtube.clone(), cx), None);
    assert_eq!(said(cx), texts::has_no_video("Get Lucky"));
    stand.catalogue.is_youtube_down.store(true, Relaxed);
    assert_eq!(opened(only_on_youtube.clone(), cx), None);
    assert!(said(cx).contains("could not be looked up"));
    stand.catalogue.is_youtube_down.store(false, Relaxed);

    let on_youtube = VideoId::parse("yyyyyyyyyyy").unwrap();
    *stand.catalogue.youtube.lock().unwrap() = vec![Song {
        id: on_youtube.clone(),
        kind: SongKind::Video,
        ..only_on_youtube.clone()
    }];
    assert_eq!(
        opened(only_on_youtube.clone(), cx),
        Some((on_youtube, start))
    );
    cx.update(|cx| Desk::watch(&only_on_youtube, cx));
    let newer = by_daft_punk("One More Time");
    assert_eq!(opened(newer, cx), found);

    stand.queue(&["vvvvvvvvvvv"], cx);
    let at = Duration::from_secs(70);
    stand.play_at(at, cx);
    let is_video = Song {
        kind: SongKind::Video,
        ..song("vvvvvvvvvvv")
    };
    assert_eq!(opened(is_video, cx), Some((video, at)));
    stand.act(cx, |window, cx| window.click("video", cx));
}

#[gpui_kit::test]
async fn problems_with_the_helper_offer_a_way_on(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let live = Arc::new(Song {
        kind: SongKind::Video,
        ..song("aaaaaaaaaaa")
    });
    for (message, has_button) in [
        (Message::NeedsWebview, true),
        (Message::AsksConsent, false),
        (Message::NoConsent(live.clone()), false),
        (Message::CannotOpenVideo, false),
        (Message::VideoNeedsOwnWindow, false),
        (Message::VideoBroke, false),
        (
            Message::CannotPlay {
                song: live,
                why: ResolveError::Unavailable(Reason::Live),
            },
            true,
        ),
    ] {
        stand.messages.send(message.clone()).unwrap();
        cx.run_until_parked();
        let button = stand.act(cx, |window, _| window.try_find("notice-button"));
        assert_eq!(button.is_some(), has_button, "{message:?}");
    }
    stand.act(cx, |window, cx| window.click("notice-button", cx));
    let sent = stand.sent();
    assert!(matches!(sent[..], [Command::OpenVideo { .. }]), "{sent:?}");
}

#[gpui_kit::test]
async fn a_song_that_cannot_play_is_named_in_a_notice(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.messages.send(Message::StoppedAfterFailures).unwrap();
    stand.see("notice", cx).await;
    stand.act(cx, |window, cx| window.click("close-notice", cx));
    let notice = stand.act(cx, |window, _| window.try_find("notice"));
    assert!(notice.is_none());
}

#[gpui_kit::test]
async fn lyrics_follow_the_song_and_a_click_jumps(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    *stand.lyricist.lyrics.lock().unwrap() = Some(three_lines());
    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.press(&["y"], cx);
    stand.line_after(HALF_A_SECOND, cx);
    stand.play_at(Duration::ZERO, cx);
    let ms = Duration::from_millis;
    assert_eq!(stand.line_after(ms(999), cx), None);
    assert_eq!(stand.line_after(ms(1), cx).as_deref(), Some("one"));
    assert_eq!(stand.line_after(ms(999), cx).as_deref(), Some("one"));
    assert_eq!(stand.line_after(ms(1), cx).as_deref(), Some("two"));
    stand.play_at(ms(2090), cx);
    assert_eq!(stand.line_after(ms(1909), cx).as_deref(), Some("two"));
    assert_eq!(stand.line_after(ms(1), cx).as_deref(), Some("three"));
    stand.sent();
    stand.act(cx, |window, cx| window.click(("lyric", 1usize), cx));
    assert_eq!(stand.sent(), [Command::Seek(ms(2000))]);
    stand.press(&["up", "up", "enter"], cx);
    assert_eq!(stand.sent(), [Command::Seek(ms(1000))]);
    stand.act(cx, |window, cx| window.click("lyrics-later", cx));
    stand.act(cx, |window, cx| window.click("lyrics-later", cx));
    assert_eq!(*stand.lyricist.shifts.lock().unwrap(), [50, 100]);
    stand.act(cx, |window, cx| window.click(("lyric", 1usize), cx));
    assert_eq!(stand.sent(), [Command::Seek(ms(2100))]);
}

#[gpui_kit::test]
async fn a_song_without_lyrics_says_so_and_offers_help(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.press(&["y"], cx);
    stand.act(cx, |window, _| window.find("lyrics-waiting"));
    stand.line_after(HALF_A_SECOND, cx);
    stand.act(cx, |window, _| {
        assert!(window.try_find("lyrics-waiting").is_none());
        window.find("lyrics-message");
    });
    stand.act(cx, |window, cx| window.click("use-lrclib", cx));
    stand.line_after(HALF_A_SECOND, cx);
    assert_eq!(*stand.lyricist.asked_lrclib.lock().unwrap(), [false, true]);
    *stand.lyricist.others.lock().unwrap() = vec![LyricsMatch {
        title: "Another title".to_owned(),
        artist: "Somebody".to_owned(),
        album: None,
        length: Some(HALF_A_SECOND * 300),
        lyrics: three_lines(),
    }];
    stand.act(cx, |window, cx| window.click("search-lyrics-now", cx));
    stand.see("lyrics-matches", cx).await;
    stand.act(cx, |window, cx| window.click(("lyrics-match", 0usize), cx));
    stand.act(cx, |window, _| window.find(("lyric", 0usize)));
    assert_eq!(*stand.lyricist.chosen.lock().unwrap(), [three_lines()]);
    stand.act(cx, |window, cx| window.click("lyrics-automatic", cx));
    assert!(stand.lyricist.chosen.lock().unwrap().is_empty());
}

#[gpui_kit::test]
async fn nothing_is_asked_before_the_first_start_is_done(cx: &mut TestAppContext) {
    let stand = Stand::with([760.0, 520.0], false, cx).await;
    stand.catalogue.has_changed.store(true, Relaxed);
    let welcome = stand.act(cx, |window, _| window.find("welcome").bounds());
    assert_eq!(welcome.size.width, px(760.0));
    stand.act(cx, |window, cx| window.click("welcome-lrclib", cx));
    let lets_ask = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let desk = Desk::of(cx);
            assert!(desk.preferences.read(cx).settings().lrclib_lyrics);
            desk.singing.read(cx).may_ask_lrclib(cx)
        })
    };
    assert!(!lets_ask(cx));
    cx.update(|cx| assert!(Desk::of(cx).router.read(cx).route().is_none()));
    stand.act(cx, |window, cx| window.click("welcome-done", cx));
    assert!(lets_ask(cx));
    stand.see("retry", cx).await;
    stand.act(cx, |window, _| {
        assert!(window.try_find("welcome").is_none());
    });
}

#[gpui_kit::test]
async fn the_large_view_fits_and_closes_when_a_page_opens(cx: &mut TestAppContext) {
    for [width, height, text_percent] in [
        [760.0, 520.0, 100.0],
        [760.0, 520.0, 150.0],
        [1096.0, 690.0, 100.0],
        [3840.0, 2160.0, 100.0],
    ] {
        let stand = Stand::sized([width, height], cx).await;
        *stand.lyricist.lyrics.lock().unwrap() = Some(three_lines());
        cx.update(|cx| {
            Look::change(cx, |wishes| {
                wishes.windows.text_scale = text_percent / 100.0
            });
        });
        stand.queue(&["aaaaaaaaaaa"], cx);
        stand.press(&["f"], cx);
        stand.line_after(HALF_A_SECOND, cx);
        let [cover, line] = stand.act(cx, |window, _| {
            let line = window.find(("lyric", 2usize)).bounds();
            [window.find("large-cover").bounds(), line]
        });
        let size = format!("{width}×{height}, {text_percent} %: {cover:?} {line:?}");
        let title_bar = px(TITLE_BAR * text_percent / 100.0);
        assert!(cover.top() >= title_bar && cover.left() > px(0.0), "{size}");
        assert!(cover.right() < line.left(), "{size}");
        assert!(line.right() <= px(width), "{size}");
        assert!(line.size.width > px(200.0), "{size}");
        stand.act(cx, |window, cx| window.click("lyrics-later", cx));
        stand.press(&["f", "f"], cx);
        stand.act(cx, |window, _| window.find("now-playing"));
        stand.press(&["escape"], cx);
        let is_open = |window: &Window| window.try_find("now-playing").is_some();
        assert!(!stand.act(cx, |window, _| is_open(window)));
        stand.act(cx, |window, cx| window.click("playing-cover", cx));
        assert!(stand.act(cx, |window, _| is_open(window)));
        stand.open(Route::Explore, cx).await;
        assert!(!stand.act(cx, |window, _| is_open(window)));
        cx.update_window(stand.window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn the_mini_player_plays_and_leads_back(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&["aaaaaaaaaaa", "bbbbbbbbbbb"], cx);
    cx.update(|cx| {
        mini::open(cx);
        mini::open(cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    let mini = Stand {
        window: *cx.windows().last().unwrap(),
        ..stand
    };
    mini.act(cx, |window, cx| window.click("next", cx));
    mini.press(&["space"], cx);
    assert_eq!(mini.sent(), [Command::Next, Command::Toggle]);
    mini.act(cx, |window, cx| window.click("mini-leave", cx));
    assert_eq!(cx.windows().len(), 1);
    let mini = cx.update(|cx| Desk::of(cx).arrangement.read(cx).mini);
    assert_eq!(mini, Mini::Closed);
}

#[gpui_kit::test]
async fn the_mini_player_tells_news_and_leads_to_the_window(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    cx.update(mini::open);
    cx.run_until_parked();
    let mini = Stand {
        window: *cx.windows().last().unwrap(),
        ..stand
    };
    cx.update(|cx| {
        let again = |_: &mut Window, cx: &mut App| Desk::play(cx, Command::Play);
        let notice = Notice::problem("No connection");
        notice.button("Try again".into(), again).show(cx);
    });
    mini.see("notice", cx).await;
    mini.act(cx, |window, cx| window.click("notice-button", cx));
    assert_eq!(mini.sent(), [Command::Play]);
    assert!(!mini.sees_id("notice", cx));
    let is_closed = |cx: &mut TestAppContext| {
        cx.update(|cx| Desk::of(cx).arrangement.read(cx).mini) == Mini::Closed
    };
    assert!(!is_closed(cx));
    cx.update(|cx| {
        Notice::problem("Needs an account")
            .offering_sign_in()
            .show(cx)
    });
    mini.act(cx, |window, cx| window.click("notice-button", cx));
    cx.run_until_parked();
    assert!(is_closed(cx));
    let route = cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned());
    assert_eq!(route, Some(Route::SignIn));
}

#[gpui_kit::test]
async fn the_window_is_red_until_colours_from_the_cover_are_chosen(cx: &mut TestAppContext) {
    let _stand = Stand::new(cx).await;
    let accent = |cx: &mut TestAppContext| cx.update(|cx| Look::of(cx).accent);
    let hue_of_red = 0.0..0.03;
    let red = accent(cx);
    assert!(hue_of_red.contains(&red.h), "{red:?}");
    let blue_cover = Hues::new(250.0, 250.0);
    cx.update(|cx| Look::change(cx, |wishes| wishes.hues = blue_cover));
    assert_eq!(accent(cx), red);
    let choose = |colours, cx: &mut TestAppContext| {
        cx.update(|cx| Desk::change_settings(cx, |settings| settings.colours = colours));
        cx.run_until_parked();
    };
    choose(ColourChoice::Cover, cx);
    assert!((0.5..0.7).contains(&accent(cx).h), "{:?}", accent(cx));
    choose(ColourChoice::Serenade, cx);
    assert_eq!(accent(cx), red);
}
