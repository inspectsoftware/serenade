use std::{path::PathBuf, sync::Arc};

use gpui_kit::{App, AppContext, Entity, FocusHandle, Global, Window};
use serenade_core::{VideoId, catalogue::Song, settings::Settings};
use serenade_player::{Command, Message, Order};
use serenade_store::{SettingsFile, SongStore, Store};

use crate::{
    arrangement::{Arrangement, Side},
    catalogue::Catalogue,
    connections::{Connections, Lines},
    covers::Covers,
    crash::Reports,
    downloads::{self, Downloads},
    from_youtube::FromYouTube,
    household::{Household, ListenerChanged},
    menus::OpenMenu,
    notices::Notices,
    playing::Playing,
    playing_cover::PlayingCover,
    preferences::Preferences,
    registry::Reception,
    router::{Part, Route, Router},
    singing::Singing,
    songbook::Songbook,
    system::{Shortcuts, StartEntry},
    theme::{Look, ThemeFile},
    updates::{Courier, Updates},
    views::over_video::OverVideo,
};

pub struct Desk {
    pub catalogue: Arc<dyn Catalogue>,
    pub store: Option<Store>,
    pub songs: Option<SongStore>,
    pub folders: Shown,
    pub covers: Entity<Covers>,
    pub household: Entity<Household>,
    pub playing: Entity<Playing>,
    pub playing_cover: Entity<PlayingCover>,
    pub connections: Entity<Connections>,
    pub downloads: Entity<Downloads>,
    pub from_youtube: Entity<FromYouTube>,
    pub preferences: Entity<Preferences>,
    pub notices: Entity<Notices>,
    pub menu: Entity<OpenMenu>,
    pub router: Entity<Router>,
    pub arrangement: Entity<Arrangement>,
    pub singing: Entity<Singing>,
    pub shortcuts: Entity<Shortcuts>,
    pub updates: Entity<Updates>,
    pub over_video: OverVideo,
    pub start_entry: Option<StartEntry>,
    pub rest: FocusHandle,
}

#[derive(Clone, Default)]
pub struct Shown {
    pub themes: Option<PathBuf>,
    pub logs: Option<PathBuf>,
    pub crashes: Option<Reports>,
    pub window: Option<PathBuf>,
}

pub struct Backstage {
    pub catalogue: Arc<dyn Catalogue>,
    pub store: Option<Store>,
    pub settings: SettingsFile,
    pub folders: Shown,
    pub songbook: Box<dyn Songbook>,
    pub reception: Reception,
    pub lines: Lines,
    pub courier: Box<dyn Courier>,
    pub arrangement: Arrangement,
    pub start_entry: Option<StartEntry>,
}

impl Global for Desk {}

impl Desk {
    pub fn of(cx: &App) -> &Self {
        cx.global()
    }

