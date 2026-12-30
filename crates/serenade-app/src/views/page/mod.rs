mod content;
mod downloads;
mod header;
mod items;
mod library;
mod load;
mod own;
mod plan;

use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, Context, FocusHandle, Focusable, KeyDownEvent, Pixels, Point, Render, Role,
    ScrollHandle, ScrollStrategy, SharedString, Size, Task, TestSupportExt, Window,
    base::{Scrollbar, VirtualListScrollHandle, v_virtual_list},
    div, point,
    prelude::*,
    px, size,
};
use serenade_core::{
    catalogue::{Item, Named, PageLink, Song},
    settings::ListKind,
};

use self::{
    content::{Column, Content, Layout, Sort, list_kind},
    plan::{At, Line, Move, Plan, Room},
};
pub use self::{
    header::names,
    items::{all_names, picture, set_shelf_hidden, words},
};
use crate::{
    catalogue::Trouble,
    desk::Desk,
    frame::{Frame, PAGE_EDGE},
    keys::{MoveDown, MoveUp, PAGE, RemoveSong},
    menus,
    playing::Rest,
    router::{self, Part, Route},
    texts,
    theme::Look,
    ui::{glide, prose, u},
};

const LOAD_AHEAD: usize = 12;
const SHAPES_AFTER: Duration = Duration::from_millis(150);
const SLIDE: Duration = Duration::from_millis(200);
const COLLAPSED_ABOUT: usize = 2;
const LINES_IN_PAGE: usize = 8;

pub struct PageView {
    route: Route,
    kind: Option<ListKind>,
    state: State,
    chip: Option<PageLink>,
    loading: Option<Task<()>>,
    adding: Option<Task<()>>,
    asking_youtube: Option<Task<()>>,
    from_youtube: Vec<Item>,
    trouble_with_more: Option<Trouble>,
    sort_when_complete: Option<(usize, Sort)>,
    shows_all_about: bool,
    shows_details: bool,
    plan: Rc<Plan>,
    sizes: Rc<Vec<Size<Pixels>>>,
    planned_for: Option<(Room, f32)>,
    hidden_shelves: BTreeSet<String>,
    scroll: VirtualListScrollHandle,
    strips: HashMap<usize, ScrollHandle>,
    chips: ScrollHandle,
    cursor: Option<At>,
    /// The gap above this row is where a dragged row would land.
    target: Option<At>,
    cursor_focus: FocusHandle,
    focus: FocusHandle,
    playing: Option<(Arc<Song>, bool)>,
    is_offline: bool,
}

enum State {
    Loading { is_slow: bool },
    Failed(Trouble),
    Ready(Box<Content>),
}

impl PageView {
    pub fn new(route: Route, cx: &mut Context<Self>) -> Self {
        let playing = Desk::of(cx).playing.clone();
        cx.observe(&playing, |page, playing, cx| {
            let playing = playing.read(cx);
            let now = playing
                .song()
                .map(|song| (song.clone(), playing.is_playing()));
            if page.playing != now {
                page.playing = now;
                cx.notify();
            }
        })
        .detach();
        let preferences = Desk::of(cx).preferences.clone();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        let household = Desk::of(cx).household.clone();
        cx.observe(&household, |_, _, cx| cx.notify()).detach();
        let downloads = Desk::of(cx).downloads.clone();
        cx.observe(&downloads, |page, _, cx| page.follow_downloads(cx))
            .detach();
        let from_youtube = Desk::of(cx).from_youtube.clone();
        cx.observe(&from_youtube, |page, _, cx| {
            if page.route == Route::SavedFromYouTube {
                page.show_saved_videos(cx);
                cx.notify();
            }
        })
        .detach();
        let playing = playing.read(cx);
        let playing = playing
            .song()
            .map(|song| (song.clone(), playing.is_playing()));
        let mut page = Self {
            kind: list_kind(&route),
            route,
            state: State::Loading { is_slow: false },
            chip: None,
            loading: None,
            adding: None,
            asking_youtube: None,
            from_youtube: Vec::new(),
            trouble_with_more: None,
            sort_when_complete: None,
            shows_all_about: false,
            shows_details: false,
            plan: Rc::default(),
            sizes: Rc::default(),
            planned_for: None,
            hidden_shelves: BTreeSet::new(),
            scroll: VirtualListScrollHandle::new(),
            strips: HashMap::new(),
            chips: ScrollHandle::new(),
            cursor: None,
            target: None,
            cursor_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            playing,
            is_offline: false,
        };
        page.load(cx);
        page
    }

