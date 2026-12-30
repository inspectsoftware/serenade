use std::{cell::RefCell, error::Error, io, rc::Rc, sync::Arc, thread};

use gpui_kit::{App, AppContext, Context, GraphicalEnvironment, Task, WindowingRequest};
use serenade_audio::{Downloads, Engine, WindowsDevices};
use serenade_core::{
    brand,
    broadcast::Broadcast,
    log,
    queue::SavedQueue,
    settings::{DiscordChoice, Settings},
};
use serenade_innertube::{Place, Resolver, SolverKeeper, Tube};
use serenade_net::Net;
use serenade_player::{
    Message, OnlineShelves, Parts, Player, Saver, SaverParts, StartHelper, helper_beside_this_app,
    windows_network,
};
use serenade_services::{
    AccountNews, Accounts, DiscordLine, Feed, Keys, LastFmKeys, LocalConnection, LyricsFinder,
    ScrobblePace, Scrobbler, SponsorBlock, Updates,
};
use serenade_store::{CoverStore, Folders, Secrets, SettingsFile, SongStore, Store};
use tokio::{
    runtime::{Handle, Runtime},
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot, watch,
    },
};

use crate::{
    arrangement::{Arrangement, Presence},
    catalogue::Online,
    connections::{self, Lines, OnlineExchange},
    crash::{self, Reports},
    desk::{Backstage, Desk, Shown},
    downloads::SaverLine,
    keys, main_window,
    notices::Notice,
    playing::Remote,
    registry::{OnlineRegistry, Reception},
    router::{self, Route},
    songbook::OnlineSongbook,
    system::{Call, Request, StartEntry, System, WindowsKeyboard, first_or_told},
    texts,
    theme::{FONT_FILE, Look, WindowsLook, Wishes},
    ui::Assets,
    updates::{self, OnlineCourier},
    views::crash_report,
    window_memory::WindowMemory,
};

type Failure = Box<dyn Error + Send + Sync>;

/// The name of the key that closes the kept songs.
const SONG_KEY: &str = "audio";

struct Ready {
    runtime: Runtime,
    stage: Stage,
    news: UnboundedReceiver<AccountNews>,
    was_damaged: bool,
    was_moved: bool,
}

struct Outside {
    call: Call,
    is_quiet: bool,
    requests: (UnboundedSender<Request>, UnboundedReceiver<Request>),
}

#[derive(Clone)]
struct Sources {
    net: Net,
    tube: Arc<Tube>,
    store: Store,
    secrets: Secrets,
    solver: Arc<SolverKeeper>,
    covers: Arc<CoverStore>,
    accounts: Accounts,
    scrobbler: Scrobbler,
    start_helper: StartHelper,
}

struct Music {
    player: Player,
    saver: Saver,
    messages: UnboundedReceiver<Message>,
    songs: SongStore,
}

pub fn run() -> Result<(), Failure> {
    let folders = find_folders().ok_or("Windows does not name a folder for this app's data")?;
    let call = Call::read(std::env::args().skip(1));
    let (tell, told) = unbounded_channel();
    if !first_or_told(&folders, &call, tell.clone())? {
        return Ok(());
    }
    let reports = Reports::in_folder(folders.crashes());
    crash::watch(reports.clone(), folders.settings());
    let _log = log::start(&folders.logs())?;
    let mut settings = SettingsFile::open(folders.settings())?;
    if updates::install_waiting(&folders, &settings.settings(), &call) {
        return Ok(());
    }
    let is_safe = reports.crashes_in_a_row()
        && serenade_win::ask(brand::NAME, &texts::safe_start_question(brand::NAME));
    if is_safe {
        settings.save(&settings.settings().with_usual_look())?;
    }
    let memory = WindowMemory::read(&folders.window());
    let ready = thread::spawn({
        let (folders, settings) = (folders.clone(), settings.settings());
        move || prepare(folders, &settings, is_safe)
    });
    let failure = Rc::new(RefCell::new(None));
    let failed = failure.clone();
    let is_quiet = call == Call::StayInTray && settings.settings().is_set_up;
    let windowing = if is_quiet {
        WindowingRequest::Headless
    } else {
        WindowingRequest::Windowed(GraphicalEnvironment::detect())
    };
    let app = gpui_kit::application().with_windowing(windowing);
    app.with_assets(Assets).run(move |cx| {
        gpui_kit::init(cx);
        if let Err(error) = cx.text_system().add_fonts(vec![FONT_FILE.into()]) {
            tracing::warn!(%error, "the app's font cannot be used");
        }
        keys::bind(cx);
        let ready = ready
            .join()
            .unwrap_or_else(|_| Err("the start crashed".into()));
        let outside = Outside {
            call,
            is_quiet,
            requests: (tell, told),
        };
        let opened = ready.and_then(|ready| open(settings, memory, ready, outside, cx));
        match opened {
            Ok(window) => cx
                .spawn(async move |cx| {
                    if let Err(error) = window.await {
                        cx.update(|cx| give_up(error, &failed, cx));
                    }
                })
                .detach(),
            Err(error) => give_up(error, &failed, cx),
        }
    });
    failure.take().map_or(Ok(()), Err)
}

