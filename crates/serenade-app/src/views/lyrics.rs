use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Render,
    Role, ScrollHandle, SharedString, Task, TestSupportExt, Window,
    base::Scrollbar,
    component::input::{Input, InputEvent, InputState},
    div, point,
    prelude::*,
    px, relative,
};
use serenade_core::{
    catalogue::Song,
    lyrics::{Lyrics, LyricsSource, LyricsText, SHIFT_STEP_MS, Shift, Sung, TimedLine},
};
use serenade_services::LyricsMatch;

use crate::{
    catalogue::Trouble,
    desk::Desk,
    playing::describe,
    singing::Words,
    texts,
    theme::Look,
    ui::{
        Button, EdgeExt, Flowing, Icon, IconButton, PressExt, Space, TextSize, focus_ring, glide,
        icon, prose, text_button, u,
    },
};

const GLIDE: Duration = Duration::from_millis(300);
const LEFT_ALONE_FOR: Duration = Duration::from_secs(4);
const PLACE_OF_LINE: f32 = 0.32;
const LARGE_STEP_MS: i32 = 500;
const MS_IN_SECOND: f64 = 1000.0;

#[derive(Clone, Copy)]
pub struct Sizes {
    pub line: f32,
    pub line_now: f32,
    pub gap: f32,
    pub plain: f32,
    pub edge: f32,
    pub centres_messages: bool,
}

pub const IN_SIDE_PANEL: Sizes = Sizes {
    line: 22.0,
    line_now: 28.0,
    gap: 20.0,
    plain: 16.0,
    edge: 22.0,
    centres_messages: false,
};
pub const IN_FULL_WINDOW: Sizes = Sizes {
    line: 29.0,
    line_now: 40.0,
    gap: 28.0,
    plain: 20.0,
    edge: 12.0,
    centres_messages: true,
};

pub struct LyricsView {
    sizes: Sizes,
    width: f32,
    scroll: ScrollHandle,
    shown: Sung,
    moved_by_hand_at: Option<Instant>,
    chosen: Option<usize>,
    search: Option<Search>,
    focus: FocusHandle,
}

struct Search {
    input: Entity<InputState>,
    answer: Option<Result<Vec<LyricsMatch>, Trouble>>,
    asking: Option<Task<()>>,
}

impl LyricsView {
    pub fn new(sizes: Sizes, cx: &mut Context<Self>) -> Self {
        let singing = Desk::of(cx).singing.clone();
        cx.observe(&singing, |_, _, cx| cx.notify()).detach();
        let playing = Desk::of(cx).playing.clone();
        let mut song = None;
        cx.observe(&playing, move |view, playing, cx| {
            let now = playing.read(cx).song().map(|song| song.id.clone());
            if now != song {
                song = now;
                view.start_song(cx);
            }
        })
        .detach();
        Self {
            sizes,
            width: 0.0,
            scroll: ScrollHandle::new(),
            shown: Sung::default(),
            moved_by_hand_at: None,
            chosen: None,
            search: None,
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
        }
    }

    pub fn fit(&mut self, width: f32) {
        self.width = width;
    }

    fn start_song(&mut self, cx: &mut Context<Self>) {
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        self.shown = Sung::default();
        self.moved_by_hand_at = None;
        self.chosen = None;
        self.search = None;
        cx.notify();
    }

    fn keep_line_in_view(&mut self, sung: Sung, window: &mut Window, cx: &mut Context<Self>) {
        let has_new_line = sung.line != self.shown.line;
        self.shown = sung;
        let is_left_alone = self
            .moved_by_hand_at
            .is_none_or(|at| at.elapsed() > LEFT_ALONE_FOR);
        if has_new_line && is_left_alone {
            self.moved_by_hand_at = None;
            self.scroll_to(sung.line.unwrap_or(0), window, cx);
        }
    }

