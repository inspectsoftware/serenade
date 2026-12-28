use gpui_kit::Context;
use serenade_core::catalogue::{Continuation, Item, Page, Shelf};

use super::{
    Content, PageView, SHAPES_AFTER, State,
    content::{Sort, list_kind},
};
use crate::{
    catalogue::{Answer, Trouble},
    desk::Desk,
    notices::Notice,
    playing::describe,
    router::Route,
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
        let answer = self.ask(cx);
        let kept = (self.is_plain_home() && self.content().is_none())
            .then(|| Desk::of(cx).store.clone())
            .flatten();
        self.loading = Some(cx.spawn(async move |page, cx| {
            if let Some(store) = kept
                && let Ok(Some(kept)) = store.kept_page(HOME).await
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

    fn is_plain_home(&self) -> bool {
        self.route == Route::Home && self.chip.is_none()
    }

    fn ask(&self, cx: &Context<Self>) -> Answer<Content> {
        let desk = Desk::of(cx);
        let kind = self.kind;
        let from_page = |answer: Answer<Page>| -> Answer<Content> {
            Box::pin(async move {
                let page = answer.await?;
                let content = Content::from_page(page.clone(), kind);
                if content.is_empty() && !page.skipped.is_empty() {
                    return Err(Trouble::Changed(page.skipped.join(", ")));
                }
                Ok(content)
            })
        };
        match (&self.route, &self.chip) {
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
                    let store = desk.store.clone();
                    from_page(Box::pin(async move {
                        let page = answer.await?;
                        if let Some(store) = store.filter(|_| !page.shelves.is_empty()) {
                            store.keep_page(HOME, &page);
                        }
                        Ok(page)
                    }))
                }
                Some(link) => from_page(desk.catalogue.page(&link)),
                None => Box::pin(async { Err(Trouble::NotFound) }),
            },
        }
    }

    fn take(&mut self, answer: Result<Content, Trouble>, cx: &mut Context<Self>) {
        self.loading = None;
        let is_scrolled = self.scroll.base_handle().offset().y < gpui_kit::px(0.0);
        match answer {
            Ok(_) if self.content().is_some() && is_scrolled => {}
            Ok(content) => self.show(content, cx),
            Err(trouble) => {
                if let Trouble::Changed(what) = &trouble {
                    tracing::warn!(what, "a page has changed");
                    let playing = Desk::of(cx).playing.clone();
                    playing.update(cx, |playing, cx| {
                        playing.send(serenade_player::Command::LookForFixes, cx);
                    });
                }
                if self.content().is_some() {
                    Notice::problem(texts::shows_older_page(describe(&trouble).to_string()))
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
        let is_search = matches!(self.route, Route::Search { .. });
        let kind = list_kind(&self.route);
        match next {
            Next::ItemsOf(section, next) if is_search => {
                let answer = catalogue.more_of_search(&next);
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
        match more {
            More::Items(number, shelves) => {
                let section = &mut content.sections[number];
                section.next = None;
                for shelf in shelves {
                    section.items.extend(shelf.items);
                    section.next = shelf.next;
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
