use std::time::Duration;

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable, MouseButton, Render, Role, SharedString, Task,
    TestSupportExt, Window,
    component::input::{Input, InputEvent, InputState},
    deferred, div,
    prelude::*,
};
use serenade_core::{
    catalogue::Item,
    link::{self, BrokenLink, Pasted},
};

use crate::{
    desk::Desk,
    keys::{ChooseNext, ChoosePrevious, LeaveSearch, SEARCH_BOX},
    notices::Notice,
    playing::describe,
    router::{self, Moved, Route},
    texts,
    theme::Look,
    ui::{
        EdgeExt, Edges, Icon, IconButton, PressExt, Space, SpokenExt, TextSize, cover, focus_ring,
        icon, u,
    },
    views::over_video::OverVideoExt,
};

const BEFORE_ASKING: Duration = Duration::from_millis(150);
const MOST_PAST_SHOWN: usize = 8;
const LONGEST: usize = 500;

pub struct SearchBox {
    input: Entity<InputState>,
    choices: Vec<Choice>,
    chosen: Option<usize>,
    is_open: bool,
    asking: Option<Task<()>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Choice {
    Past(String),
    Text(String),
    Item(Box<Item>),
    Link(Pasted),
}

impl Choice {
    fn words(&self) -> (Icon, SharedString, Option<SharedString>) {
        match self {
            Self::Past(text) => (Icon::Past, text.clone().into(), None),
            Self::Text(text) => (Icon::Search, text.clone().into(), None),
            Self::Item(item) => {
                let (title, note) = super::page::words(item);
                (Icon::Note, title, Some(note))
            }
            Self::Link(Pasted::Song { .. }) => (Icon::Play, texts::play_link(), None),
            Self::Link(Pasted::Broken(broken)) => (Icon::Problem, broken_link(*broken), None),
            Self::Link(_) => (Icon::Link, texts::open_link(), None),
        }
    }
}

impl SearchBox {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(texts::search_placeholder()));
        cx.subscribe_in(&input, window, |search, _, event, window, cx| match event {
            InputEvent::Change => search.typed(cx),
            InputEvent::PressEnter { .. } => search.enter(window, cx),
            InputEvent::Focus => search.typed(cx),
            InputEvent::Blur => search.close(cx),
        })
        .detach();
        let router = Desk::of(cx).router.clone();
        cx.subscribe_in(&router, window, |search, router, _: &Moved, window, cx| {
            let text = match router.read(cx).route() {
                Some(Route::Search { text, .. }) => text.clone(),
                _ => String::new(),
            };
            search.show_text(text, window, cx);
        })
        .detach();
        Self {
            input,
            choices: Vec::new(),
            chosen: None,
            is_open: false,
            asking: None,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    fn show_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.text(cx) != text {
            self.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    fn text(&self, cx: &App) -> String {
        let text = self.input.read(cx).value();
        text.trim().chars().take(LONGEST).collect()
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        self.chosen = None;
        self.is_open = true;
        if text.is_empty() {
            self.show_past(cx);
            return;
        }
        let pasted = link::read(&text);
        if pasted != Pasted::Words {
            self.asking = None;
            self.choices = vec![Choice::Link(pasted)];
            cx.notify();
            return;
        }
        let catalogue = Desk::of(cx).catalogue.clone();
        self.asking = Some(cx.spawn(async move |search, cx| {
            cx.background_executor().timer(BEFORE_ASKING).await;
            let Ok(found) = catalogue.suggestions(&text).await else {
                return;
            };
            let _ = search.update(cx, |search, cx| {
                let texts = found.texts.into_iter().map(Choice::Text);
                let items = found
                    .items
                    .into_iter()
                    .map(|item| Choice::Item(item.into()));
                search.choices = texts.chain(items).collect();
                search.chosen = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show_past(&mut self, cx: &mut Context<Self>) {
        self.choices.clear();
        cx.notify();
        let Some(store) = Desk::of(cx).store.clone() else {
            return;
        };
        self.asking = Some(cx.spawn(async move |search, cx| {
            let past = store.past_searches().await.unwrap_or_default();
            let _ = search.update(cx, |search, cx| {
                let past = past.into_iter().take(MOST_PAST_SHOWN);
                search.choices = past.map(Choice::Past).collect();
                cx.notify();
            });
        }));
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.is_open = false;
        self.chosen = None;
        self.asking = None;
        cx.notify();
    }

    fn choose(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.choices.len() as isize;
        if count == 0 || !self.is_open {
            return;
        }
        let place = match self.chosen {
            Some(now) => now as isize + step,
            None if step > 0 => 0,
            None => count - 1,
        };
        self.chosen = (0..count).contains(&place).then_some(place as usize);
        cx.notify();
    }

    /// The keyboard stays in the field, so the choice is told apart from it.
    fn told_choice(&self) -> Option<impl IntoElement + use<>> {
        let choice = self.choices.get(self.chosen?)?;
        let (_, title, note) = choice.words();
        let told = match note {
            Some(note) => format!("{title}, {note}").into(),
            None => title,
        };
        let element = div().id("told-choice").role(Role::Status);
        let element = element.aria_label(told).absolute().inset_0();
        Some(element.test_support().told_at_once(true))
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen.and_then(|chosen| self.choices.get(chosen));
        let text = self.text(cx);
        let choice = match chosen.cloned() {
            Some(choice) => choice,
            None if text.is_empty() => return,
            None => match link::read(&text) {
                Pasted::Words => Choice::Text(text),
                pasted => Choice::Link(pasted),
            },
        };
        self.follow(choice, window, cx);
    }

    fn follow(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        match choice {
            Choice::Past(text) | Choice::Text(text) => search_for(text, cx),
            Choice::Item(item) => match *item {
                Item::Song(song) => {
                    let playing = Desk::of(cx).playing.clone();
                    playing.update(cx, |playing, cx| {
                        playing.play(vec![song], None, 0, crate::playing::Rest::Nothing, cx);
                    });
                }
                Item::Collection(collection) => {
                    router::open(Route::from(collection.link), cx);
                }
                Item::Category(category) => router::open(Route::from(category.link), cx),
            },
            Choice::Link(pasted) => open_link(pasted, cx),
        }
        Desk::rest_focus(window, cx);
    }

    fn row(
        &self,
        number: usize,
        choice: &Choice,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (picture, title, note) = choice.words();
        let start = match choice {
            Choice::Item(item) => cover(super::page::picture(item), 34.0, 6.0, window, cx),
            _ => div()
                .w(u(34.0))
                .flex()
                .justify_center()
                .child(icon(picture, 17.0).text_color(Look::of(cx).muted))
                .into_any_element(),
        };
        let look = Look::of(cx);
        let (raised, muted) = (look.raised, look.muted);
        let is_chosen = self.chosen == Some(number);
        let picked = choice.clone();
        let forgotten = match choice {
            Choice::Past(text) => Some(text.clone()),
            _ => None,
        };
        div()
            .id(("choice", number))
            .role(Role::ListBoxOption)
            .aria_label(title.clone())
            .aria_selected(is_chosen)
            .test_support()
            .px(Space::Near)
            .py(Space::Tight)
            .flex()
            .items_center()
            .gap(Space::Near)
            .rounded(u(look.corners(7.0)))
            .cursor_pointer()
            .when(is_chosen, |row| row.bg(raised).marked(look))
            .hover(move |row| row.bg(raised.opacity(0.75)))
            .on_press(cx.listener(move |search, _, window, cx| {
                search.follow(picked.clone(), window, cx);
            }))
            .child(start)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(title))
                    .children(note.map(|note| {
                        div()
                            .truncate()
                            .text_size(TextSize::Small)
                            .text_color(muted)
                            .child(note)
                    })),
            )
            .children(forgotten.map(|text| {
                IconButton::new(("forget", number), Icon::Close, texts::forget_search())
                    .told_as(texts::forget_search_for(text.clone()))
                    .size(14.0, 26.0)
                    .without_tab_stop()
                    .press(cx.listener(move |search, _, _, cx| {
                        if let Some(store) = &Desk::of(cx).store {
                            store.forget_search(&text);
                        }
                        search.show_past(cx);
                    }))
            }))
            .into_any_element()
    }
}

impl Render for SearchBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(cx);
        let (panel, muted, edges) = (look.panel, look.muted, Edges::from(look));
        let (corners, line) = (look.corners(8.0), look.line());
        let has_focus = self.input.focus_handle(cx).is_focused(window);
        let ring = focus_ring(cx);
        let choices = self.choices.clone();
        let rows: Vec<_> = choices
            .iter()
            .enumerate()
            .map(|(number, choice)| self.row(number, choice, window, cx))
            .collect();
        let is_open = self.is_open && !rows.is_empty();
        div()
            .key_context(SEARCH_BOX)
            .relative()
            .w_full()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|search, _: &ChooseNext, _, cx| search.choose(1, cx)))
            .on_action(cx.listener(|search, _: &ChoosePrevious, _, cx| search.choose(-1, cx)))
            .on_action(cx.listener(|search, _: &LeaveSearch, window, cx| {
                if search.is_open {
                    search.close(cx);
                } else {
                    Desk::rest_focus(window, cx);
                }
            }))
            .child(
                div()
                    .id("search")
                    .test_support()
                    .h(u(34.0))
                    .px(Space::Tight)
                    .flex()
                    .items_center()
                    .rounded(u(corners))
                    .bg(panel.opacity(0.7))
                    .edged(edges)
                    .when(has_focus, |field| {
                        let mut field = field;
                        let style = ring(field.style().clone());
                        *field.style() = style;
                        field
                    })
                    .child(
                        Input::new(&self.input)
                            .appearance(false)
                            .aria_label(texts::search_placeholder())
                            .prefix(icon(Icon::Search, 16.0).text_color(muted))
                            .cleanable(true),
                    ),
            )
            .children(self.told_choice())
            .when(is_open, |search| {
                search.child(
                    deferred(
                        div()
                            .absolute()
                            .top(u(40.0))
                            .left_0()
                            .right_0()
                            .over_video()
                            .child(
                                div()
                                    .id("choices")
                                    .role(Role::ListBox)
                                    .aria_label(texts::suggestions())
                                    .test_support()
                                    .occlude()
                                    .max_h(u(460.0))
                                    .overflow_y_scroll()
                                    .p(Space::Close)
                                    .rounded(u(corners + 3.0))
                                    .bg(panel)
                                    .border_1()
                                    .border_color(line)
                                    .shadow_lg()
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .children(rows),
                            ),
                    )
                    .with_priority(1),
                )
            })
    }
}

pub fn open_link(pasted: Pasted, cx: &mut App) {
    match pasted {
        Pasted::Words => {}
        Pasted::Song { song, list, start } => {
            let playing = Desk::of(cx).playing.clone();
            playing.update(cx, |playing, cx| playing.play_link(song, list, start, cx));
        }
        Pasted::Page(link) => router::open(Route::from(link), cx),
        Pasted::Search(text) => search_for(text, cx),
        Pasted::Channel(address) => {
            let answer = Desk::of(cx).catalogue.channel(&address);
            cx.spawn(async move |cx| {
                let answer = answer.await;
                cx.update(|cx| match answer {
                    Ok(link) => router::open(Route::from(link), cx),
                    Err(trouble) => {
                        let why = describe(&trouble).to_string();
                        Notice::problem(texts::cannot_open_link(why)).show(cx);
                    }
                });
            })
            .detach();
        }
        Pasted::Broken(broken) => Notice::problem(broken_link(broken)).show(cx),
    }
}

fn search_for(text: String, cx: &mut App) {
    if let Some(store) = &Desk::of(cx).store {
        store.remember_search(&text);
    }
    router::open(Route::Search { text, filter: None }, cx);
}

fn broken_link(broken: BrokenLink) -> SharedString {
    match broken {
        BrokenLink::Song => texts::broken_song_link(),
        BrokenLink::Playlist => texts::broken_playlist_link(),
        BrokenLink::Page => texts::broken_page_link(),
        BrokenLink::Unknown => texts::unknown_link(),
    }
}