    fn scroll_to(&self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (handle, view) = (self.scroll.clone(), cx.entity_id());
        window.on_next_frame(move |window, cx| {
            let Some(line) = handle.bounds_for_item(line) else {
                return;
            };
            let room = handle.bounds();
            let above = line.top() - room.top() - room.size.height * PLACE_OF_LINE;
            let to = -above.clamp(px(0.0), handle.max_offset().y.max(px(0.0)));
            glide(handle, point(px(0.0), to), GLIDE, view, window, cx);
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let singing = Desk::of(cx).singing.clone();
        let count = match singing
            .read(cx)
            .known()
            .and_then(|known| known.lyrics.as_ref())
        {
            Some(Lyrics {
                text: LyricsText::Timed(lines),
                ..
            }) => lines.len(),
            _ => return,
        };
        if event.keystroke.modifiers.modified() || self.search.is_some() {
            return;
        }
        let from = self.chosen.or(self.shown.line).unwrap_or(0);
        let to = match event.keystroke.key.as_str() {
            "up" => from.saturating_sub(1),
            "down" => (from + 1).min(count - 1),
            "home" => 0,
            "end" => count - 1,
            "enter" | "space" => {
                singing.update(cx, |singing, cx| singing.jump(from, cx));
                self.chosen = None;
                self.moved_by_hand_at = None;
                cx.stop_propagation();
                cx.notify();
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.chosen = Some(to);
        self.moved_by_hand_at = Some(Instant::now());
        self.scroll_to(to, window, cx);
        cx.notify();
    }

    fn timed(
        &self,
        lyrics: &Lyrics,
        lines: &[TimedLine],
        sung: Sung,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_focused = self.focus.is_focused(window);
        let lines: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(number, line)| self.line(number, line, sung, is_focused, window, cx))
            .collect();
        div()
            .id("lyric-lines")
            .role(Role::List)
            .aria_label(texts::lyrics())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|view, _, _, _| view.moved_by_hand_at = Some(Instant::now())))
            .pt(u(self.sizes.edge))
            .children(lines)
            .child(self.credit(lyrics, cx))
            .child(div().h(relative(0.5)))
            .into_any_element()
    }

    fn line(
        &self,
        number: usize,
        line: &TimedLine,
        sung: Sung,
        is_focused: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::of(cx);
        let (text, muted, accent, raised) = (look.text, look.muted, look.accent, look.raised);
        let corners = look.corners(8.0);
        let is_now = sung.line == Some(number);
        let size = if is_now {
            self.sizes.line_now
        } else {
            self.sizes.line
        };
        let has_words = !line.words.is_empty();
        let words = if line.is_break() {
            icon(Icon::Note, size)
                .text_color(if is_now { accent } else { muted.opacity(0.6) })
                .into_any_element()
        } else {
            Flowing {
                text: line.text.clone().into(),
                size,
                width: self.width,
                weight: FontWeight::SEMIBOLD,
                lit: (is_now && has_words).then_some((sung.until_in_text, text)),
            }
            .draw(window, cx)
        };
        let label = if line.is_break() {
            texts::instrumental()
        } else {
            line.text.clone().into()
        };
        let is_chosen = is_focused && self.chosen == Some(number);
        div()
            .id(("lyric", number))
            .role(Role::ListItem)
            .aria_label(label)
            .when(is_chosen, |line| line.aria_active_descendant())
            .test_support()
            .mx(u(self.sizes.edge - 8.0))
            .px(Space::Near)
            .pb(u(self.sizes.gap))
            .child(
                div()
                    .rounded(u(corners))
                    .when(is_chosen, |line| line.bg(raised.opacity(0.6)).marked(look))
                    .line_height(relative(1.22))
                    .text_color(if is_now && !has_words { text } else { muted })
                    .hover(move |line| line.text_color(text))
                    .child(words),
            )
            .cursor_pointer()
            .on_press(cx.listener(move |view, _, _, cx| {
                view.moved_by_hand_at = None;
                view.chosen = None;
                let singing = Desk::of(cx).singing.clone();
                singing.update(cx, |singing, cx| singing.jump(number, cx));
            }))
            .into_any_element()
    }

    fn plain(
        &self,
        lyrics: &Lyrics,
        lines: &[String],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = Look::of(cx).muted;
        let size = self.sizes.plain;
        let words = lines.iter().map(|line| {
            if line.is_empty() {
                return div().h(u(size)).into_any_element();
            }
            Flowing {
                text: line.clone().into(),
                size,
                width: self.width,
                weight: FontWeight::MEDIUM,
                lit: None,
            }
            .draw(window, cx)
        });
        div()
            .id("lyric-text")
            .role(Role::Document)
            .aria_label(lines.join("\n"))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(u(self.sizes.edge))
            .pt(u(self.sizes.edge))
            .child(
                div()
                    .mb(Space::Part)
                    .text_size(TextSize::Note)
                    .text_color(muted)
                    .child(prose(texts::lyrics_have_no_times())),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .line_height(relative(1.55))
                    .children(words),
            )
            .child(self.credit(lyrics, cx))
            .into_any_element()
    }

    fn credit(&self, lyrics: &Lyrics, cx: &Context<Self>) -> AnyElement {
        let from = match (&lyrics.credit, lyrics.source) {
            (Some(credit), _) => texts::lyrics_from(credit.clone()),
            (None, LyricsSource::YouTube) => texts::lyrics_from("YouTube Music"),
            (None, LyricsSource::Lrclib) => texts::lyrics_from("LRCLIB"),
        };
        div()
            .px(u(if lyrics.text.is_timed() {
                self.sizes.edge
            } else {
                0.0
            }))
            .py(Space::Part)
            .text_size(TextSize::Small)
            .text_color(Look::of(cx).muted)
            .child(prose(from))
            .into_any_element()
    }

    fn message(
        &self,
        text: SharedString,
        hint: Option<SharedString>,
        buttons: Vec<Button>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let muted = Look::of(cx).muted;
        div()
            .id("lyrics-message")
            .test_support()
            .role(Role::Status)
            .aria_label(text.clone())
            .p(u(self.sizes.edge))
            .flex()
            .flex_col()
            .when(
                self.sizes.centres_messages && self.search.is_none(),
                |message| message.h_full().justify_center(),
            )
            .gap(Space::Near)
            .child(
                div()
                    .text_size(u(self.sizes.plain))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text),
            )
            .children(hint.map(|hint| div().text_color(muted).child(prose(hint))))
            .child(
                div()
                    .mt(Space::Near)
                    .flex()
                    .flex_wrap()
                    .gap(Space::Near)
                    .children(buttons),
            )
            .into_any_element()
    }

