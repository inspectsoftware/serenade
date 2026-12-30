use std::{ops::Range, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, ClickEvent, Context, EmptyView, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Render, Role, ScrollStrategy, SharedString, Size,
    TestSupportExt, Window,
    base::{Scrollbar, VirtualListScrollHandle, v_virtual_list},
    div, point,
    prelude::*,
    px, size,
};
use serenade_core::queue::{AddedBy, Entry, EntryId, Queue};
use serenade_player::Command;

use super::{playlist_form, side_panel};
use crate::{
    arrangement::Side,
    desk::Desk,
    household,
    keys::{MoveDown, MoveUp, QUEUE, RemoveSong},
    menus,
    notices::{Notice, blocked},
    texts,
    theme::Look,
    ui::{
        EdgeExt, Icon, IconButton, PressExt, Space, TextSize, cover, focus_ring, heading, icon,
        prose, u, under_the_mouse,
    },
    views::{page::all_names, playlist_button::playlist_button},
};

const ROW: f32 = 54.0;
const HEAD: f32 = 34.0;
const ROWS_IN_PAGE: usize = 8;

pub struct QueuePanel {
    queue: Arc<Queue>,
    lines: Vec<Line>,
    sizes: Rc<Vec<Size<Pixels>>>,
    scale: f32,
    scroll: VirtualListScrollHandle,
    chosen: Option<EntryId>,
    target: Option<usize>,
    chosen_focus: FocusHandle,
    focus: FocusHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Song(EntryId, usize),
    Similar,
}

#[derive(Clone, Copy)]
struct Dragged(EntryId);