fn give_up(error: Failure, failure: &RefCell<Option<Failure>>, cx: &mut App) {
    failure.replace(Some(error));
    cx.quit();
}

/// Says in a plain window of Windows why the app did not start.
pub fn tell_failure(error: &dyn Error) {
    let folder = find_folders().map(|folders| folders.logs().display().to_string());
    let why = error.to_string();
    let text = texts::start_failed(brand::NAME, folder.unwrap_or_default(), why);
    serenade_win::tell(brand::NAME, &text);
}

#[cfg(not(feature = "workbench"))]
fn find_folders() -> Option<Folders> {
    Folders::find()
}

#[cfg(feature = "workbench")]
fn find_folders() -> Option<Folders> {
    crate::workbench::folders().or_else(Folders::find)
}

fn prepare(folders: Folders, settings: &Settings, is_safe: bool) -> Result<Ready, Failure> {
    let runtime = Runtime::new()?;
    let net = {
        let _inside = runtime.enter();
        Net::new()?
    };
    let tube = Arc::new(Tube::new(net.clone(), Place::default(), None));
    tube.be_private(settings.is_private);
    let (store, recovery) = Store::open(&folders.database())?;
    if is_safe {
        store.save_queue(SavedQueue::default());
    }
    store.be_private(settings.is_private);
    let secrets = Secrets::new(folders.secrets());
    let was_moved = secrets.is_from_elsewhere(SONG_KEY);
    let solver = Arc::new(SolverKeeper::new(net.clone(), folders.solver()));
    let opening = Accounts::open(tube.clone(), store.clone(), secrets.clone(), solver.clone());
    let (accounts, news) = runtime.block_on(opening)?;
    let covers = CoverStore::new(folders.covers(), folders.saved_covers());
    covers.be_private(settings.is_private);
    let scrobbler = {
        let _inside = runtime.enter();
        let (keys, pace) = (LastFmKeys::built_in(), ScrobblePace::default());
        Scrobbler::open(net.clone(), store.clone(), secrets.clone(), keys, pace)
    };
    scrobbler.be_private(settings.is_private);
    let sources = Sources {
        net,
        tube,
        store,
        secrets,
        solver,
        covers: Arc::new(covers),
        accounts,
        scrobbler,
        start_helper: helper_beside_this_app(folders.data().to_owned()),
    };
    Ok(Ready {
        runtime,
        stage: Stage {
            folders,
            sources,
            has_official_player: !is_safe,
        },
        news,
        was_damaged: recovery.is_some(),
        was_moved,
    })
}