    #[cfg(any(test, feature = "workbench"))]
    pub fn is_ready(&self) -> bool {
        !matches!(self.state, State::Loading { .. })
    }

    #[cfg(test)]
    pub fn playing_rows(&self) -> Vec<usize> {
        let items = self.content().into_iter().flat_map(|it| &it.sections);
        let items = items.flat_map(|section| &section.items).enumerate();
        let playing = items.filter(|(_, item)| self.is_now(item));
        playing.map(|(place, _)| place).collect()
    }

    pub fn title(&self) -> Option<SharedString> {
        let content = self.content()?;
        Some(content.header.as_ref()?.title.clone().into())
    }

    /// What a screen reader calls the page, even while it is not there yet.
    fn name(&self, cx: &Context<Self>) -> SharedString {
        let route = match &self.route {
            Route::Home => texts::home(),
            Route::Explore => texts::explore(),
            Route::Search { text, .. } => texts::results_for(text.clone()),
            Route::Library(_) | Route::Liked | Route::Downloads | Route::SavedFromYouTube => {
                self.own_title(cx)
            }
            _ => texts::page(),
        };
        self.title().unwrap_or(route)
    }

    pub fn owns(&self, focused: &FocusHandle) -> bool {
        *focused == self.focus || *focused == self.cursor_focus
    }

    fn content(&self) -> Option<&Content> {
        match &self.state {
            State::Ready(content) => Some(content),
            _ => None,
        }
    }

    fn item(&self, at: At) -> Option<&Item> {
        self.content()?.sections.get(at.section)?.item(at.item)
    }

    fn origin(&self) -> Option<Named> {
        let title = self.content()?.header.as_ref()?.title.clone();
        Some(Named {
            name: title,
            page: self.route.link().map(|link| link.id),
        })
    }

    fn is_compact(&self, cx: &App) -> bool {
        let settings = Desk::of(cx).preferences.read(cx).settings();
        self.kind
            .is_some_and(|kind| settings.compact_lists.contains(&kind))
    }

    fn has_rows(&self) -> bool {
        self.content().is_some_and(|content| {
            let mut sections = content.sections.iter();
            sections.any(|section| section.layout == Layout::Rows)
        })
    }

    fn toggle_compact(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.kind else {
            return;
        };
        let preferences = Desk::of(cx).preferences.clone();
        preferences.update(cx, |preferences, cx| {
            preferences.change(cx, |settings| {
                if !settings.compact_lists.remove(&kind) {
                    settings.compact_lists.insert(kind);
                }
            });
        });
    }

    fn activate(&mut self, at: At, cx: &mut Context<Self>) {
        self.cursor = Some(at);
        cx.notify();
        match self.item(at) {
            Some(Item::Song(_)) => self.play_from(at, cx),
            Some(Item::Collection(collection)) => {
                router::open(Route::from(collection.link.clone()), cx);
            }
            Some(Item::Category(category)) => {
                router::open(Route::from(category.link.clone()), cx);
            }
            None => {}
        }
    }