    fn nothing_found(&self, cx: &mut Context<Self>) -> AnyElement {
        if may_ask_lrclib(cx) {
            let search = Button::new("search-lyrics-now", texts::search_lyrics())
                .icon(Icon::Search)
                .press(cx.listener(|view, _, window, cx| view.open_search(window, cx)));
            return self.message(texts::no_lyrics(), None, vec![search], cx);
        }
        let hint = Some(texts::lrclib_offer());
        self.message(texts::no_lyrics(), hint, vec![use_lrclib_button()], cx)
    }

    fn waiting(&self, cx: &Context<Self>) -> AnyElement {
        let raised = Look::of(cx).raised;
        let bars = [0.8, 0.62, 0.9, 0.5].map(|share| {
            div()
                .h(u(self.sizes.line * 0.8))
                .w(u(self.width * share))
                .rounded(u(6.0))
                .bg(raised.opacity(0.7))
        });
        div()
            .id("lyrics-waiting")
            .test_support()
            .role(Role::Status)
            .aria_label(texts::loading())
            .p(u(self.sizes.edge))
            .flex()
            .flex_col()
            .gap(u(self.sizes.gap))
            .children(bars)
            .into_any_element()
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let song = Desk::of(cx).playing.read(cx).song().cloned();
        let words = song.as_deref().map(words_to_search).unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(texts::title_and_artist())
                .default_value(words)
        });
        cx.subscribe(&input, |view, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.search(cx);
            }
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        self.search = Some(Search {
            input,
            answer: None,
            asking: None,
        });
        if may_ask_lrclib(cx) {
            self.search(cx);
        }
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let text = search.input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let answer = Desk::of(cx).singing.read(cx).search(&text);
        search.answer = None;
        search.asking = Some(cx.spawn(async move |view, cx| {
            let answer = answer.await;
            let _ = view.update(cx, |view: &mut Self, cx| {
                if let Some(search) = &mut view.search {
                    search.answer = Some(answer);
                    search.asking = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn searching(&self, search: &Search, cx: &mut Context<Self>) -> AnyElement {
        let look = Look::of(cx);
        let (raised, muted) = (look.raised, look.muted);
        let corners = look.corners(8.0);
        let edge = self.sizes.edge;
        let field = div()
            .mx(u(edge - 6.0))
            .mb(Space::Near)
            .h(u(36.0))
            .px(Space::Tight)
            .flex()
            .flex_none()
            .items_center()
            .rounded(u(corners))
            .bg(raised.opacity(0.7))
            .edged(look)
            .child(
                Input::new(&search.input)
                    .appearance(false)
                    .aria_label(texts::title_and_artist())
                    .prefix(icon(Icon::Search, 16.0).text_color(muted)),
            );
        let body = if !may_ask_lrclib(cx) {
            let hint = Some(texts::lrclib_offer());
            self.message(texts::lrclib_is_off(), hint, vec![use_lrclib_button()], cx)
        } else {
            match &search.answer {
                _ if search.asking.is_some() => self.waiting(cx),
                None => div().into_any_element(),
                Some(Err(trouble)) => {
                    let again = Button::new("search-again", texts::try_again())
                        .press(cx.listener(|view, _, _, cx| view.search(cx)));
                    let why = Some(describe(trouble));
                    self.message(texts::search_failed(), why, vec![again], cx)
                }
                Some(Ok(found)) if found.is_empty() => {
                    let hint = Some(texts::nothing_found_hint());
                    self.message(texts::no_other_lyrics(), hint, Vec::new(), cx)
                }
                Some(Ok(found)) => self.matches(found, cx),
            }
        };
        div()
            .size_full()
            .pt(Space::Near)
            .flex()
            .flex_col()
            .child(field)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn matches(&self, found: &[LyricsMatch], cx: &mut Context<Self>) -> AnyElement {
        let look = Look::of(cx);
        let (raised, muted, corners) = (look.raised, look.muted, look.corners(8.0));
        let ring = focus_ring(cx);
        let rows: Vec<_> = found
            .iter()
            .enumerate()
            .map(|(number, found)| {
                let mut about = vec![found.artist.clone()];
                about.extend(found.album.clone());
                about.extend(found.length.map(|length| texts::clock(length).to_string()));
                let about: SharedString = about.join(" · ").into();
                let kind = match &found.lyrics.text {
                    text if text.has_word_times() => texts::times_for_words(),
                    LyricsText::Timed(_) => texts::times_for_lines(),
                    LyricsText::Plain(_) => texts::no_times(),
                    LyricsText::Instrumental => texts::instrumental(),
                };
                let title: SharedString = found.title.clone().into();
                let lyrics = found.lyrics.clone();
                div()
                    .id(("lyrics-match", number))
                    .role(Role::Button)
                    .aria_label(format!("{title}, {about}, {kind}"))
                    .tab_index(0)
                    .focus_visible(&ring)
                    .rounded(u(corners))
                    .px(Space::Near)
                    .py(Space::Near)
                    .cursor_pointer()
                    .hover(move |row| row.bg(raised.opacity(0.6)))
                    .on_press(cx.listener(move |view, _, window, cx| {
                        let lyrics = lyrics.clone();
                        let singing = Desk::of(cx).singing.clone();
                        singing.update(cx, |singing, cx| singing.choose(lyrics, cx));
                        view.close_search(window, cx);
                    }))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(TextSize::Note)
                            .text_color(muted)
                            .child(about),
                    )
                    .child(
                        div()
                            .text_size(TextSize::Small)
                            .text_color(muted)
                            .child(kind),
                    )
                    .test_support()
            })
            .collect();
        div()
            .id("lyrics-matches")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .px(u(self.sizes.edge - 8.0))
            .pb(Space::Part)
            .flex()
            .flex_col()
            .gap(Space::Hair)
            .children(rows)
            .into_any_element()
    }

    fn tools(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let singing = Desk::of(cx).singing.read(cx);
        let known = singing.known()?.clone();
        let is_timed = known.lyrics.as_ref()?.text.is_timed();
        let muted = Look::of(cx).muted;
        let is_searching = self.search.is_some();
        let step = |id, name, label, sign: i32| {
            IconButton::new(id, name, label)
                .size(14.0, 28.0)
                .press(move |event, _, cx| {
                    let step = if event.modifiers().shift {
                        LARGE_STEP_MS
                    } else {
                        SHIFT_STEP_MS
                    };
                    let singing = Desk::of(cx).singing.clone();
                    singing.update(cx, |singing, cx| singing.shift_later(sign * step, cx));
                })
        };
        let timing = is_timed.then(|| {
            div()
                .flex()
                .items_center()
                .child(step(
                    "lyrics-sooner",
                    Icon::Minus,
                    texts::lyrics_sooner(),
                    -1,
                ))
                .child(
                    div()
                        .min_w(u(58.0))
                        .flex()
                        .justify_center()
                        .text_size(TextSize::Note)
                        .text_color(muted)
                        .child(text_button(
                            texts::reset_lyrics_shift(shift_label(known.shift).to_string()),
                            "lyrics-shift",
                            shift_label(known.shift),
                            |_, _, cx| {
                                let singing = Desk::of(cx).singing.clone();
                                singing.update(cx, |singing, cx| singing.reset_shift(cx));
                            },
                            cx,
                        )),
                )
                .child(step("lyrics-later", Icon::Plus, texts::lyrics_later(), 1))
        });
        let back = known.is_chosen.then(|| {
            IconButton::new("lyrics-automatic", Icon::Undo, texts::automatic_lyrics())
                .size(16.0, 28.0)
                .press(|_, _, cx| {
                    let singing = Desk::of(cx).singing.clone();
                    singing.update(cx, |singing, cx| singing.start_over(cx));
                })
        });
        let search = IconButton::new("search-lyrics", Icon::Search, texts::search_lyrics())
            .size(16.0, 28.0)
            .on(is_searching)
            .press(cx.listener(move |view, _, window, cx| {
                if is_searching {
                    view.close_search(window, cx);
                } else {
                    view.open_search(window, cx);
                }
            }));
        Some(
            div()
                .flex_none()
                .h(u(40.0))
                .px(u(self.sizes.edge - 8.0))
                .flex()
                .items_center()
                .children(timing)
                .child(div().flex_1())
                .children(back)
                .child(search)
                .into_any_element(),
        )
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(search) = &self.search {
            return self.searching(search, cx);
        }
        let singing = Desk::of(cx).singing.read(cx);
        let (words, sung) = (singing.words().clone(), singing.sung());
        let known = match words {
            Words::Unasked => {
                return self.message(texts::nothing_playing(), None, Vec::new(), cx);
            }
            Words::Looking => return self.waiting(cx),
            Words::Trouble(trouble) => {
                let again = Button::new("lyrics-again", texts::try_again()).press(|_, _, cx| {
                    let singing = Desk::of(cx).singing.clone();
                    singing.update(cx, |singing, cx| singing.look_again(cx));
                });
                let why = Some(describe(&trouble));
                return self.message(texts::lyrics_failed(), why, vec![again], cx);
            }
            Words::Known(known) => known,
        };
        let Some(lyrics) = &known.lyrics else {
            return self.nothing_found(cx);
        };
        match &lyrics.text {
            LyricsText::Timed(lines) => {
                self.keep_line_in_view(sung, window, cx);
                self.timed(lyrics, lines, sung, window, cx)
            }
            LyricsText::Plain(lines) => self.plain(lyrics, lines, window, cx),
            LyricsText::Instrumental => self.message(texts::instrumental(), None, Vec::new(), cx),
        }
    }
}

impl Focusable for LyricsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LyricsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.body(window, cx);
        let is_scrolling = self.search.is_none();
        div()
            .id("lyrics")
            .role(Role::Group)
            .aria_label(texts::lyrics())
            .test_support()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .when(is_scrolling, |body| {
                        body.child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .bottom_0()
                                .w(u(12.0))
                                .child(Scrollbar::vertical(&self.scroll)),
                        )
                    }),
            )
            .children(self.tools(cx))
    }
}

fn may_ask_lrclib(cx: &App) -> bool {
    Desk::of(cx).singing.read(cx).may_ask_lrclib(cx)
}

fn use_lrclib_button() -> Button {
    Button::new("use-lrclib", texts::use_lrclib()).press(|_, _, cx| {
        Desk::change_settings(cx, |settings| settings.lrclib_lyrics = true);
    })
}

fn words_to_search(song: &Song) -> String {
    let artist = song.artists.first().map(|artist| artist.name.as_str());
    [Some(song.title.as_str()), artist]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

fn shift_label(shift: Shift) -> SharedString {
    if shift.ms() == 0 {
        return texts::in_time();
    }
    format!("{:+.2} s", f64::from(shift.ms()) / MS_IN_SECOND).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shift_shows_its_direction() {
        assert_eq!(shift_label(Shift::from_ms(250)), "+0.25 s");
        assert_eq!(shift_label(Shift::from_ms(-50)), "-0.05 s");
    }
}
