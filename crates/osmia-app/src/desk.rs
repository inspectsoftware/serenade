use std::{path::PathBuf, sync::Arc};

use gpui_kit::{App, AppContext, Entity, FocusHandle, Global, Window};
use osmia_player::Command;
use osmia_store::{SettingsFile, SongStore, Store};

use crate::{
    catalogue::Catalogue,
    covers::Covers,
    menus::OpenMenu,
    notices::Notices,
    playing::Playing,
    preferences::Preferences,
    router::Router,
    theme::{Look, ThemeFile},
};

pub struct Desk {
    pub catalogue: Arc<dyn Catalogue>,
    pub store: Option<Store>,
    pub songs: Option<SongStore>,
    pub folders: Shown,
    pub covers: Entity<Covers>,
    pub playing: Entity<Playing>,
    pub preferences: Entity<Preferences>,
    pub notices: Entity<Notices>,
    pub menu: Entity<OpenMenu>,
    pub router: Entity<Router>,
    pub panel: Entity<Panel>,
    pub rest: FocusHandle,
}

#[derive(Clone, Default)]
pub struct Shown {
    pub themes: Option<PathBuf>,
    pub logs: Option<PathBuf>,
}

pub struct Panel {
    pub is_open: bool,
}

pub struct Backstage {
    pub catalogue: Arc<dyn Catalogue>,
    pub store: Option<Store>,
    pub settings: SettingsFile,
    pub folders: Shown,
    pub has_open_panel: bool,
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
            has_open_panel,
        } = backstage;
        let covers = cx.new(|_| Covers::new(catalogue.clone()));
        let preferences = cx.new(|_| Preferences::new(settings));
        let playing = cx.new(|cx| Playing::new(catalogue.clone(), covers.clone(), cx));
        let notices = cx.new(|_| Notices::default());
        let menu = cx.new(|_| OpenMenu::default());
        let router = cx.new(|_| Router::default());
        let panel = cx.new(|_| Panel {
            is_open: has_open_panel,
        });
        cx.subscribe(&playing, {
            let notices = notices.clone();
            move |_, message, cx| notices.update(cx, |notices, cx| notices.hear(message, cx))
        })
        .detach();
        cx.observe(&preferences, {
            let playing = playing.clone();
            move |preferences, cx| {
                let settings = preferences.read(cx).settings().clone();
                let wishes = Look::of(cx).wishes();
                let has_new_look = wishes.choice != settings.theme
                    || wishes.tint_percent != settings.tint_percent
                    || wishes.file_name != settings.theme_file;
                if has_new_look {
                    let file = Desk::of(cx).theme_file(settings.theme_file.as_deref());
                    Look::change(cx, |wishes| {
                        wishes.choice = settings.theme;
                        wishes.tint_percent = settings.tint_percent;
                        wishes.file_name.clone_from(&settings.theme_file);
                        wishes.file = file;
                    });
                }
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
            playing,
            preferences,
            notices,
            menu,
            router,
            panel,
            rest: cx.focus_handle(),
        });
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

    pub fn rest_focus(window: &mut Window, cx: &mut App) {
        let rest = Self::of(cx).rest.clone();
        window.focus(&rest, cx);
    }

    pub fn toggle_panel(window: &mut Window, cx: &mut App) {
        let panel = Self::of(cx).panel.clone();
        panel.update(cx, |panel, cx| {
            panel.is_open = !panel.is_open;
            cx.notify();
        });
        window.refresh();
    }
}