fn open(
    settings: SettingsFile,
    memory: WindowMemory,
    ready: Ready,
    outside: Outside,
    cx: &mut App,
) -> Result<Task<Result<(), Failure>>, Failure> {
    let chosen = settings.settings();
    let Ready {
        runtime,
        stage,
        news,
        was_damaged,
        was_moved,
    } = ready;
    let Stage {
        folders, sources, ..
    } = &stage;
    let work = runtime.handle();
    let (tube, store) = (sources.tube.clone(), sources.store.clone());
    let (accounts, covers) = (sources.accounts.clone(), sources.covers.clone());
    let catalogue = Arc::new(Online::new(work.clone(), tube.clone(), accounts, covers));
    #[cfg(feature = "workbench")]
    let catalogue = Arc::new(crate::workbench::Stage(catalogue));
    Look::start(
        Wishes {
            choice: chosen.theme,
            colours: chosen.colours,
            tint_percent: chosen.tint_percent,
            interface_size: chosen.interface_size,
            file_name: None,
            file: None,
            hues: memory.hues,
            windows: WindowsLook::ask(cx),
            growth: 1.0,
        },
        cx,
    );
    cx.set_app_identity(brand::APP_USER_MODEL_ID, brand::NAME);
    let start_entry = StartEntry::of_this_program();
    if let Some(entry) = &start_entry {
        entry.follow_program();
    }
    let had_broken_settings = settings.was_broken;
    let songbook = OnlineSongbook::new(work.clone(), LyricsFinder::new(tube, store.clone()));
    #[cfg(feature = "workbench")]
    let songbook = crate::workbench::Prompter(songbook);
    Desk::set_up(
        Backstage {
            catalogue,
            store: Some(store),
            settings,
            folders: Shown {
                themes: Some(folders.themes()),
                logs: Some(folders.logs()),
                crashes: Some(Reports::in_folder(folders.crashes())),
                window: Some(folders.window()),
            },
            songbook: Box::new(songbook),
            reception: sources.reception(work.clone(), news),
            lines: sources.lines(work),
            courier: Box::new(OnlineCourier::new(
                work.clone(),
                courier_line(sources, folders),
            )),
            arrangement: Arrangement::new(memory.panel(), memory.mini_place),
            start_entry,
        },
        cx,
    );
    Desk::use_theme_file(cx);
    #[cfg(feature = "workbench")]
    crate::workbench::start(cx);
    if chosen.is_set_up {
        router::open(Route::Home, cx);
    }
    if let Call::Open(address) = outside.call {
        let _ = outside.requests.0.send(Request::Open(address));
    }
    main_window::watch(cx);
    let outside_is_quiet = outside.is_quiet;
    let window = if outside_is_quiet {
        Desk::arrange(cx, |arrangement| arrangement.presence = Presence::Hidden);
        Task::ready(Ok(()))
    } else {
        main_window::open(cx)
    };
    let system = System::start(outside.requests, cx);
    cx.on_app_quit(move |cx| {
        system.update(cx, |system, _| system.close());
        async {}
    })
    .detach();
    hold_shortcuts(cx);
    crash_report::offer_unread(cx);
    if had_broken_settings {
        Notice::problem(texts::settings_were_broken()).show(cx);
    }
    if was_damaged {
        Notice::problem(texts::database_was_damaged()).show(cx);
    }
    if was_moved {
        Notice::problem(texts::came_from_another_pc(brand::NAME)).show(cx);
    }
    if !outside_is_quiet {
        connections::offer_discord(cx);
    }
    start_music(stage, runtime, cx);
    Ok(window)
}

impl Sources {
    fn reception(&self, work: Handle, news: UnboundedReceiver<AccountNews>) -> Reception {
        Reception {
            registry: Arc::new(OnlineRegistry {
                runtime: work,
                tube: self.tube.clone(),
                accounts: self.accounts.clone(),
                scrobbler: self.scrobbler.clone(),
                store: self.store.clone(),
                covers: self.covers.clone(),
                start_helper: self.start_helper.clone(),
            }),
            accounts: self.accounts.view(),
            news,
            solver: self.solver.state(),
        }
    }
}

