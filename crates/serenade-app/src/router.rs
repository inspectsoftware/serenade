use gpui_kit::{App, AppContext, Context, Entity, EventEmitter};
use serenade_core::{PageId, catalogue::PageLink};
use serenade_innertube::request::catalogue::{
    CHARTS, EXPLORE, FOLLOWED, HISTORY, HOME, MOODS, NEW_RELEASES, OWN_ALBUMS, OWN_ARTISTS,
    OWN_PLAYLISTS, OWN_PODCASTS, OWN_SONGS, SearchFilter, UPLOADED_ALBUMS, UPLOADED_ARTISTS,
    UPLOADED_SONGS,
};

use crate::{
    desk::Desk,
    views::{page::PageView, settings::SettingsView, sign_in::SignInView},
};

const MOST_VISITS: usize = 50;
const MOST_LIVE: usize = 8;

pub const LIKED: &str = "VLLM";

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Home,
    Explore,
    Charts,
    Moods,
    NewReleases,
    Page(PageLink),
    Search {
        text: String,
        filter: Option<SearchFilter>,
    },
    Library(Part),
    Liked,
    Downloads,
    SavedFromYouTube,
    SignIn,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Playlists,
    Songs,
    Albums,
    Artists,
    Following,
    Podcasts,
    UploadedSongs,
    UploadedAlbums,
    UploadedArtists,
    History,
}

#[derive(Clone)]
pub enum Shown {
    Page(Entity<PageView>),
    Settings(Entity<SettingsView>),
    SignIn(Entity<SignInView>),
}

struct Visit {
    route: Route,
    shown: Option<Shown>,
}

#[derive(Default)]
pub struct Router {
    visits: Vec<Visit>,
    now: usize,
}

pub struct Moved;

impl EventEmitter<Moved> for Router {}

impl Part {
    pub const ALL: [Self; 10] = [
        Self::Playlists,
        Self::Songs,
        Self::Albums,
        Self::Artists,
        Self::Following,
        Self::Podcasts,
        Self::History,
        Self::UploadedSongs,
        Self::UploadedAlbums,
        Self::UploadedArtists,
    ];

    fn page(self) -> &'static str {
        match self {
            Self::Playlists => OWN_PLAYLISTS,
            Self::Songs => OWN_SONGS,
            Self::Albums => OWN_ALBUMS,
            Self::Artists => OWN_ARTISTS,
            Self::Following => FOLLOWED,
            Self::Podcasts => OWN_PODCASTS,
            Self::UploadedSongs => UPLOADED_SONGS,
            Self::UploadedAlbums => UPLOADED_ALBUMS,
            Self::UploadedArtists => UPLOADED_ARTISTS,
            Self::History => HISTORY,
        }
    }
}

impl Route {
    pub fn link(&self) -> Option<PageLink> {
        let fixed = |name| {
            Some(PageLink {
                id: PageId::fixed(name),
                params: None,
            })
        };
        match self {
            Self::Home => fixed(HOME),
            Self::Explore => fixed(EXPLORE),
            Self::Moods => fixed(MOODS),
            Self::NewReleases => fixed(NEW_RELEASES),
            Self::Library(part) => fixed(part.page()),
            Self::Liked => fixed(LIKED),
            Self::Page(link) => Some(link.clone()),
            Self::Charts
            | Self::Search { .. }
            | Self::Downloads
            | Self::SavedFromYouTube
            | Self::SignIn
            | Self::Settings => None,
        }
    }
}

impl Route {
    fn is_same_place(&self, other: &Self) -> bool {
        let page = |route: &Self| route.link().map(|link| link.id);
        self == other || page(self).is_some_and(|here| page(other) == Some(here))
    }
}

impl From<PageLink> for Route {
    fn from(link: PageLink) -> Self {
        let fixed = [
            Self::Home,
            Self::Explore,
            Self::Moods,
            Self::NewReleases,
            Self::Liked,
        ];
        let parts = Part::ALL.into_iter().map(Self::Library);
        let mut fixed = fixed.into_iter().chain(parts);
        if link.id.as_str() == CHARTS {
            return Self::Charts;
        }
        let same = fixed.find(|route| route.link().as_ref() == Some(&link));
        same.unwrap_or(Self::Page(link))
    }
}

impl Router {
    pub fn open(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.route() == Some(&route) {
            if let Some(Shown::Page(page)) = self.shown() {
                page.update(cx, PageView::load_again);
            }
            return;
        }
        self.visits.truncate(self.now + 1);
        self.visits.push(Visit { route, shown: None });
        let too_many = self.visits.len().saturating_sub(MOST_VISITS);
        self.visits.drain(..too_many);
        self.go_to(self.visits.len() - 1, cx);
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.can_go_back() {
            self.go_to(self.now - 1, cx);
        }
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if self.can_go_forward() {
            self.go_to(self.now + 1, cx);
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.now > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.now + 1 < self.visits.len()
    }

    pub fn route(&self) -> Option<&Route> {
        self.visits.get(self.now).map(|visit| &visit.route)
    }

    pub fn shown(&self) -> Option<Shown> {
        self.visits.get(self.now)?.shown.clone()
    }

    /// Someone else listens now, so no page shows the right things any more.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.build_again(|visit| matches!(visit.shown, Some(Shown::Page(_))), cx);
    }

    pub fn renew(&mut self, route: &Route, cx: &mut Context<Self>) {
        self.build_again(|visit| visit.route.is_same_place(route), cx);
    }

    fn build_again(&mut self, is_old: impl Fn(&Visit) -> bool, cx: &mut Context<Self>) {
        for visit in &mut self.visits {
            if is_old(visit) {
                visit.shown = None;
            }
        }
        self.build_view(cx);
        cx.notify();
    }

    pub fn leave(&mut self, route: &Route, cx: &mut Context<Self>) {
        if self.route().is_none_or(|now| !now.is_same_place(route)) {
            return;
        }
        if self.can_go_back() {
            self.back(cx);
        } else {
            self.open(Route::Home, cx);
        }
    }

    fn go_to(&mut self, place: usize, cx: &mut Context<Self>) {
        self.now = place;
        self.build_view(cx);
        self.let_go_of_far_views();
        cx.emit(Moved);
        cx.notify();
    }

    fn build_view(&mut self, cx: &mut Context<Self>) {
        let Some(visit) = self.visits.get_mut(self.now) else {
            return;
        };
        if visit.shown.is_none() {
            visit.shown = Some(match visit.route.clone() {
                Route::Settings => Shown::Settings(cx.new(SettingsView::new)),
                Route::SignIn => Shown::SignIn(cx.new(SignInView::new)),
                route => Shown::Page(cx.new(|cx| PageView::new(route, cx))),
            });
        }
    }

    fn let_go_of_far_views(&mut self) {
        let mut live: Vec<_> = (0..self.visits.len())
            .filter(|place| self.visits[*place].shown.is_some())
            .collect();
        live.sort_by_key(|place| place.abs_diff(self.now));
        for place in live.into_iter().skip(MOST_LIVE) {
            self.visits[place].shown = None;
        }
    }
}

pub fn open(route: impl Into<Route>, cx: &mut App) {
    let route = route.into();
    cx.defer(move |cx| {
        let router = Desk::of(cx).router.clone();
        router.update(cx, |router, cx| router.open(route, cx));
    });
}