    pub fn set_up(backstage: Backstage, cx: &mut App) {
        let Backstage {
            catalogue,
            store,
            settings,
            folders,
            songbook,
            reception,
            lines,
            courier,
            arrangement,
            start_entry,
        } = backstage;
        let registry = reception.registry.clone();
        let from_youtube = cx.new(|cx| FromYouTube::new(registry, cx));
        let covers = cx.new(|_| Covers::new(catalogue.clone()));
        let household = cx.new(|cx| Household::new(reception, catalogue.clone(), cx));
        let preferences = cx.new(|_| Preferences::new(settings));
        let playing = cx.new(|cx| Playing::new(catalogue.clone(), covers.clone(), cx));
        let playing_cover = cx.new(|cx| PlayingCover::new(&playing, covers.clone(), cx));
        let connections = cx.new(|cx| Connections::new(lines, cx));
        let downloads = cx.new(|_| Downloads::default());
        let notices = cx.new(|_| Notices::default());
        let menu = cx.new(|_| OpenMenu::default());
        let router = cx.new(|_| Router::default());
        let arrangement = cx.new(|_| arrangement);
        let shortcuts = cx.new(|_| Shortcuts::default());
        let updates = cx.new(|cx| Updates::new(courier, cx));
        let singing = cx.new(|cx| {
            Singing::new(
                songbook,
                playing.clone(),
                preferences.clone(),
                arrangement.clone(),
                cx,
            )
        });
        cx.subscribe(&playing, {
            let notices = notices.clone();
            move |_, message, cx| match message {
                Message::OpenLink(link) if link.scheme() == "https" => {
                    cx.open_url(link.as_str());
                }
                other => notices.update(cx, |notices, cx| notices.hear(other, cx)),
            }
        })
        .detach();
        cx.subscribe(&household, |_, _: &ListenerChanged, cx| {
            Self::play(cx, Command::ChangeListener);
            downloads::order(Order::ChangeListener, cx);
            let router = Self::of(cx).router.clone();
            router.update(cx, |router, cx| router.start_over(cx));
        })
        .detach();
        cx.observe(&playing, {
            let (household, preferences) = (household.clone(), preferences.clone());
            let mut asked: Option<VideoId> = None;
            move |playing, cx| {
                let song = playing.read(cx).song().map(|song| song.id.clone());
                if song == asked || preferences.read(cx).settings().is_private {
                    return;
                }
                asked.clone_from(&song);
                if let Some(song) = song {
                    household.read(cx).ask_opinion(&song);
                }
            }
        })
        .detach();
        cx.observe(&preferences, {
            let playing = playing.clone();
            let household = household.clone();
            let mut was_private = preferences.read(cx).settings().is_private;
            move |preferences, cx| {
                let settings = preferences.read(cx).settings().clone();
                if was_private != settings.is_private {
                    was_private = settings.is_private;
                    household.read(cx).registry.be_private(was_private);
                    renew_own_lists(cx);
                }
                let wishes = Look::of(cx).wishes();
                let has_new_look = wishes.choice != settings.theme
                    || wishes.colours != settings.colours
                    || wishes.tint_percent != settings.tint_percent
                    || wishes.interface_size != settings.interface_size
                    || wishes.file_name != settings.theme_file;
                if has_new_look {
                    let file = Desk::of(cx).theme_file(settings.theme_file.as_deref());
                    Look::change(cx, |wishes| {
                        wishes.choice = settings.theme;
                        wishes.colours = settings.colours;
                        wishes.tint_percent = settings.tint_percent;
                        wishes.interface_size = settings.interface_size;
                        wishes.file_name.clone_from(&settings.theme_file);
                        wishes.file = file;
                    });
                }
                let settings = settings.in_force();
                downloads::order(Order::UseSettings(settings.clone()), cx);
                playing.update(cx, |playing, cx| {
                    playing.send(Command::UseSettings(settings), cx);
                });
            }
        })
        .detach();
        cx.set_global(Self {
            catalogue,
            store,
            songs: None,
            folders,
            covers,
            household,
            playing,
            playing_cover,
            connections: connections.clone(),
            downloads,
            from_youtube,
            preferences,
            notices,
            menu,
            router,
            arrangement,
            singing,
            shortcuts,
            updates,
            over_video: OverVideo::default(),
            start_entry,
            rest: cx.focus_handle(),
        });
        connections.update(cx, |connections, cx| connections.listen(cx));
    }

    pub fn theme_file(&self, name: Option<&str>) -> Option<ThemeFile> {
        ThemeFile::open(self.folders.themes.as_deref()?, name?)
    }

    pub fn use_theme_file(cx: &mut App) {
        let desk = Self::of(cx);
        let name = desk.preferences.read(cx).settings().theme_file.clone();
        if let Some(file) = desk.theme_file(name.as_deref()) {
            Look::change(cx, |wishes| {
                wishes.file_name = name;
                wishes.file = Some(file);
            });
        }
    }

    pub fn use_songs(songs: SongStore, cx: &mut App) {
        cx.global_mut::<Self>().songs = Some(songs);
    }

    pub fn play(cx: &mut App, command: Command) {
        let playing = Self::of(cx).playing.clone();
        playing.update(cx, |playing, cx| playing.send(command, cx));
    }

    pub fn change_settings(cx: &mut App, change: impl FnOnce(&mut Settings)) {
        let preferences = Self::of(cx).preferences.clone();
        preferences.update(cx, |preferences, cx| preferences.change(cx, change));
    }

    pub fn watch(song: &Song, cx: &mut App) {
        let playing = Self::of(cx).playing.clone();
        playing.update(cx, |playing, cx| playing.watch(song, cx));
    }

    pub fn rest_focus(window: &mut Window, cx: &mut App) {
        let rest = Self::of(cx).rest.clone();
        window.focus(&rest, cx);
    }

    pub fn arrange(cx: &mut App, change: impl FnOnce(&mut Arrangement)) {
        let arrangement = Self::of(cx).arrangement.clone();
        arrangement.update(cx, |arrangement, cx| {
            change(arrangement);
            cx.notify();
        });
    }

    pub fn toggle_side(side: Side, window: &mut Window, cx: &mut App) {
        Self::arrange(cx, |arrangement| arrangement.toggle(side));
        window.refresh();
    }

    pub fn toggle_now_playing(window: &mut Window, cx: &mut App) {
        Self::arrange(cx, |arrangement| {
            arrangement.fill_window(!arrangement.fills_window());
        });
        window.refresh();
    }
}

fn renew_own_lists(cx: &mut App) {
    cx.defer(|cx| {
        let router = Desk::of(cx).router.clone();
        router.update(cx, |router, cx| {
            router.renew(&Route::Liked, cx);
            router.renew(&Route::Library(Part::History), cx);
        });
    });
}