impl QueuePanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let playing = Desk::of(cx).playing.clone();
        cx.observe(&playing, |panel, _, cx| panel.follow(cx))
            .detach();
        let mut panel = Self {
            queue: Arc::default(),
            lines: Vec::new(),
            sizes: Rc::default(),
            scale: 0.0,
            scroll: VirtualListScrollHandle::new(),
            chosen: None,
            target: None,
            chosen_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
        };
        panel.follow(cx);
        panel
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let queue = Desk::of(cx).playing.read(cx).queue();
        if Arc::ptr_eq(queue, &self.queue) {
            return;
        }
        let queue = queue.clone();
        let has_moved_on =
            queue.current().map(|entry| entry.id) != self.queue.current().map(|entry| entry.id);
        self.lines = lines_of(&queue);
        self.queue = queue;
        self.scale = 0.0;
        if has_moved_on {
            self.show_current();
        }
        cx.notify();
    }

    pub fn show_current(&self) {
        let current = self.queue.current().map(|entry| entry.id);
        if let Some(line) = current.and_then(|current| self.line_of(current)) {
            self.scroll.scroll_to_item(line, ScrollStrategy::Center);
        }
    }

    fn line_of(&self, entry: EntryId) -> Option<usize> {
        self.lines
            .iter()
            .position(|line| matches!(line, Line::Song(id, _) if *id == entry))
    }

    fn place_of(&self, entry: EntryId) -> Option<usize> {
        self.lines.iter().find_map(|line| match line {
            Line::Song(id, place) if *id == entry => Some(*place),
            _ => None,
        })
    }

    fn at_place(&self, wanted: usize) -> Option<EntryId> {
        self.lines.iter().find_map(|line| match line {
            Line::Song(id, place) if *place == wanted => Some(*id),
            _ => None,
        })
    }

    fn choose(&mut self, place: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.at_place(place) else {
            return;
        };
        self.chosen = Some(entry);
        if let Some(line) = self.line_of(entry) {
            self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
        }
        window.focus(&self.chosen_focus, cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if key == "menu" || (key == "f10" && modifiers.shift) {
            if let Some(entry) = self.chosen {
                let place = self.scroll.base_handle().bounds();
                self.open_menu(entry, point(place.center().x, place.center().y), window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if modifiers.modified() || self.queue.is_empty() {
            return;
        }
        let last = self.queue.len() - 1;
        let now = self.chosen.and_then(|chosen| self.place_of(chosen));
        let current = || self.place_of(self.queue.current()?.id);
        let from = now.or_else(current).unwrap_or(0);
        let to = match key {
            _ if now.is_none() && matches!(key, "up" | "down") => from,
            "up" => from.saturating_sub(1),
            "down" => (from + 1).min(last),
            "pageup" => from.saturating_sub(ROWS_IN_PAGE),
            "pagedown" => (from + ROWS_IN_PAGE).min(last),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        cx.stop_propagation();
        self.choose(to, window, cx);
    }

    fn shift(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.chosen else {
            return;
        };
        let Some(place) = self.place_of(entry) else {
            return;
        };
        let Some(place) = place.checked_add_signed(step) else {
            return;
        };
        if place < self.queue.len() {
            Desk::play(cx, Command::MoveEntry { entry, place });
            window.focus(&self.chosen_focus, cx);
        }
    }

    fn remove(&mut self, entry: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.place_of(entry).unwrap_or(0);
        let next = self
            .at_place(place + 1)
            .or_else(|| self.at_place(place.checked_sub(1)?));
        if self.chosen == Some(entry) {
            self.chosen = next;
            if next.is_some() {
                window.focus(&self.chosen_focus, cx);
            }
        }
        Desk::play(cx, Command::Remove(vec![entry]));
    }

    fn open_menu(
        &mut self,
        entry: EntryId,
        at: gpui_kit::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chosen = Some(entry);
        cx.notify();
        if let Some(song) = self.queue.entry(entry).map(|entry| entry.song.clone()) {
            let told = texts::more_about(song.title.clone());
            menus::show(told, at, window, cx, |menu, window, cx| {
                let remove = move |_: &mut Window, cx: &mut gpui_kit::App| {
                    Desk::play(cx, Command::Remove(vec![entry]));
                };
                let remove = menus::entry(Icon::Close, texts::remove_from_queue(), remove);
                menus::for_song(menu.item(remove), &song, window, cx)
            });
        }
    }

    fn drop_on(&mut self, entry: EntryId, place: usize, cx: &mut Context<Self>) {
        self.target = None;
        let from = self.place_of(entry);
        let place = match from {
            Some(from) if from < place => place - 1,
            _ => place,
        };
        if from != Some(place) {
            Desk::play(cx, Command::MoveEntry { entry, place });
        }
        cx.notify();
    }

    fn clear(cx: &mut Context<Self>) {
        Desk::play(cx, Command::Clear);
        Notice::news(texts::queue_cleared())
            .button(texts::undo(), |_, cx| Desk::play(cx, Command::UndoClear))
            .show(cx);
    }

    fn save(&self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if household::of(cx).signed_in().is_none() {
            let notice = Notice::news(texts::playlists_need_account());
            notice.offering_sign_in().show(cx);
            return;
        }
        let songs = self.queue.entries().map(|entry| entry.song.id.clone());
        playlist_form::create(event.position(), songs.collect(), window, cx);
    }

    fn fit(&mut self, window: &Window) {
        let scale = window.rem_size() / px(16.0);
        if self.scale == scale {
            return;
        }
        self.scale = scale;
        let heights = self.lines.iter().map(|line| match line {
            Line::Song(..) => ROW,
            Line::Similar => HEAD,
        });
        self.sizes = Rc::new(
            heights
                .map(|height| size(px(0.0), px(height * scale)))
                .collect(),
        );
    }

    fn lines(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let lines: Vec<_> = self.lines.get(range).unwrap_or_default().to_vec();
        let queue = self.queue.clone();
        lines
            .into_iter()
            .map(|line| match line {
                Line::Song(id, place) => match queue.entry(id) {
                    Some(entry) => self.row(entry, place, window, cx),
                    None => div().into_any_element(),
                },
                Line::Similar => div()
                    .h(u(HEAD))
                    .px(Space::Wide)
                    .flex()
                    .items_end()
                    .pb(Space::Close)
                    .text_size(TextSize::Note)
                    .text_color(Look::of(cx).muted)
                    .child(heading(texts::similar_songs()))
                    .into_any_element(),
            })
            .collect()
    }

    fn row(
        &mut self,
        entry: &Entry,
        place: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = entry.id;
        let song = &entry.song;
        let is_now = self.queue.current().is_some_and(|current| current.id == id);
        let look = Look::of(cx);
        let (raised, muted, accent) = (look.raised, look.muted, look.accent);
        let (corners, cover_corners) = (look.corners(8.0), look.corners(7.0));
        let is_signed_in = household::of(cx).signed_in().is_some();
        let reason = entry.blocked.map(|why| blocked(why, is_signed_in));
        let second = reason.clone().unwrap_or_else(|| all_names(&song.artists));
        let title: SharedString = song.title.clone().into();
        let label: SharedString = format!("{title}, {second}").into();
        let group = SharedString::from(format!("entry-{}", id.0));
        let is_target = self.target == Some(place);
        let row = div()
            .id(("entry", id.0 as usize))
            .group(group.clone())
            .role(Role::ListItem)
            .aria_label(label)
            .aria_position_in_set(place + 1)
            .aria_size_of_set(self.queue.len())
            .test_support()
            .when(self.chosen == Some(id), |row| {
                row.track_focus(&self.chosen_focus)
            })
            .focus_visible(focus_ring(cx))
            .relative()
            .mx(Space::Part)
            .h(u(ROW - 2.0))
            .px(Space::Near)
            .flex()
            .items_center()
            .gap(Space::Part)
            .rounded(u(corners))
            .cursor_pointer()
            .when(is_now, |row| row.bg(raised.opacity(0.85)).marked(look))
            .hover(move |row| row.bg(raised.opacity(0.6)))
            .when(reason.is_some(), |row| row.opacity(0.5))
            .on_press(cx.listener(move |panel, _, _, cx| {
                panel.chosen = Some(id);
                Desk::play(cx, Command::PlayEntry(id));
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |panel, event: &MouseDownEvent, window, cx| {
                    panel.open_menu(id, event.position, window, cx);
                }),
            )
            .on_drag(Dragged(id), |_, _, _, cx| cx.new(|_| EmptyView))
            .on_drag_move(cx.listener(
                move |panel, event: &gpui_kit::DragMoveEvent<Dragged>, _, cx| {
                    let bounds = event.bounds;
                    let at = event.event.position;
                    if bounds.contains(&at) {
                        let is_below = at.y > bounds.center().y;
                        let target = Some(place + usize::from(is_below));
                        if panel.target != target {
                            panel.target = target;
                            cx.notify();
                        }
                    }
                },
            ))
            .on_drop(cx.listener(move |panel, dragged: &Dragged, _, cx| {
                let target = panel.target.unwrap_or(place);
                panel.drop_on(dragged.0, target, cx);
            }))
            .child(cover(song.cover.as_ref(), 40.0, cover_corners, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(is_now, |title| title.text_color(accent))
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(TextSize::Note)
                            .text_color(muted)
                            .child(second),
                    ),
            )
            .when(is_now, |row| {
                row.child(icon(Icon::Playing, 16.0).text_color(accent))
            })
            .child(under_the_mouse(
                group.clone(),
                playlist_button(("playlist", id.0 as usize), song)
                    .size(15.0, 26.0)
                    .without_tab_stop(),
            ))
            .child(under_the_mouse(
                group,
                IconButton::new(
                    ("remove", id.0 as usize),
                    Icon::Close,
                    texts::remove_from_queue(),
                )
                .told_as(texts::remove_it_from_queue(song.title.clone()))
                .size(14.0, 26.0)
                .without_tab_stop()
                .press(cx.listener(move |panel, _, window, cx| {
                    panel.remove(id, window, cx);
                })),
            ))
            .when(is_target, |row| row.child(drop_line(accent).top(u(-2.0))))
            .when(self.target == Some(place + 1), |row| {
                row.child(drop_line(accent).bottom(u(-2.0)))
            });
        div().h(u(ROW)).child(row).into_any_element()
    }
}

impl Focusable for QueuePanel {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for QueuePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit(window);
        if !cx.has_active_drag() {
            self.target = None;
        }
        let count = self.queue.len();
        let muted = Look::of(cx).muted;
        let is_on_row = self.chosen.is_some() && self.chosen_focus.is_focused(window);
        let is_finding = Desk::of(cx).playing.read(cx).now().is_finding_similar;
        let about = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .ml(Space::Near)
                    .text_size(TextSize::Note)
                    .text_color(muted)
                    .child(prose(if is_finding {
                        texts::finding_similar()
                    } else {
                        texts::songs(count)
                    })),
            )
            .child(
                IconButton::new("save-queue", Icon::Playlist, texts::save_queue())
                    .off_because((count == 0).then(texts::queue_is_empty))
                    .press(cx.listener(|panel, event, window, cx| panel.save(event, window, cx))),
            )
            .child(
                IconButton::new("clear-queue", Icon::Clear, texts::clear_queue())
                    .off_because((count == 0).then(texts::queue_is_empty))
                    .press(cx.listener(|_, _, _, cx| Self::clear(cx))),
            );
        let head = side_panel::head(Side::Queue, about.into_any_element(), cx);
        let body = if count == 0 {
            div()
                .p(Space::Wide)
                .text_color(muted)
                .child(prose(texts::queue_is_empty()))
                .child(
                    div()
                        .mt(Space::Close)
                        .child(prose(texts::queue_empty_hint())),
                )
                .into_any_element()
        } else {
            div()
                .relative()
                .size_full()
                .child(
                    v_virtual_list(cx.entity(), "entries", self.sizes.clone(), Self::lines)
                        .track_scroll(&self.scroll),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(u(12.0))
                        .child(Scrollbar::vertical(self.scroll.base_handle())),
                )
                .into_any_element()
        };
        div()
            .id("queue-panel")
            .key_context(QUEUE)
            .role(Role::Complementary)
            .aria_label(texts::queue_title())
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .when(!is_on_row, |panel| panel.track_focus(&self.focus))
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|panel, _: &MoveUp, window, cx| panel.shift(-1, window, cx)))
            .on_action(cx.listener(|panel, _: &MoveDown, window, cx| panel.shift(1, window, cx)))
            .on_action(cx.listener(|panel, _: &RemoveSong, window, cx| {
                if let Some(entry) = panel.chosen {
                    panel.remove(entry, window, cx);
                }
            }))
            .child(head)
            .child(div().flex_1().min_h_0().child(body))
    }
}

fn drop_line(colour: gpui_kit::Hsla) -> gpui_kit::Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .h(u(2.0))
        .rounded_full()
        .bg(colour)
}

fn lines_of(queue: &Queue) -> Vec<Line> {
    let mut lines = Vec::with_capacity(queue.len() + 1);
    let mut was_similar = false;
    for (place, entry) in queue.entries().enumerate() {
        let is_similar = entry.added_by == AddedBy::Radio;
        if is_similar && !was_similar && place > 0 {
            lines.push(Line::Similar);
        }
        was_similar = is_similar;
        lines.push(Line::Song(entry.id, place));
    }
    lines
}
