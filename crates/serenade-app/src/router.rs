use gpui_kit::{App, AppContext, Context, Entity, EventEmitter};
use serenade_core::{PageId, catalogue::PageLink};
use serenade_innertube::request::catalogue::{
    CHARTS, EXPLORE, HOME, MOODS, NEW_RELEASES, SearchFilter,
};

use crate::{
    desk::Desk,
    views::{page::PageView, settings::SettingsView},
};

const MOST_VISITS: usize = 50;
const MOST_LIVE: usize = 12;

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
    Settings,
}

#[derive(Clone)]
pub enum Shown {
    Page(Entity<PageView>),
    Settings(Entity<SettingsView>),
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
            Self::Page(link) => Some(link.clone()),
            Self::Charts | Self::Search { .. } | Self::Settings => None,
        }
    }
}

impl From<PageLink> for Route {
    fn from(link: PageLink) -> Self {
        let fixed = [Self::Home, Self::Explore, Self::Moods, Self::NewReleases];
        if link.id.as_str() == CHARTS {
            return Self::Charts;
        }
        let same = fixed
            .into_iter()
            .find(|route| route.link().as_ref() == Some(&link));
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

    fn go_to(&mut self, place: usize, cx: &mut Context<Self>) {
        self.now = place;
        let visit = &mut self.visits[place];
        if visit.shown.is_none() {
            visit.shown = Some(match visit.route.clone() {
                Route::Settings => Shown::Settings(cx.new(SettingsView::new)),
                route => Shown::Page(cx.new(|cx| PageView::new(route, cx))),
            });
        }
        self.let_go_of_far_views();
        cx.emit(Moved);
        cx.notify();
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