impl Sources {
    fn lines(&self, work: &Handle) -> Lines {
        let (broadcast, heard) = watch::channel(Broadcast::default());
        let (choice, chosen) = watch::channel(DiscordChoice::default());
        let (door, wanted) = watch::channel(None);
        let discord = discord().open(work, heard.clone(), chosen);
        let LocalConnection { state, commands } = LocalConnection::open(work, heard, wanted);
        Lines {
            exchange: Box::new(OnlineExchange {
                runtime: work.clone(),
                scrobbler: self.scrobbler.clone(),
                secrets: self.secrets.clone(),
            }),
            accounts: self.scrobbler.view(),
            discord,
            local: state,
            commands,
            broadcast,
            choice,
            door,
        }
    }
}

#[cfg(not(feature = "workbench"))]
fn discord() -> DiscordLine {
    DiscordLine::to(brand::DISCORD_APPLICATION)
}

#[cfg(feature = "workbench")]
fn discord() -> DiscordLine {
    crate::workbench::discord().unwrap_or_else(|| DiscordLine::to(brand::DISCORD_APPLICATION))
}

#[cfg(feature = "test-update")]
fn courier_line(_: &Sources, folders: &Folders) -> Updates {
    updates::updates_from_this_pc(folders)
}

#[cfg(not(feature = "test-update"))]
fn courier_line(sources: &Sources, folders: &Folders) -> Updates {
    Updates::new(sources.net.clone(), folders.updates(), updates::keys())
}

fn hold_shortcuts(cx: &mut App) {
    match WindowsKeyboard::new() {
        Ok(keyboard) => {
            let shortcuts = Desk::of(cx).shortcuts.clone();
            shortcuts.update(cx, |shortcuts, cx| {
                shortcuts.listen(cx);
                shortcuts.start(Box::new(keyboard), cx);
            });
        }
        Err(error) => tracing::warn!(%error, "no shortcuts in other programs"),
    }
}

fn start_music(stage: Stage, runtime: Runtime, cx: &mut App) {
    let music = cx.new(|_| Running {
        stage,
        runtime: Some(runtime),
        player: None,
        saver: None,
        has_crashed: false,
        following: None,
    });
    cx.on_app_quit({
        let music = music.clone();
        move |cx| music.update(cx, |music, cx| music.close(cx))
    })
    .detach();
    music.update(cx, |music, cx| music.begin(cx));
}

#[derive(Clone)]
struct Stage {
    folders: Folders,
    sources: Sources,
    has_official_player: bool,
}

struct Running {
    stage: Stage,
    runtime: Option<Runtime>,
    player: Option<Player>,
    saver: Option<Saver>,
    has_crashed: bool,
    following: Option<Task<()>>,
}

impl Running {
    fn begin(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let settings = Desk::of(cx).preferences.read(cx).settings().in_force();
        let (stage, work) = (self.stage.clone(), runtime.handle().clone());
        let (player, saver) = (self.player.take(), self.saver.take());
        let (tell, told) = oneshot::channel();
        runtime.spawn(async move {
            close_music(player, saver).await;
            let _ = tell.send(make_music(stage, settings, work).await);
        });
        self.following = Some(cx.spawn(async move |running, cx| {
            let started = told.await.unwrap_or_else(|_| Err("it crashed".into()));
            let connected = running.update(cx, |running, cx| match started {
                Ok(music) => Some(running.connect(music, cx)),
                Err(error) => {
                    tracing::error!(%error, "the player cannot start");
                    Notice::problem(texts::player_cannot_start()).show(cx);
                    None
                }
            });
            if let Ok(Some(ending)) = connected {
                ending.await;
                let _ = running.update(cx, Self::recover);
            }
        }));
    }

