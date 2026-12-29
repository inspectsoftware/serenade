use std::{sync::Arc, thread};

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, Pixels, Task, WindowOptions, component::TitleBar, px,
    size,
};
use serenade_audio::{Downloads, Engine, WindowsDevices};
use serenade_core::{
    brand,
    broadcast::Broadcast,
    log,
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
    ScrobblePace, Scrobbler, SponsorBlock,
};
use serenade_store::{CoverStore, Folders, Secrets, SettingsFile, SongStore, Store};
use serenade_win::WindowId;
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
    connections::{Lines, OnlineExchange},
    desk::{Backstage, Desk, Shown},
    downloads::SaverLine,
    frame::SMALLEST_WINDOW,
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
    views::shell::Shell,
    window_memory::WindowMemory,
};

type Failure = Box<dyn std::error::Error + Send + Sync>;

struct Ready {
    runtime: Runtime,
    sources: Sources,
    news: UnboundedReceiver<AccountNews>,
    was_damaged: bool,
}

struct Outside {
    call: Call,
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
    let _log = log::start(&folders.logs())?;
    let settings = SettingsFile::open(folders.settings())?;
    let memory = WindowMemory::read(&folders.window());
    let ready = thread::spawn({
        let (folders, settings) = (folders.clone(), settings.settings());
        move || prepare(&folders, &settings)
    });
    gpui_kit::application().with_assets(Assets).run(move |cx| {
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
            requests: (tell, told),
        };
        let opened = ready.and_then(|ready| open(folders, settings, memory, ready, outside, cx));
        if let Err(error) = opened {
            tracing::error!(%error, "the app cannot start");
            cx.quit();
        }
    });
    Ok(())
}

#[cfg(not(feature = "workbench"))]
fn find_folders() -> Option<Folders> {
    Folders::find()
}

#[cfg(feature = "workbench")]
fn find_folders() -> Option<Folders> {
    crate::workbench::folders().or_else(Folders::find)
}

fn prepare(folders: &Folders, settings: &Settings) -> Result<Ready, Failure> {
    let runtime = Runtime::new()?;
    let net = {
        let _inside = runtime.enter();
        Net::new()?
    };
    let tube = Arc::new(Tube::new(net.clone(), Place::default(), None));
    tube.be_private(settings.is_private);
    let (store, recovery) = Store::open(&folders.database())?;
    store.be_private(settings.is_private);
    let secrets = Secrets::new(folders.secrets());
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
    Ok(Ready {
        runtime,
        sources: Sources {
            net,
            tube,
            store,
            secrets,
            solver,
            covers: Arc::new(covers),
            accounts,
            scrobbler,
            start_helper: helper_beside_this_app(folders.data().to_owned()),
        },
        news,
        was_damaged: recovery.is_some(),
    })
}

fn open(
    folders: Folders,
    settings: SettingsFile,
    memory: WindowMemory,
    ready: Ready,
    outside: Outside,
    cx: &mut App,
) -> Result<(), Failure> {
    let chosen = settings.settings();
    let Ready {
        runtime,
        sources,
        news,
        was_damaged,
    } = ready;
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
            file_name: None,
            file: None,
            hues: memory.hues,
            windows: WindowsLook::ask(cx),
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
                window: Some(folders.window()),
            },
            songbook: Box::new(songbook),
            reception: sources.reception(work.clone(), news),
            lines: sources.lines(work),
            arrangement: Arrangement::new(memory.side, memory.mini_place),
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
    let is_quiet = outside.call == Call::StayInTray && chosen.is_set_up;
    if let Call::Open(address) = outside.call {
        let _ = outside.requests.0.send(Request::Open(address));
    }
    show_window(memory, is_quiet, outside.requests, cx);
    hold_shortcuts(cx);
    if had_broken_settings {
        Notice::problem(texts::settings_were_broken()).show(cx);
    }
    if was_damaged {
        Notice::problem(texts::database_was_damaged()).show(cx);
    }
    start_music(folders, chosen.in_force(), sources, runtime, cx);
    Ok(())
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
        let discord = discord().map(|line| line.open(work, heard.clone(), chosen));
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
fn discord() -> Option<DiscordLine> {
    brand::DISCORD_APPLICATION.map(DiscordLine::to)
}