    fn play_from(&mut self, at: At, cx: &mut Context<Self>) {
        let Some(content) = self.content() else {
            return;
        };
        let section = &content.sections[at.section];
        let plays_all = section.layout == Layout::Rows
            && self.route != Route::Library(Part::History)
            && self.kind.is_some_and(|kind| kind != ListKind::Search);
        let (songs, first, rest) = if plays_all {
            let songs = section.songs();
            let places: Vec<_> = songs
                .filter(|(place, song)| *place == at.item || self.plays_along(song, cx))
                .collect();
            let first = places.iter().position(|(place, _)| *place == at.item);
            let songs = places.into_iter().map(|(_, song)| song.clone()).collect();
            let rest = section.next.clone().map_or(Rest::Nothing, Rest::OfPage);
            (songs, first.unwrap_or(0), rest)
        } else {
            let Some(Item::Song(song)) = section.item(at.item) else {
                return;
            };
            (vec![song.clone()], 0, Rest::Nothing)
        };
        let origin = self.origin().filter(|_| plays_all);
        let playing = Desk::of(cx).playing.clone();
        playing.update(cx, |playing, cx| {
            playing.play(songs, origin, first, rest, cx)
        });
    }

    fn open_menu(
        &mut self,
        at: At,
        place: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cursor = Some(at);
        cx.notify();
        match self.item(at).cloned() {
            Some(Item::Song(song)) => {
                self.open_song_menu(at, &song, place, window, cx);
            }
            Some(Item::Collection(collection)) => {
                let told = texts::more_about(collection.title.clone());
                menus::show(told, place, window, cx, |menu, _, cx| {
                    self.with_hiding(menus::for_collection(menu, &collection, cx), at)
                });
            }
            Some(Item::Category(category)) if self.title_to_hide(at.section).is_some() => {
                let told = texts::more_about(category.title);
                menus::show(told, place, window, cx, |menu, _, _| {
                    self.with_hiding(menu, at)
                });
            }
            _ => {}
        }
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let is_menu_key = key == "menu" || (key == "f10" && modifiers.shift);
        if is_menu_key {
            if let Some(at) = self.cursor {
                let place = self.place_of(at);
                self.open_menu(at, place, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if modifiers.modified() {
            return;
        }
        let (step, times) = match key {
            "left" => (Move::Left, 1),
            "right" => (Move::Right, 1),
            "up" => (Move::Up, 1),
            "down" => (Move::Down, 1),
            "pageup" => (Move::Up, LINES_IN_PAGE),
            "pagedown" => (Move::Down, LINES_IN_PAGE),
            "home" => (Move::First, 1),
            "end" => (Move::Last, 1),
            _ => return,
        };
        cx.stop_propagation();
        self.move_cursor(step, times, window, cx);
    }

    fn move_cursor(
        &mut self,
        step: Move,
        times: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(content) = self.content() else {
            return;
        };
        let known = self
            .cursor
            .filter(|at| self.plan.line_of(*at, content).is_some());
        let mut now = known;
        for _ in 0..times {
            let next = match now {
                Some(at) => self.plan.moved(at, step, content),
                None => self.plan.first(content),
            };
            let Some(next) = next else {
                break;
            };
            now = Some(next);
        }
        let Some(at) = now else {
            return;
        };
        let is_at_top = known == Some(at) && matches!(step, Move::Up | Move::First);
        if let Some(line) = self.plan.line_of(at, content) {
            let line = if is_at_top { 0 } else { line };
            self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
        }
        self.cursor = Some(at);
        self.reveal_in_strip(at);
        window.focus(&self.cursor_focus, cx);
        cx.notify();
    }

    fn reveal_in_strip(&self, at: At) {
        let layout = self
            .content()
            .map(|content| content.sections[at.section].layout);
        let child = match layout {
            Some(Layout::Strip { .. }) => at.item,
            Some(Layout::Picks) => at.item / plan::PICKS_IN_COLUMN,
            _ => return,
        };
        if let Some(strip) = self.strips.get(&at.section) {
            strip.scroll_to_item(child);
        }
    }

    fn place_of(&self, at: At) -> Point<Pixels> {
        let bounds = self.scroll.base_handle().bounds();
        let Some(content) = self.content() else {
            return bounds.center();
        };
        let above = self.plan.line_of(at, content).unwrap_or(0);
        let heights = self.sizes[..above].iter().map(|size| size.height);
        let top = heights.fold(px(0.0), |sum, height| sum + height);
        let line_height = self.sizes.get(above).map_or(px(0.0), |size| size.height);
        let y = bounds.top() + self.scroll.base_handle().offset().y + top + line_height * 0.6;
        let strip = self.strips.get(&at.section);
        let x = strip
            .and_then(|strip| strip.bounds_for_item(at.item))
            .map_or(bounds.left() + bounds.size.width * 0.3, |cell| {
                cell.center().x
            });
        point(x, y.clamp(bounds.top(), bounds.bottom()))
    }

    fn slide(
        &mut self,
        section: usize,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let strip = self.strips.entry(section).or_default().clone();
        let step = strip.bounds().size.width * 0.9;
        let to = if forward {
            strip.offset().x - step
        } else {
            strip.offset().x + step
        };
        let to = to.clamp(-strip.max_offset().x, px(0.0));
        let to = point(to, strip.offset().y);
        glide(strip, to, SLIDE, cx.entity_id(), window, cx);
    }

    fn sort_by(&mut self, section: usize, column: Column, cx: &mut Context<Self>) {
        let State::Ready(content) = &mut self.state else {
            return;
        };
        let shown = &mut content.sections[section];
        let now = shown.sorted.as_ref().map(|sorted| sorted.sort);
        match Sort::after_click(now, column) {
            Some(sort) if shown.next.is_some() => {
                self.sort_when_complete = Some((section, sort));
                self.load_more(cx);
            }
            sort => shown.sort(sort),
        }
        cx.notify();
    }

    fn fit(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        let State::Ready(content) = &self.state else {
            return;
        };
        let about = content
            .header
            .as_ref()
            .and_then(|header| header.description.as_deref());
        let about_lines = about.map_or(0, |about| {
            let all = header::wrapped_lines(about, width, window, cx);
            if self.shows_all_about || all <= COLLAPSED_ABOUT {
                all + usize::from(all > COLLAPSED_ABOUT)
            } else {
                COLLAPSED_ABOUT + 1
            }
        });
        let has_next = content.next.is_some()
            || content
                .sections
                .iter()
                .any(|section| section.next.is_some());
        let room = Room {
            width,
            is_compact: self.is_compact(cx),
            has_download_state: self.has_download_state(cx),
            has_chips: !content.chips.is_empty()
                || matches!(self.route, Route::Search { .. })
                || self.has_library_chips(cx),
            about_lines,
            has_more: has_next,
        };
        let scale = window.rem_size() / px(16.0);
        let settings = Desk::of(cx).preferences.read(cx).settings();
        let is_home = self.route == Route::Home;
        let has_same_shelves = !is_home || self.hidden_shelves == settings.hidden_shelves;
        if self.planned_for == Some((room, scale)) && has_same_shelves {
            return;
        }
        if is_home {
            self.hidden_shelves.clone_from(&settings.hidden_shelves);
        }
        let plan = Plan::new(content, room, &self.hidden_shelves);
        let heights = plan.heights.iter();
        self.sizes = Rc::new(
            heights
                .map(|height| size(px(0.0), px(height * scale)))
                .collect(),
        );
        self.plan = Rc::new(plan);
        self.planned_for = Some((room, scale));
    }

    fn lines(
        &mut self,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let plan = self.plan.clone();
        let is_near_end = range.end + LOAD_AHEAD >= plan.lines.len();
        let can_go_on = self.adding.is_none() && self.trouble_with_more.is_none();
        if is_near_end && can_go_on && self.planned_for.is_some_and(|(room, _)| room.has_more) {
            let page = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = page.update(cx, Self::load_more);
            });
        }
        let range = range.start.min(plan.lines.len())..range.end.min(plan.lines.len());
        range
            .map(|number| {
                let line = &plan.lines[number];
                div()
                    .px(u(PAGE_EDGE))
                    .w_full()
                    .h(u(plan.heights[number]))
                    .child(self.line(line, window, cx))
                    .into_any_element()
            })
            .collect()
    }

    fn line(&mut self, line: &Line, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match line {
            Line::Header => self.header(window, cx),
            Line::About => self.about(cx),
            Line::Chips => self.chips(cx),
            Line::Downloading => self.download_state(cx),
            Line::Corrected => self.corrected(cx),
            Line::Title(section) => self.section_title(*section, cx),
            Line::Best(section) => self.best(*section, window, cx),
            Line::Strip(section) => self.strip(*section, window, cx),
            Line::Picks(section) => self.picks(*section, window, cx),
            Line::Cells { section, items } => self.cells(*section, items.clone(), window, cx),
            Line::TableHead(section) => self.table_head(*section, cx),
            Line::Row { section, place } => {
                let at = At {
                    section: *section,
                    item: *place,
                };
                self.row(at, window, cx)
            }
            Line::NoSongs => div()
                .text_color(Look::of(cx).muted)
                .child(prose(texts::playlist_is_empty()))
                .into_any_element(),
            Line::AllHidden => Self::all_hidden(cx),
            Line::More => self.more_line(cx),
            Line::Space => div().into_any_element(),
        }
    }

    fn width(&self) -> f32 {
        self.planned_for.map_or(0.0, |(room, _)| room.width)
    }

    fn has_cursor(&self, at: At) -> bool {
        self.cursor == Some(at)
    }
}

impl Focusable for PageView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_panel = Desk::of(cx).arrangement.read(cx).side().is_some();
        let width = Frame::of(window, cx).page_width(has_panel);
        self.fit(width, window, cx);
        if !cx.has_active_drag() {
            self.target = None;
        }
        let is_empty = self.content().is_some_and(Content::is_empty);
        let body = match &self.state {
            State::Loading { is_slow } => {
                let is_slow = *is_slow;
                self.shapes(is_slow, width, cx)
            }
            State::Failed(trouble) => {
                let trouble = trouble.clone();
                self.failure(&trouble, cx)
            }
            State::Ready(_) if is_empty && self.asking_youtube.is_some() => {
                self.shapes(true, width, cx)
            }
            State::Ready(_) if is_empty => self.nothing_here(cx),
            State::Ready(_) => {
                let list = v_virtual_list(cx.entity(), "lines", self.sizes.clone(), Self::lines)
                    .track_scroll(&self.scroll);
                div()
                    .size_full()
                    .relative()
                    .child(list)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .bottom_0()
                            .w(u(14.0))
                            .child(Scrollbar::vertical(self.scroll.base_handle())),
                    )
                    .into_any_element()
            }
        };
        let is_on_item = self.cursor.is_some() && self.cursor_focus.is_focused(window);
        div()
            .id("page")
            .key_context(PAGE)
            .role(Role::Main)
            .aria_label(self.name(cx))
            .test_support()
            .size_full()
            .when(!is_on_item, |page| page.track_focus(&self.focus))
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|page, _: &MoveUp, window, cx| page.shift_row(-1, window, cx)))
            .on_action(cx.listener(|page, _: &MoveDown, window, cx| page.shift_row(1, window, cx)))
            .on_action(
                cx.listener(|page, _: &RemoveSong, _, cx| match page.cursor {
                    Some(at) if page.route == Route::Downloads => page.remove_download(at, cx),
                    Some(at) => page.remove_row(at, cx),
                    None => {}
                }),
            )
            .text_color(Look::of(cx).text)
            .child(body)
    }
}