    fn connect(
        &mut self,
        music: Music,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = ()> + use<> {
        let Music {
            player,
            saver,
            messages,
            songs,
        } = music;
        let remote = Remote::to(&player, messages);
        let line = SaverLine::to(&saver);
        let (playing, saving) = (player.view(), saver.view());
        self.player = Some(player);
        self.saver = Some(saver);
        Desk::use_songs(songs, cx);
        let desk = Desk::of(cx);
        let (shown, downloads) = (desk.playing.clone(), desk.downloads.clone());
        shown.update(cx, |playing, cx| playing.connect(remote, cx));
        downloads.update(cx, |downloads, cx| downloads.connect(line, cx));
        if self.has_crashed {
            crash_report::with_newest(Notice::problem(texts::player_crashed()), cx).show(cx);
        }
        async move {
            tokio::select! {
                () = ended(playing) => {}
                () = ended(saving) => {}
            }
        }
    }

    fn recover(&mut self, cx: &mut Context<Self>) {
        let playing = Desk::of(cx).playing.clone();
        playing.update(cx, |playing, cx| playing.disconnect(cx));
        if self.has_crashed {
            let notice = Notice::problem(texts::player_crashed_again(brand::NAME));
            crash_report::with_newest(notice, cx).staying().show(cx);
            return;
        }
        self.has_crashed = true;
        self.begin(cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.following = None;
        let preferences = Desk::of(cx).preferences.clone();
        preferences.update(cx, |preferences, _| preferences.save_now());
        let (player, saver) = (self.player.take(), self.saver.take());
        let runtime = self.runtime.take();
        let accounts = self.stage.sources.accounts.clone();
        cx.background_spawn(async move {
            let Some(runtime) = runtime else {
                return;
            };
            runtime.block_on(close_music(player, saver));
            accounts.close();
            runtime.shutdown_background();
        })
    }
}

async fn close_music(player: Option<Player>, saver: Option<Saver>) {
    if let Some(saver) = saver {
        saver.close().await;
    }
    if let Some(player) = player {
        player.close().await;
    }
}

async fn ended<T>(mut view: watch::Receiver<T>) {
    while view.changed().await.is_ok() {}
}

async fn make_music(stage: Stage, settings: Settings, work: Handle) -> Result<Music, Failure> {
    let Stage {
        folders,
        sources,
        has_official_player,
    } = stage;
    let Sources {
        net,
        tube,
        store,
        secrets,
        solver,
        covers,
        accounts,
        scrobbler,
        start_helper,
    } = sources;
    let key = secrets.key(SONG_KEY)?;
    let songs = SongStore::open(folders.audio(), &key, store.clone(), settings.song_cache_mb)?;
    let provider = Resolver::new(tube.clone(), store.clone(), songs.clone(), solver);
    #[cfg(feature = "workbench")]
    let provider = crate::workbench::Understudy(provider);
    let provider = Arc::new(provider);
    let reporter = scrobbler;
    #[cfg(feature = "workbench")]
    let reporter = crate::workbench::Fuse(reporter);
    let shelves = OnlineShelves {
        tube,
        accounts: accounts.clone(),
        covers,
    };
    let to_save = SaverParts {
        provider: provider.clone(),
        shelves: Arc::new(shelves),
        downloads: Downloads::new(net.clone()),
        store: store.clone(),
        songs: songs.clone(),
        settings: settings.clone(),
        network: Arc::new(windows_network),
    };
    let feed = Feed::new(net.clone(), folders.rules(), Keys::built_in());
    let sponsorblock = Arc::new(SponsorBlock::new(net.clone()));
    let devices = |notice| WindowsDevices::new(notice).expect("Windows lists its sound devices");
    let (engine, events) = Engine::start(net, songs.clone(), work, devices)?;
    let parts = Parts {
        provider,
        engine,
        events,
        store,
        songs: songs.clone(),
        settings,
        feed: Some(Arc::new(feed)),
        network: Arc::new(windows_network),
        listener: Arc::new(accounts),
        reporter: Arc::new(reporter),
        start_helper: if has_official_player {
            start_helper
        } else {
            Arc::new(|| Err(io::ErrorKind::Unsupported.into()))
        },
        parts_without_music: Arc::new(move |video| {
            let sponsorblock = sponsorblock.clone();
            Box::pin(async move { sponsorblock.parts_without_music(&video).await.ok() })
        }),
        consent_title: texts::consent_title(brand::NAME).to_string(),
    };
    let (player, messages) = Player::start(parts).await?;
    let saver = Saver::start(to_save, &player).await;
    Ok(Music {
        player,
        saver,
        messages,
        songs,
    })
}
