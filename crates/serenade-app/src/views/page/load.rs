use gpui_kit::Context;
use jiff::ZonedDateTime;
use serenade_core::{
    account::AccountId,
    catalogue::{Continuation, Found, Header, Item, Page, Shelf},
};
use serenade_innertube::request::catalogue::SearchFilter;

use super::{
    Content, PageView, SHAPES_AFTER, State,
    content::{Sort, list_kind},
    library::{days_of, own_page, plain_header, shelf_of},
};
use crate::{
    catalogue::{Answer, Trouble},
    desk::Desk,
    downloads,
    household::{self, is_liked_music},
    notices::Notice,
    playing::describe,
    router::{self, Part, Route},
    texts,
};

const HOME: &str = "home";

enum Next {
    ItemsOf(usize, Continuation),
    Sections(Continuation),
}

enum More {
    Items(usize, Vec<Shelf>),
    Sections(Box<Content>),
}

impl PageView {
    pub fn load_again(&mut self, cx: &mut Context<Self>) {
        let top = gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0));
        if self.scroll.base_handle().offset().y < top.y {
            self.scroll.base_handle().set_offset(top);
            cx.notify();
        } else if self.loading.is_none() {
            self.load(cx);
        }
    }

    pub(super) fn start_over(&mut self, cx: &mut Context<Self>) {
        self.state = State::Loading { is_slow: false };
        let covers = Desk::of(cx).covers.clone();
        covers.update(cx, |covers, cx| covers.try_missing_again(cx));
        self.load(cx);
        cx.notify();
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        self.adding = None;
        self.trouble_with_more = None;
        self.sort_when_complete = None;
        self.shows_details = false;
        self.is_offline = false;
        if self.route == Route::Downloads {
            return self.show_downloads(cx);
        }
        if self.route == Route::SavedFromYouTube {
            return self.show_saved_videos(cx);
        }
        if self.content().is_none()
            && let Some(copy) = self.saved_copy(cx)
        {
            self.show(copy, cx);
        }
        self.ask_youtube(cx);
        let answer = self.ask(cx);
        let kept = (self.is_plain_home() && self.content().is_none())
            .then(|| Desk::of(cx).store.clone())
            .flatten();
        let listener = listener(cx);
        self.loading = Some(cx.spawn(async move |page, cx| {
            if let Some(store) = kept
                && let Ok(Some(kept)) = store.kept_page(listener, HOME).await
            {
                let shown = page.update(cx, |page, cx| {
                    page.show(Content::from_page(kept.page, None), cx);
                });
                if shown.is_err() {
                    return;
                }
            }
            let slow = cx.spawn({
                let page = page.clone();
                async move |cx| {
                    cx.background_executor().timer(SHAPES_AFTER).await;
                    let _ = page.update(cx, |page, cx| {
                        if let State::Loading { is_slow } = &mut page.state {
                            *is_slow = true;
                            cx.notify();
                        }
                    });
                }
            });
            let answer = answer.await;
            drop(slow);
            let _ = page.update(cx, |page, cx| page.take(answer, cx));
        }));
    }

    fn ask_youtube(&mut self, cx: &mut Context<Self>) {
        self.from_youtube.clear();
        self.asking_youtube = match &self.route {
            Route::Search { text, filter: None } => {
                let catalogue = &Desk::of(cx).catalogue;
                let answer = catalogue.search(text, Some(SearchFilter::YouTube));
                Some(cx.spawn(async move |page, cx| {
                    let answer = answer.await;
                    let _ = page.update(cx, |page, cx| page.take_from_youtube(answer, cx));
                }))
            }
            _ => None,
        };
    }

    fn take_from_youtube(&mut self, answer: Result<Found, Trouble>, cx: &mut Context<Self>) {
        self.asking_youtube = None;
        match answer {
            Ok(found) => {
                let shelves = found.shelves.into_iter();
                self.from_youtube = shelves.flat_map(|shelf| shelf.items).collect();
                self.end_with_youtube();
            }
            Err(trouble) => tracing::warn!(?trouble, "YouTube was not searched"),
        }
        cx.notify();
    }

    fn end_with_youtube(&mut self) {
        if let Route::Search { text, filter: None } = &self.route
            && let State::Ready(content) = &mut self.state
            && !self.from_youtube.is_empty()
        {
            content.end_with_youtube(text, std::mem::take(&mut self.from_youtube));
            self.planned_for = None;
        }
    }

    fn is_plain_home(&self) -> bool {
        self.route == Route::Home && self.chip.is_none()
    }

    fn ask(&self, cx: &Context<Self>) -> Answer<Content> {
        let desk = Desk::of(cx);
        let kind = self.kind;
        let is_own = matches!(self.route, Route::Library(_) | Route::Liked);
        let from_page = |answer: Answer<Page>| -> Answer<Content> {
            Box::pin(async move {
                let page = answer.await?;
                let content = Content::from_page(page.clone(), kind);
                let usually_skipped = usize::from(is_own);
                if content.is_empty() && page.skipped.len() > usually_skipped {
                    return Err(Trouble::Changed(page.skipped.join(", ")));
                }
                Ok(content)
            })
        };
        match (&self.route, &self.chip) {
            (Route::Library(_) | Route::Liked, _) => from_page(self.ask_own(cx)),
            (Route::Search { text, filter }, _) => {
                let answer = desk.catalogue.search(text, *filter);
                Box::pin(async move { Ok(Content::from_found(answer.await?)) })
            }
            (Route::Charts, _) => {
                let country = &desk.preferences.read(cx).settings().chart_country;
                from_page(desk.catalogue.charts(country))
            }
            (_, Some(chip)) => from_page(desk.catalogue.page(chip)),
            (route, None) => match route.link() {
                Some(link) if *route == Route::Home => {
                    let answer = desk.catalogue.page(&link);
                    let (store, listener) = (desk.store.clone(), listener(cx));
                    from_page(Box::pin(async move {
                        let page = answer.await?;
                        if let Some(store) = store.filter(|_| !page.shelves.is_empty()) {
                            store.keep_page(listener, HOME, &page);
                        }
                        Ok(page)
                    }))
                }
                Some(link) => from_page(desk.catalogue.page(&link)),
                None => Box::pin(async { Err(Trouble::NotFound) }),
            },
        }
    }

    fn ask_own(&self, cx: &Context<Self>) -> Answer<Page> {
        let title = self.own_title(cx);
        let household = household::of(cx);
        let link = self
            .route
            .link()
            .filter(|_| household.signed_in().is_some());
        if let Some(link) = link {
            let answer = Desk::of(cx).catalogue.page(&link);
            return Box::pin(async move {
                let mut page = answer.await?;
                let plain = plain_header(title);
                let known = page.header.take().unwrap_or_else(|| plain.clone());
                page.header = Some(Header {
                    plays: known.plays,
                    radio: known.radio,
                    ..plain
                });
                page.chips.clear();
                for shelf in &mut page.shelves {
                    shelf.items.retain(|item| !is_liked_music(item));
                }
                Ok(page)
            });
        }
        let has_no_account = household.active().is_none();
        let registry = &household.registry;
        let shelves: Answer<Vec<Shelf>> = match self.route {
            Route::Liked if has_no_account => {
                let likes = registry.local_likes();
                Box::pin(async move { Ok(vec![shelf_of(None, likes.await?)]) })
            }
            Route::Library(Part::History) if has_no_account => {
                let plays = registry.local_plays();
                Box::pin(async move { Ok(days_of(plays.await?, &ZonedDateTime::now())) })
            }
            _ => Box::pin(async { Err(Trouble::NeedsAccount) }),
        };
        Box::pin(async move {
            Ok(Page {
                header: Some(plain_header(title)),
                ..own_page(shelves.await?)
            })
        })
    }

    fn take(&mut self, answer: Result<Content, Trouble>, cx: &mut Context<Self>) {
        self.loading = None;
        let is_scrolled = self.scroll.base_handle().offset().y < gpui_kit::px(0.0);
        match answer {
            Ok(_) if self.content().is_some() && is_scrolled => {}
            Ok(content) => self.show(content, cx),
            Err(Trouble::Offline) if self.content().is_some() && self.has_saved_copy(cx) => {
                self.is_offline = true;
            }
            Err(trouble) => {
                if let Trouble::Changed(what) = &trouble {
                    tracing::warn!(what, "a page has changed");
                    let playing = Desk::of(cx).playing.clone();
                    playing.update(cx, |playing, cx| {
                        playing.send(serenade_player::Command::LookForFixes, cx);
                    });
                }
                if self.content().is_some() {
                    let why = describe(&trouble).to_string();
                    let notice = Notice::problem(texts::shows_older_page(why));
                    match offers_downloads(&trouble, cx) {
                        true => notice.leading(texts::show_downloads(), |_, cx| {
                            router::open(Route::Downloads, cx);
                        }),
                        false => notice,
                    }
                    .show(cx);
                } else {
                    self.state = State::Failed(trouble);
                }
            }
        }
        cx.notify();
    }

    fn show(&mut self, mut content: Content, cx: &mut Context<Self>) {
        if let Some(before) = self.content()
            && content.chips.is_empty()
            && self.chip.is_some()
        {
            content.chips.clone_from(&before.chips);
        }
        self.state = State::Ready(content.into());
        self.end_with_youtube();
        self.planned_for = None;
        self.strips.clear();
        cx.notify();
    }

    pub(super) fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.adding.is_some() || self.loading.is_some() {
            return;
        }
        let Some(next) = self.next() else {
            return;
        };
        self.trouble_with_more = None;
        let answer = self.ask_more(next, cx);
        self.adding = Some(cx.spawn(async move |page, cx| {
            let answer = answer.await;
            let _ = page.update(cx, |page, cx| {
                page.adding = None;
                match answer {
                    Ok(more) => page.add(more, cx),
                    Err(trouble) => {
                        page.sort_when_complete = None;
                        page.trouble_with_more = Some(trouble);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn next(&self) -> Option<Next> {
        let content = self.content()?;
        let unfinished = content.sections.iter().enumerate();
        let mut unfinished =
            unfinished.filter_map(|(number, section)| Some((number, section.next.clone()?)));
        match unfinished.next() {
            Some((number, next)) => Some(Next::ItemsOf(number, next)),
            None => content.next.clone().map(Next::Sections),
        }
    }

    fn ask_more(&self, next: Next, cx: &Context<Self>) -> Answer<More> {
        let catalogue = &Desk::of(cx).catalogue;
        let filter = match self.route {
            Route::Search { filter, .. } => Some(filter),
            _ => None,
        };
        let is_search = filter.is_some();
        let kind = list_kind(&self.route);
        match next {
            Next::ItemsOf(section, next) if is_search => {
                let answer = if filter == Some(Some(SearchFilter::YouTube)) {
                    catalogue.more_from_youtube(&next)
                } else {
                    catalogue.more_of_search(&next)
                };
                Box::pin(async move { Ok(More::Items(section, answer.await?.shelves)) })
            }
            Next::ItemsOf(section, next) => {
                let answer = catalogue.more_of_page(&next);
                Box::pin(async move { Ok(More::Items(section, answer.await?.shelves)) })
            }
            Next::Sections(next) if is_search => {
                let answer = catalogue.more_of_search(&next);
                Box::pin(
                    async move { Ok(More::Sections(Content::from_found(answer.await?).into())) },
                )
            }
            Next::Sections(next) => {
                let answer = catalogue.more_of_page(&next);
                Box::pin(async move {
                    let page = answer.await?;
                    Ok(More::Sections(Content::from_page(page, kind).into()))
                })
            }
        }
    }

    fn add(&mut self, more: More, cx: &mut Context<Self>) {
        let State::Ready(content) = &mut self.state else {
            return;
        };
        self.planned_for = None;
        let is_search = matches!(self.route, Route::Search { .. });
        match more {
            More::Items(number, shelves) => {
                let section = &mut content.sections[number];
                section.next = None;
                for shelf in shelves {
                    let before = section.items.len();
                    if is_search {
                        section.add_new(shelf.items);
                    } else {
                        section.items.extend(shelf.items);
                    }
                    let only_repeats = is_search && section.items.len() == before;
                    section.next = shelf.next.filter(|_| !only_repeats);
                }
                let sort = section.sorted.as_ref().map(|sorted| sorted.sort);
                section.sort(sort);
            }
            More::Sections(more) => content.add(*more),
        }
        self.sort_if_complete(cx);
    }

    fn sort_if_complete(&mut self, cx: &mut Context<Self>) {
        let Some((number, sort)) = self.sort_when_complete else {
            return;
        };
        let State::Ready(content) = &mut self.state else {
            return;
        };
        let section = &mut content.sections[number];
        if section.next.is_none() {
            section.sort(Some(sort));
            self.sort_when_complete = None;
        } else {
            self.load_more(cx);
        }
    }

    pub(super) fn sorts_soon(&self, section: usize) -> Option<Sort> {
        let (number, sort) = self.sort_when_complete?;
        (number == section).then_some(sort)
    }

    pub(super) fn count_of_songs(&self) -> usize {
        let sections = self
            .content()
            .into_iter()
            .flat_map(|content| &content.sections);
        let items = sections.flat_map(|section| &section.items);
        items.filter(|item| matches!(item, Item::Song(_))).count()
    }
}

pub(super) fn offers_downloads(trouble: &Trouble, cx: &gpui_kit::App) -> bool {
    *trouble == Trouble::Offline && !downloads::of(cx).is_empty()
}

fn listener(cx: &gpui_kit::App) -> Option<AccountId> {
    household::of(cx).signed_in().map(|account| account.id)
}