#[cfg(feature = "workbench")]
fn discord() -> Option<DiscordLine> {
    crate::workbench::discord().or(brand::DISCORD_APPLICATION.map(DiscordLine::to))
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

fn show_window(
    memory: WindowMemory,
    is_quiet: bool,
    requests: (UnboundedSender<Request>, UnboundedReceiver<Request>),
    cx: &mut App,
) {
    let screens: Vec<Bounds<Pixels>> = cx
        .displays()
        .iter()
        .map(|screen| screen.visible_bounds())
        .collect();
    let main = cx.primary_display().map_or_else(
        || Bounds::new(Default::default(), size(px(1920.0), px(1040.0))),
        |screen| screen.visible_bounds(),
    );
    let options = WindowOptions {
        window_bounds: Some(memory.bounds(&screens, main)),
        window_min_size: Some(size(px(SMALLEST_WINDOW[0]), px(SMALLEST_WINDOW[1]))),
        focus: !cfg!(feature = "workbench"),
        show: !is_quiet,
        #[cfg(feature = "workbench")]
        inactive_frame_interval: None,
        app_id: Some(serenade_core::brand::APP_USER_MODEL_ID.to_owned()),
        ..TitleBar::window_options()
    };
    if is_quiet {
        Desk::arrange(cx, |arrangement| arrangement.presence = Presence::NotYet);
    }
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(serenade_core::brand::NAME);
        window.on_window_should_close(cx, |window, cx| main_window::may_close(window, cx));
        if let Some(window) = WindowId::of(window) {
            let system = System::start(window, requests, cx);
            cx.on_app_quit(move |cx| {
                system.update(cx, |system, _| system.close());
                main_window::remember_at_the_end(cx);
                async {}
            })
            .detach();
        }
        #[cfg(feature = "workbench")]
        crate::workbench::tell_when_ready(window);
        cx.new(|cx| Shell::new(window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opening.await {
            tracing::error!(%error, "the window cannot open");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

fn start_music(
    folders: Folders,
    settings: Settings,
    sources: Sources,
    runtime: Runtime,
    cx: &mut App,
) {
    let (tell, told) = oneshot::channel();
    let accounts = sources.accounts.clone();
    let work = runtime.handle().clone();
    runtime.spawn(async move {
        let _ = tell.send(make_music(folders, settings, sources, work).await);
    });
    let music: Entity<Running> = cx.new(|_| Running {
        runtime: Some(runtime),
        player: None,
        saver: None,
        accounts,
    });
    cx.on_app_quit({
        let music = music.clone();
        move |cx| music.update(cx, |music, cx| music.close(cx))
    })
    .detach();
    cx.spawn(async move |cx| {
        let started = told.await.unwrap_or_else(|_| Err("it crashed".into()));
        cx.update(|cx| match started {
            Ok(Music {
                player,
                saver,
                messages,
                songs,
            }) => {
                let remote = Remote::to(&player, messages);
                let line = SaverLine::to(&saver);
                music.update(cx, |music, _| {
                    music.player = Some(player);
                    music.saver = Some(saver);
                });
                Desk::use_songs(songs, cx);
                let desk = Desk::of(cx);
                let (playing, downloads) = (desk.playing.clone(), desk.downloads.clone());
                playing.update(cx, |playing, cx| playing.connect(remote, cx));
                downloads.update(cx, |downloads, cx| downloads.connect(line, cx));
            }
            Err(error) => {
                tracing::error!(%error, "the player cannot start");
                Notice::problem(texts::player_cannot_start()).show(cx);
            }
        });
    })
    .detach();
}

struct Running {
    runtime: Option<Runtime>,
    player: Option<Player>,
    saver: Option<Saver>,
    accounts: Accounts,
}

impl Running {
    fn close(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let preferences = Desk::of(cx).preferences.clone();
        preferences.update(cx, |preferences, _| preferences.save_now());
        let (runtime, player) = (self.runtime.take(), self.player.take());
        let saver = self.saver.take();
        let accounts = self.accounts.clone();
        cx.background_spawn(async move {
            let Some(runtime) = runtime else {
                return;
            };
            if let Some(saver) = saver {
                runtime.block_on(saver.close());
            }
            if let Some(player) = player {
                runtime.block_on(player.close());
            }
            accounts.close();
            runtime.shutdown_background();
        })
    }
}

async fn make_music(
    folders: Folders,
    settings: Settings,
    sources: Sources,
    work: Handle,
) -> Result<Music, Failure> {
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
    let key = secrets.key("audio")?;
    let songs = SongStore::open(folders.audio(), &key, store.clone(), settings.song_cache_mb)?;
    let provider = Resolver::new(tube.clone(), store.clone(), songs.clone(), solver);
    #[cfg(feature = "workbench")]
    let provider = crate::workbench::Understudy(provider);
    let provider = Arc::new(provider);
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
        reporter: Arc::new(scrobbler),
        start_helper,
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
