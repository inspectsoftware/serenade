use std::{
    sync::{Arc, Mutex, atomic::AtomicBool, atomic::Ordering::Relaxed},
    time::Duration,
};

use bytes::Bytes;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Role, TestAppContext, Window, WindowBounds,
    WindowOptions, point, px, size,
    test::{ElementSnapshot, TestAppContextExt, TestEventExt, TestQueryExt, TestWindowExt},
};
use osmia_audio::PlayState;
use osmia_core::{
    PageId, PlaylistId, VideoId, Volume,
    catalogue::{Continuation, Cover, Found, Item, Page, PageLink, Song, Suggestions, UpNext},
    provider::Tried,
    queue::{AddedBy, Batch, EntryId, Queue},
    settings::ThemeChoice,
};
use osmia_innertube::{
    parse,
    request::catalogue::{EXPLORE, HOME, MOODS, NEW_RELEASES, SearchFilter},
};
use osmia_player::{Command, Message, Now, Position, View};
use osmia_store::SettingsFile;
use osmia_testkit::{fixture, song};
use tempfile::TempDir;
use tokio::sync::{
    mpsc::{UnboundedSender, unbounded_channel},
    watch,
};
use url::Url;

use crate::{
    catalogue::{Answer, Catalogue, Trouble},
    desk::{Backstage, Desk, Shown},
    keys,
    playing::Remote,
    router::{self, Route},
    theme::{Hues, Look, WindowsLook, Wishes},
    views::shell::Shell,
};

const ARTIST: &str = "UCRr1xG_2WIDs18a6cIiCxeA";
const ALBUM: &str = "MPREb_K8qWMWVqXGi";
const LONG_PLAYLIST: &str = "VLPL0long0list";
const SONGS_IN_RECORDING: usize = 4;
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Recorded {
    has_changed: AtomicBool,
    asked_for_more: Mutex<usize>,
}

impl Recorded {
    fn answer<T: Send + 'static>(&self, read: impl FnOnce() -> T + Send + 'static) -> Answer<T> {
        let has_changed = self.has_changed.load(Relaxed);
        Box::pin(async move {
            if has_changed {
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
        let name = match link.id.as_str() {
            HOME => "home",
            EXPLORE => "explore",
            MOODS => "moods",
            NEW_RELEASES => "new_releases",
            LONG_PLAYLIST => "long_playlist",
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
        let name = match (text, filter) {
            ("nothing", _) => "search_nothing",
            (_, Some(_)) => "search_songs",
            _ => "search",
        };
        self.answer(move || parse::search(&fixture(name)).unwrap())
    }

    fn more_of_search(&self, _: &Continuation) -> Answer<Found> {
        self.answer(|| parse::search(&fixture("search_nothing")).unwrap())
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

struct Stand {
    window: AnyWindowHandle,
    catalogue: Arc<Recorded>,
    sent: Arc<Mutex<Vec<Command>>>,
    view: watch::Sender<View>,
    messages: UnboundedSender<Message>,
    _position: watch::Sender<Position>,
    _folder: TempDir,
}

impl Stand {
    async fn new(cx: &mut TestAppContext) -> Self {
        Self::sized([1200.0, 800.0], cx).await
    }

    async fn sized([width, height]: [f32; 2], cx: &mut TestAppContext) -> Self {
        let folder = TempDir::new().unwrap();
        let settings = SettingsFile::open(folder.path().join("settings.json")).unwrap();
        let catalogue = Arc::new(Recorded::default());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (view, seen_view) = watch::channel(playing_nothing());
        let (position, seen_position) = watch::channel(Position::default());
        let (messages, told) = unbounded_channel();
        cx.update(|cx| {
            gpui_kit::init(cx);
            keys::bind(cx);
            Look::start(
                Wishes {
                    choice: ThemeChoice::Dark,
                    tint_percent: 100,
                    file_name: None,
                    file: None,
                    hues: Hues::NEUTRAL,
                    windows: WindowsLook::ask(cx),
                },
                cx,
            );
            Desk::set_up(
                Backstage {
                    catalogue: catalogue.clone(),
                    store: None,
                    settings,
                    folders: Shown::default(),
                    has_open_panel: false,
                },
                cx,
            );
            router::open(Route::Home, cx);
            let remote = Remote {
                send: Box::new({
                    let sent = sent.clone();
                    move |command| sent.lock().unwrap().push(command)
                }),
                view: seen_view,
                position: seen_position,
                messages: told,
            };
            let playing = Desk::of(cx).playing.clone();
            playing.update(cx, |playing, cx| playing.connect(remote, cx));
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
            sent,
            view,
            messages,
            _position: position,
            _folder: folder,
        }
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

    fn queue(&self, songs: &[&str], cx: &mut TestAppContext) {
        let songs = songs.iter().map(|id| song(id)).collect();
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

fn entry_number(entry: EntryId) -> usize {
    entry.0 as usize
}

fn playing_nothing() -> View {
    View {
        queue: Arc::default(),
        now: Now {
            state: PlayState::Idle,
            duration: None,
            way: None,
            tried: Tried::new(),
            volume: Volume::from(50),
            is_muted: false,
            can_undo_clear: false,
            is_finding_similar: false,
            device: None,
            devices: Vec::new(),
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
        Route::Settings,
    ];
    for route in routes {
        stand.open(route.clone(), cx).await;
        let elements = stand.act(cx, |window, _| window.elements());
        let is_control = |element: &&ElementSnapshot| {
            matches!(
                element.role(),
                Some(
                    Role::Button
                        | Role::Link
                        | Role::Slider
                        | Role::Switch
                        | Role::TextInput
                        | Role::ListItem
                )
            )
        };
        let controls: Vec<_> = elements.iter().filter(is_control).collect();
        assert!(controls.len() > 12, "{route:?}: {}", controls.len());
        for control in controls {
            let is_named = control.label().is_some_and(|name| !name.trim().is_empty());
            assert!(is_named, "{route:?}: {:?}", control.path());
        }
    }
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
        for id in ["previous", "toggle-play", "next", "seek", "queue"] {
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
        cx.update_window(stand.window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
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
