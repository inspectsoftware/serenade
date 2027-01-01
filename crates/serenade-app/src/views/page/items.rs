use std::ops::Range;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, DragMoveEvent, ElementId, EmptyView, FontWeight,
    MouseButton, MouseDownEvent, Role, ScrollHandle, SharedString, Stateful, TestSupportExt,
    Window, component::menu::PopupMenu, div, prelude::*, px, relative,
};
use serenade_core::{
    catalogue::{Collection, CollectionKind, Cover, Item, Named, Song},
    settings::ListKind,
};
use serenade_player::Order;

use super::{
    PageView, State,
    content::{Column, Section, Sort, is_round},
    header::names,
    own::DraggedRow,
    plan::{
        At, Columns, GAP, HeaderShape, PICK_GAP, PICKS_IN_COLUMN, ROW, TILE, TILE_GAP,
        card_columns, cell, pick_columns, tile_columns,
    },
};
use crate::{
    desk::Desk,
    downloads, menus,
    notices::Notice,
    playing::{How, describe},
    router::{self, Route},
    texts,
    theme::Look,
    ui::{
        Button, ControlExt, EdgeExt, Edges, Icon, IconButton, PressExt, Space, TextSize, cover,
        focus_ring, icon, link_told_as, prose, scrolling_sideways, text_button, u, under_the_mouse,
        wide_cover,
    },
    views::{heart::heart, playlist_button::playlist_button},
};

const NUMBER: f32 = 36.0;
pub(super) const PLAYS: f32 = 110.0;
pub(super) const LENGTH: f32 = 56.0;
pub(super) const MORE: f32 = 32.0;
pub(super) const HEART: f32 = 30.0;
const SMALL_HEART: f32 = 24.0;
const SHELF: &str = "shelf";

struct Words {
    title: SharedString,
    second: SharedString,
    label: SharedString,
}

impl PageView {
    fn section(&self, number: usize) -> Option<&Section> {
        self.content()?.sections.get(number)
    }

    pub(super) fn section_title(&mut self, number: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(section) = self.section(number) else {
            return div().into_any_element();
        };
        let title: SharedString = match &section.title {
            Some(title) => title.clone().into(),
            None => texts::best_match(),
        };
        let (more, can_retry) = (section.more.clone(), section.can_retry);
        let strip = self.strips.get(&number).cloned();
        let is_unfolded = section.is_unfolded;
        let is_artist = self.kind == Some(ListKind::Artist);
        let can_unfold = is_artist && section.can_unfold(self.width());
        let arrows = strip.filter(|strip| !is_unfolded && strip.max_offset().x > px(1.0));
        let hides = self.title_to_hide(number);
        div()
            .group(SHELF)
            .flex()
            .items_center()
            .gap(Space::Tight)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(TextSize::Section)
                    .font_weight(FontWeight::SEMIBOLD)
                    .id(("title", number))
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .test_support()
                    .child(title.clone()),
            )
            .when_some(more, |line, route| {
                let look = Look::of(cx);
                line.child(
                    div()
                        .text_size(TextSize::Note)
                        .text_color(look.muted)
                        .mr(Space::Close)
                        .child(link_told_as(
                            texts::show_all_of(title.to_string()),
                            ("all", number),
                            texts::show_all(),
                            move |_, _, cx| router::open(route.clone(), cx),
                            cx,
                        )),
                )
            })
            .when(can_unfold || is_unfolded, |line| {
                line.child(
                    div()
                        .text_size(TextSize::Note)
                        .text_color(Look::of(cx).muted)
                        .mr(Space::Close)
                        .child(self.unfold_button(number, title.to_string(), is_unfolded, cx)),
                )
            })
            .when(can_retry, |line| {
                let muted = Look::of(cx).muted;
                let retry = |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    downloads::order(Order::TryAgain, cx);
                };
                let label = texts::try_again();
                let retry = text_button(label.clone(), "retry-missing", label, retry, cx);
                line.child(
                    div()
                        .text_size(TextSize::Note)
                        .text_color(muted)
                        .child(retry),
                )
            })
            .when_some(hides, |line, title| {
                let hide = IconButton::new(("hide", number), Icon::Hide, texts::hide_shelf())
                    .told_as(texts::hide_shelf_named(title.clone()))
                    .size(16.0, 30.0)
                    .without_tab_stop()
                    .press(move |_, _, cx| hide_shelf(title.clone(), cx));
                line.child(under_the_mouse(SHELF, hide))
            })
            .when_some(arrows, |line, strip| {
                let (name, strip) = (title.to_string(), &strip);
                let back = self.arrow(number, false, strip, cx);
                let forward = self.arrow(number, true, strip, cx);
                line.child(back.told_as(texts::scroll_back_in(name.clone())))
                    .child(forward.told_as(texts::scroll_forward_in(name)))
            })
            .into_any_element()
    }

    fn unfold_button(
        &self,
        number: usize,
        title: String,
        is_unfolded: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (told, label) = if is_unfolded {
            (texts::show_less_of(title), texts::show_less())
        } else {
            (texts::show_all_of(title), texts::show_all())
        };
        let page = cx.entity().downgrade();
        let turn = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let _ = page.update(cx, |page, cx| page.unfold(number, !is_unfolded, cx));
        };
        text_button(told, ("all", number), label, turn, cx)
    }

    fn unfold(&mut self, number: usize, is_unfolded: bool, cx: &mut Context<Self>) {
        if let State::Ready(content) = &mut self.state
            && let Some(section) = content.sections.get_mut(number)
        {
            section.unfold(is_unfolded);
            self.planned_for = None;
            cx.notify();
        }
    }

    pub(super) fn title_to_hide(&self, number: usize) -> Option<String> {
        let title = self.section(number)?.title.clone();
        title.filter(|_| self.route == Route::Home)
    }

    pub(super) fn with_hiding(&self, menu: PopupMenu, at: At) -> PopupMenu {
        let Some(title) = self.title_to_hide(at.section) else {
            return menu;
        };
        let label = texts::hide_shelf_named(title.clone());
        let hide = move |_: &mut Window, cx: &mut App| hide_shelf(title.clone(), cx);
        let has_more = !menu.is_empty();
        menu.when(has_more, PopupMenu::separator)
            .item(menus::entry(Icon::Hide, label, hide))
    }

    fn arrow(
        &self,
        number: usize,
        forward: bool,
        strip: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> IconButton {
        let (name, icon, label) = if forward {
            ("forward", Icon::Right, texts::scroll_forward())
        } else {
            ("back", Icon::Left, texts::scroll_back())
        };
        let is_at_end = if forward {
            strip.offset().x <= px(1.0) - strip.max_offset().x
        } else {
            strip.offset().x >= px(-1.0)
        };
        IconButton::new((name, number), icon, label)
            .size(18.0, 30.0)
            .off_because(is_at_end.then(texts::no_more_this_way))
            .press(cx.listener(move |page, _, window, cx| page.slide(number, forward, window, cx)))
    }

    pub(super) fn strip(
        &mut self,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.width();
        let Some(section) = self.section(number) else {
            return div().into_any_element();
        };
        let is_wide = section.layout == super::Layout::Strip { is_wide: true };
        let count = section.items.len();
        let card = cell(width, card_columns(width, is_wide), GAP);
        let handle = self.strips.entry(number).or_default().clone();
        let cards: Vec<_> = (0..count)
            .map(|item| {
                let at = At {
                    section: number,
                    item,
                };
                self.card(at, card, is_wide, window, cx)
            })
            .collect();
        strip_of(number, &handle, GAP)
            .children(cards)
            .into_any_element()
    }

    pub(super) fn picks(
        &mut self,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.width();
        let count = self
            .section(number)
            .map_or(0, |section| section.items.len());
        let column = cell(width, pick_columns(width), PICK_GAP);
        let handle = self.strips.entry(number).or_default().clone();
        let columns: Vec<_> = (0..count)
            .step_by(PICKS_IN_COLUMN)
            .map(|first| {
                let rows = (first..(first + PICKS_IN_COLUMN).min(count)).map(|item| {
                    let at = At {
                        section: number,
                        item,
                    };
                    self.comfortable_row(at, None, window, cx)
                });
                let rows: Vec<_> = rows.collect();
                div().flex_none().w(u(column)).children(rows)
            })
            .collect();
        strip_of(number, &handle, PICK_GAP)
            .children(columns)
            .into_any_element()
    }

    pub(super) fn cells(
        &mut self,
        number: usize,
        items: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.width();
        let layout = self.section(number).map(|section| section.layout);
        let is_wide = layout == Some(super::Layout::Cards { is_wide: true });
        let is_tiles = layout == Some(super::Layout::Tiles);
        let (columns, gap) = if is_tiles {
            (tile_columns(width), TILE_GAP)
        } else {
            (card_columns(width, is_wide), GAP)
        };
        let size = cell(width, columns, gap);
        let cells: Vec<_> = items
            .map(|item| {
                let at = At {
                    section: number,
                    item,
                };
                if is_tiles {
                    self.tile(at, size, cx)
                } else {
                    self.card(at, size, is_wide, window, cx)
                }
            })
            .collect();
        div().flex().gap(u(gap)).children(cells).into_any_element()
    }

    fn pressable(
        &self,
        element: Div,
        name: &'static str,
        at: At,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        element
            .id(id_of(name, at))
            .role(Role::ListItem)
            .aria_label(label)
            .when_some(self.details(at, cx), |element, details| {
                element.aria_description(details)
            })
            .when(self.has_cursor(at), |element| {
                element.track_focus(&self.cursor_focus)
            })
            .focus_visible(focus_ring(cx))
            .cursor_pointer()
            .active(|element| element.opacity(0.85))
            .on_press(cx.listener(move |page, event: &ClickEvent, _, cx| {
                if event.click_count() < 2 {
                    page.activate(at, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |page, event: &MouseDownEvent, window, cx| {
                    page.open_menu(at, event.position, window, cx);
                }),
            )
            .when(self.can_arrange(at, cx), |row| {
                self.arrangeable(row, at, cx)
            })
            .test_support()
            .followed()
            .into_any_element()
    }

    /// What the row shows of its song next to the names.
    fn details(&self, at: At, cx: &App) -> Option<SharedString> {
        let item = self.item(at)?;
        let song = as_song(item)?;
        let details = [
            self.is_now(item).then(texts::now_playing_title),
            self.why_missing(song, cx),
            song.explicit.then(texts::explicit),
            song.album.as_ref().map(|album| album.name.clone().into()),
            length_of(Some(song)),
        ];
        let details: Vec<_> = details.into_iter().flatten().collect();
        (!details.is_empty()).then(|| details.join(", ").into())
    }

    fn arrangeable(&self, row: Stateful<Div>, at: At, cx: &mut Context<Self>) -> Stateful<Div> {
        let accent = Look::of(cx).accent;
        let below = At {
            item: at.item + 1,
            ..at
        };
        let is_last = self.item(below).is_none();
        let line = || {
            div()
                .absolute()
                .left_0()
                .right_0()
                .h(u(2.0))
                .rounded_full()
                .bg(accent)
        };
        row.relative()
            .on_drag(DraggedRow(at), |_, _, _, cx| cx.new(|_| EmptyView))
            .on_drag_move(
                cx.listener(move |page, event: &DragMoveEvent<DraggedRow>, _, cx| {
                    let (bounds, mouse) = (event.bounds, event.event.position);
                    if !bounds.contains(&mouse) {
                        return;
                    }
                    let is_below = mouse.y > bounds.center().y;
                    let target = Some(if is_below { below } else { at });
                    if page.target != target {
                        page.target = target;
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(move |page, dragged: &DraggedRow, _, cx| {
                let target = page.target.take().unwrap_or(at);
                if target.section == dragged.0.section {
                    page.move_row(dragged.0, target.item, cx);
                }
                cx.notify();
            }))
            .when(self.target == Some(at), |row| {
                row.child(line().top(u(-1.0)))
            })
            .when(is_last && self.target == Some(below), |row| {
                row.child(line().bottom(u(-1.0)))
            })
    }

    fn heart_cell(
        &self,
        at: At,
        song: Option<&Song>,
        [picture, room]: [f32; 2],
        group: &SharedString,
        cx: &Context<Self>,
    ) -> Div {
        let cell = div().flex_none().w(u(room));
        let Some(song) = song else {
            return cell;
        };
        let (button, is_liked) = heart(id_of("like", at), song, cx);
        let button = button.size(picture, room).without_tab_stop();
        if is_liked {
            cell.child(button)
        } else {
            cell.child(under_the_mouse(group.clone(), button))
        }
    }

    fn playlist_cell(at: At, song: Option<&Song>, [picture, room]: [f32; 2]) -> Div {
        let button = song.map(|song| {
            let button = playlist_button(id_of("playlist", at), song);
            button.size(picture, room).without_tab_stop()
        });
        div().flex_none().w(u(room)).children(button)
    }

    fn card(
        &mut self,
        at: At,
        size: f32,
        is_wide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = self.item(at).cloned() else {
            return div().into_any_element();
        };
        let words = words_of(&item);
        let is_round = is_round(&item);
        let is_now = self.is_now(&item);
        let look = Look::of(cx);
        let (muted, accent, card_corners) = (look.muted, look.accent, look.corners(10.0));
        let corners = if is_round { size / 2.0 } else { card_corners };
        let picture = if is_wide {
            wide_cover(cover_of(&item), size, corners, window, cx)
        } else {
            cover(cover_of(&item), size, corners, window, cx)
        };
        let group = SharedString::from(format!("card-{}-{}", at.section, at.item));
        let can_play = matches!(&item, Item::Song(_))
            || matches!(&item, Item::Collection(collection) if collection.plays.is_some());
        let element = div()
            .group(group.clone())
            .flex_none()
            .w(u(size))
            .rounded(u(card_corners))
            .child(div().relative().child(picture).when(can_play, |frame| {
                frame.child(
                    div()
                        .absolute()
                        .right(u(8.0))
                        .bottom(u(8.0))
                        .child(under_the_mouse(group, self.card_play(at, &item, cx))),
                )
            }))
            .child(
                div()
                    .mt(Space::Near)
                    .when(is_round, |text| text.text_center())
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(is_now, |title| title.text_color(accent))
                            .child(words.title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(TextSize::Note)
                            .text_color(muted)
                            .child(words.second),
                    ),
            );
        self.pressable(element, "card", at, words.label, cx)
    }

    fn card_play(&self, at: At, item: &Item, cx: &mut Context<Self>) -> IconButton {
        let title = words_of(item).title.to_string();
        let button = IconButton::new(id_of("play", at), Icon::Play, texts::play())
            .told_as(texts::play_it(title))
            .size(18.0, 38.0)
            .main();
        match item {
            Item::Collection(Collection {
                plays: Some(list),
                title,
                link,
                ..
            }) => {
                let (list, origin) = (
                    list.clone(),
                    Named {
                        name: title.clone(),
                        page: Some(link.id.clone()),
                    },
                );
                button.press(move |_, _, cx| {
                    menus::play_list(&list, origin.clone(), How::InOrder, cx);
                })
            }
            _ => button.press(cx.listener(move |page, _, _, cx| page.activate(at, cx))),
        }
    }

    fn tile(&mut self, at: At, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.item(at) else {
            return div().into_any_element();
        };
        let words = words_of(item);
        let look = Look::of(cx);
        let raised = look.raised;
        let element = div()
            .flex_none()
            .w(u(size))
            .h(u(TILE))
            .px(Space::Part)
            .flex()
            .items_center()
            .rounded(u(look.corners(8.0)))
            .bg(raised.opacity(0.75))
            .edged(look)
            .hover(move |tile| tile.bg(raised))
            .font_weight(FontWeight::MEDIUM)
            .child(div().truncate().child(words.title));
        self.pressable(element, "tile", at, words.label, cx)
    }

    pub(super) fn best(
        &mut self,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = At {
            section: number,
            item: 0,
        };
        let Some(item) = self.item(at).cloned() else {
            return div().into_any_element();
        };
        let words = words_of(&item);
        let look = Look::of(cx);
        let (raised, muted) = (look.raised, look.muted);
        let (own_corners, cover_corners) = (look.corners(12.0), look.corners(10.0));
        let corners = if is_round(&item) { 44.0 } else { cover_corners };
        let element = div()
            .h(u(112.0))
            .p(Space::Part)
            .flex()
            .items_center()
            .gap(Space::Block)
            .rounded(u(own_corners))
            .bg(raised.opacity(0.6))
            .edged(look)
            .hover(move |card| card.bg(raised.opacity(0.85)))
            .child(cover(cover_of(&item), 88.0, corners, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(TextSize::Head)
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(words.title),
                    )
                    .child(div().text_color(muted).truncate().child(words.second)),
            )
            .child(self.card_play(at, &item, cx));
        self.pressable(element, "best", at, words.label, cx)
    }

    pub(super) fn row(
        &mut self,
        at: At,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.planned_for.is_some_and(|(room, _)| room.is_compact) {
            return self.compact_row(at, cx);
        }
        let columns = self.columns(at.section);
        self.comfortable_row(at, columns, window, cx)
    }

    fn columns(&self, section: usize) -> Option<Columns> {
        let is_album = self.kind == Some(ListKind::Album);
        let section = self.section(section)?;
        Some(Columns::fitting(section, self.width(), is_album))
    }

    fn comfortable_row(
        &mut self,
        at: At,
        columns: Option<Columns>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = self.item(at).cloned() else {
            return div().into_any_element();
        };
        let words = words_of(&item);
        let is_now = self.is_now(&item);
        let is_album = self.kind == Some(ListKind::Album);
        let look = Look::of(cx);
        let (raised, muted, accent) = (look.raised, look.muted, look.accent);
        let edges = Edges::from(look);
        let (corners, cover_corners) = (look.corners(8.0), look.corners(7.0));
        let start = if is_album {
            self.number(at, is_now, cx)
        } else {
            let corners = if is_round(&item) { 22.0 } else { cover_corners };
            cover(cover_of(&item), 44.0, corners, window, cx)
        };
        let song = as_song(&item);
        let can_play = song.is_none_or(|song| song.playable);
        let is_explicit = song.is_some_and(|song| song.explicit);
        let why_missing = song.and_then(|song| self.why_missing(song, cx));
        let second = why_missing.unwrap_or_else(|| second_line(&item, columns));
        let mark = song.and_then(|song| self.mark(song, cx));
        let group = SharedString::from(format!("row-{}-{}", at.section, at.item));
        let playlist = Self::playlist_cell(at, song, [16.0, HEART]);
        let element = div()
            .group(group.clone())
            .h(u(ROW))
            .px(Space::Near)
            .flex()
            .items_center()
            .gap(Space::Part)
            .rounded(u(corners))
            .when(is_now, |row| row.bg(raised.opacity(0.85)).marked(edges))
            .hover(move |row| row.bg(raised.opacity(0.6)))
            .when(!can_play, |row| row.opacity(0.5))
            .child(start)
            .child(
                div()
                    .flex_1()
                    .flex_basis(relative(0.5))
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(is_now, |title| title.text_color(accent))
                            .child(words.title.clone()),
                    )
                    .when(
                        is_explicit || mark.is_some() || !second.is_empty(),
                        |text| {
                            text.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(Space::Close)
                                    .text_size(TextSize::Note)
                                    .text_color(muted)
                                    .children(mark)
                                    .when(is_explicit, |line| line.child(explicit(cx)))
                                    .child(div().truncate().child(second)),
                            )
                        },
                    ),
            )
            .when_some(columns, |row, columns| {
                let heart = self.heart_cell(at, song, [16.0, HEART], &group, cx);
                let song = song.cloned();
                row.when(columns.album, |row| {
                    let album = song.as_ref().and_then(|song| song.album.clone());
                    row.child(
                        div()
                            .flex_1()
                            .flex_basis(relative(0.28))
                            .min_w_0()
                            .text_size(TextSize::Note)
                            .text_color(muted)
                            .children(album.map(|album| names("album", &[album]))),
                    )
                })
                .when(columns.plays, |row| {
                    let plays = note_of(song.as_ref()).unwrap_or_default();
                    row.child(end_cell(PLAYS, plays).text_color(muted))
                })
                .when(columns.length, |row| {
                    let length = length_of(song.as_ref()).unwrap_or_default();
                    row.child(end_cell(LENGTH, length).text_color(muted))
                })
                .child(heart)
            })
            .child(playlist)
            .child(
                div()
                    .w(u(MORE))
                    .child(under_the_mouse(group, self.more_of(at, words.title, cx))),
            );
        self.pressable(element, "row", at, words.label, cx)
    }

    fn compact_row(&mut self, at: At, cx: &mut Context<Self>) -> AnyElement {
        let (Some(item), Some(columns)) = (self.item(at).cloned(), self.columns(at.section)) else {
            return div().into_any_element();
        };
        let words = words_of(&item);
        let is_now = self.is_now(&item);
        let look = Look::of(cx);
        let (raised, muted, accent) = (look.raised, look.muted, look.accent);
        let song = as_song(&item).cloned();
        let can_play = song.as_ref().is_none_or(|song| song.playable);
        let artist = song
            .as_ref()
            .map_or(words.second.clone(), |song| all_names(&song.artists));
        let album = song.as_ref().and_then(|song| song.album.as_ref());
        let album = album.map_or_else(dash, |album| album.name.clone().into());
        let group = SharedString::from(format!("row-{}-{}", at.section, at.item));
        let mark = song.as_ref().and_then(|song| self.mark(song, cx));
        let heart = self.heart_cell(at, song.as_ref(), [13.0, SMALL_HEART], &group, cx);
        let playlist = Self::playlist_cell(at, song.as_ref(), [13.0, SMALL_HEART]);
        let element = div()
            .group(group)
            .h(u(super::plan::COMPACT_ROW))
            .px(Space::Near)
            .flex()
            .items_center()
            .gap(Space::Part)
            .rounded(u(look.corners(5.0)))
            .text_size(TextSize::Note)
            .when(is_now, |row| row.bg(raised.opacity(0.85)).marked(look))
            .hover(move |row| row.bg(raised.opacity(0.6)))
            .when(!can_play, |row| row.opacity(0.5))
            .child(self.number(at, is_now, cx))
            .child(
                stretch(0.4)
                    .flex()
                    .items_center()
                    .gap(Space::Close)
                    .font_weight(FontWeight::MEDIUM)
                    .when(is_now, |title| title.text_color(accent))
                    .child(div().truncate().child(words.title.clone()))
                    .children(mark),
            )
            .when(columns.artist, |row| {
                row.child(text_cell(0.27, artist).text_color(muted))
            })
            .when(columns.album, |row| {
                row.child(text_cell(0.27, album).text_color(muted))
            })
            .when(columns.plays, |row| {
                let plays = note_of(song.as_ref()).unwrap_or_else(dash);
                row.child(end_cell(PLAYS, plays).text_color(muted))
            })
            .when(columns.length, |row| {
                let length = length_of(song.as_ref()).unwrap_or_else(dash);
                row.child(end_cell(LENGTH, length).text_color(muted))
            })
            .child(heart)
            .child(playlist);
        self.pressable(element, "row", at, words.label, cx)
    }

    pub(super) fn table_head(&mut self, number: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(columns) = self.columns(number) else {
            return div().into_any_element();
        };
        let waiting = self.sorts_soon(number);
        let sorted = self
            .section(number)
            .and_then(|section| Some(section.sorted.as_ref()?.sort));
        let sort = waiting.or(sorted);
        let look = Look::of(cx);
        let line = look.line();
        let head =
            |column, label, cx: &mut Context<Self>| self.head(number, column, label, sort, cx);
        div()
            .h(u(super::plan::TABLE_HEAD))
            .px(Space::Near)
            .flex()
            .items_center()
            .gap(Space::Part)
            .border_b_1()
            .border_color(line)
            .text_size(TextSize::Small)
            .text_color(look.muted)
            .child(end_cell(NUMBER, "#".into()))
            .child(stretch(0.4).child(head(Column::Title, texts::column_title(), cx)))
            .when(columns.artist, |row| {
                row.child(stretch(0.27).child(head(Column::Artist, texts::column_artist(), cx)))
            })
            .when(columns.album, |row| {
                row.child(stretch(0.27).child(head(Column::Album, texts::column_album(), cx)))
            })
            .when(columns.plays, |row| {
                let head = head(Column::Plays, texts::column_plays(), cx);
                row.child(fixed(PLAYS).justify_end().child(head))
            })
            .when(columns.length, |row| {
                let head = head(Column::Length, texts::column_length(), cx);
                row.child(fixed(LENGTH).justify_end().child(head))
            })
            .child(fixed(SMALL_HEART))
            .child(fixed(SMALL_HEART))
            .into_any_element()
    }

    fn head(
        &self,
        number: usize,
        column: Column,
        label: SharedString,
        sort: Option<Sort>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let direction = sort
            .filter(|sort| sort.by == column)
            .map(|sort| sort.is_descending);
        let name = match column {
            Column::Title => "sort-title",
            Column::Artist => "sort-artist",
            Column::Album => "sort-album",
            Column::Plays => "sort-plays",
            Column::Length => "sort-length",
        };
        let sort = cx.listener(move |page: &mut Self, _: &ClickEvent, _, cx| {
            page.sort_by(number, column, cx);
        });
        let column = label.to_string();
        let told = match direction {
            None => texts::sort_by(column),
            Some(false) => texts::sorted_up_by(column),
            Some(true) => texts::sorted_down_by(column),
        };
        div()
            .flex()
            .items_center()
            .gap(Space::Tight)
            .child(text_button(told, (name, number), label, sort, cx))
            .children(direction.map(|is_descending| {
                icon(
                    if is_descending {
                        Icon::Descending
                    } else {
                        Icon::Up
                    },
                    12.0,
                )
            }))
    }

    fn number(&self, at: At, is_now: bool, cx: &Context<Self>) -> AnyElement {
        let look = Look::of(cx);
        let number = div()
            .w(u(NUMBER))
            .flex_none()
            .flex()
            .justify_end()
            .text_color(look.muted);
        if is_now {
            return number
                .child(icon(Icon::Playing, 16.0).text_color(look.accent))
                .into_any_element();
        }
        number.child((at.item + 1).to_string()).into_any_element()
    }

    fn more_of(&self, at: At, title: SharedString, cx: &mut Context<Self>) -> IconButton {
        IconButton::new(id_of("more", at), Icon::More, texts::more())
            .told_as(texts::more_about(title.to_string()))
            .size(18.0, 30.0)
            .without_tab_stop()
            .press(cx.listener(move |page, event: &ClickEvent, window, cx| {
                page.open_menu(at, event.position(), window, cx);
            }))
    }

    pub(super) fn is_now(&self, item: &Item) -> bool {
        let Some((playing, _)) = &self.playing else {
            return false;
        };
        as_song(item).is_some_and(|song| song.is_same_as(playing))
    }

    pub(super) fn all_hidden(cx: &Context<Self>) -> AnyElement {
        let settings = Button::new("hidden-shelves", texts::settings());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(Space::Part)
            .text_color(Look::of(cx).muted)
            .child(prose(texts::all_shelves_hidden()))
            .child(settings.press(|_, _, cx| router::open(Route::Settings, cx)))
            .into_any_element()
    }

    pub(super) fn more_line(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let muted = Look::of(cx).muted;
        let line = div()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(Space::Part)
            .text_color(muted);
        if let Some(trouble) = &self.trouble_with_more {
            return line
                .child(prose(describe(trouble)))
                .child(
                    Button::new("retry-more", texts::try_again())
                        .press(cx.listener(|page, _, _, cx| page.load_more(cx))),
                )
                .into_any_element();
        }
        let text = if self.sort_when_complete.is_some() {
            texts::loading_all(self.count_of_songs())
        } else {
            texts::loading()
        };
        line.child(prose(text)).into_any_element()
    }

    pub(super) fn shapes(&self, is_slow: bool, width: f32, cx: &Context<Self>) -> AnyElement {
        let page = div()
            .id("loading")
            .role(Role::ProgressIndicator)
            .aria_label(texts::loading())
            .size_full()
            .overflow_hidden()
            .pt(Space::Wide)
            .px(Space::Wide);
        if !is_slow {
            return page.into_any_element();
        }
        let look = Look::of(cx);
        let ground = look.raised.opacity(0.7);
        let shape = |width: f32, height: f32, corners: f32| {
            div()
                .flex_none()
                .w(u(width))
                .h(u(height))
                .rounded(u(look.corners(corners)))
                .bg(ground)
        };
        let rows = |count: usize| {
            (0..count).map(move |_| {
                div()
                    .h(u(ROW))
                    .flex()
                    .items_center()
                    .gap(Space::Part)
                    .child(shape(44.0, 44.0, 7.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(Space::Close)
                            .child(shape(width * 0.35, 12.0, 4.0))
                            .child(shape(width * 0.2, 10.0, 4.0)),
                    )
            })
        };
        if matches!(self.kind, Some(ListKind::Search | ListKind::Library)) {
            return page
                .child(shape(width, 32.0, 8.0).mb(Space::Block))
                .children(rows(12))
                .into_any_element();
        }
        if self.kind.is_some_and(|kind| kind != ListKind::Charts) {
            let header = HeaderShape::fitting(width);
            let head = div()
                .h(u(header.height))
                .flex()
                .items_center()
                .gap(u(header.gap))
                .mb(Space::Wide)
                .child(shape(header.cover, header.cover, 12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(Space::Part)
                        .child(shape(width * 0.4, 28.0, 6.0))
                        .child(shape(width * 0.25, 14.0, 4.0)),
                );
            return page.child(head).children(rows(10)).into_any_element();
        }
        let columns = card_columns(width, false);
        let card = cell(width, columns, GAP);
        let shelves = (0..4).map(|_| {
            div()
                .mb(Space::Vast)
                .child(shape(180.0, 20.0, 5.0).mb(Space::Block))
                .child(
                    div()
                        .flex()
                        .gap(u(GAP))
                        .children((0..columns).map(|_| shape(card, card, 10.0))),
                )
        });
        page.children(shelves).into_any_element()
    }
}

fn hide_shelf(title: String, cx: &mut App) {
    set_shelf_hidden(title.clone(), true, cx);
    Notice::news(texts::shelf_hidden(title.clone()))
        .button(texts::undo(), move |_, cx| {
            set_shelf_hidden(title.clone(), false, cx);
        })
        .show(cx);
}

pub fn set_shelf_hidden(title: String, is_hidden: bool, cx: &mut App) {
    Desk::change_settings(cx, |settings| {
        if is_hidden {
            settings.hidden_shelves.insert(title);
        } else {
            settings.hidden_shelves.remove(&title);
        }
    });
}

fn strip_of(number: usize, handle: &ScrollHandle, gap: f32) -> Stateful<Div> {
    let strip = div().id(("strip", number)).flex().gap(u(gap));
    scrolling_sideways(strip, handle)
}

fn id_of(name: &'static str, at: At) -> ElementId {
    ElementId::Name(format!("{name}-{}-{}", at.section, at.item).into())
}

pub(super) fn as_song(item: &Item) -> Option<&Song> {
    match item {
        Item::Song(song) => Some(song),
        _ => None,
    }
}

fn cover_of(item: &Item) -> Option<&Cover> {
    match item {
        Item::Song(song) => song.cover.as_ref(),
        Item::Collection(collection) => collection.cover.as_ref(),
        Item::Category(_) => None,
    }
}

fn words_of(item: &Item) -> Words {
    let (title, second) = match item {
        Item::Song(song) => {
            let second = [all_names(&song.artists).to_string()]
                .into_iter()
                .chain(song.note.clone())
                .filter(|part| !part.is_empty());
            (song.title.clone(), second.collect::<Vec<_>>().join(" · "))
        }
        Item::Collection(collection) => {
            let kind = match collection.kind {
                CollectionKind::Album => texts::kind_album(),
                CollectionKind::Artist => texts::kind_artist(),
                CollectionKind::Playlist => texts::kind_playlist(),
                CollectionKind::Podcast => texts::kind_podcast(),
            };
            let note = collection.note.clone();
            let note = note.map(|note| note.replace(" • ", " · "));
            (collection.title.clone(), note.unwrap_or(kind.to_string()))
        }
        Item::Category(category) => (category.title.clone(), String::new()),
    };
    let label = if second.is_empty() {
        title.clone()
    } else {
        format!("{title}, {second}")
    };
    Words {
        title: title.into(),
        second: second.into(),
        label: label.into(),
    }
}

fn second_line(item: &Item, columns: Option<Columns>) -> SharedString {
    match as_song(item) {
        Some(song) if columns.is_some_and(|columns| columns.plays) => all_names(&song.artists),
        _ => words_of(item).second,
    }
}

pub fn all_names(names: &[Named]) -> SharedString {
    let names: Vec<_> = names.iter().map(|named| named.name.as_str()).collect();
    names.join(", ").into()
}

fn dash() -> SharedString {
    "–".into()
}

fn note_of(song: Option<&Song>) -> Option<SharedString> {
    Some(song?.note.clone()?.into())
}

fn length_of(song: Option<&Song>) -> Option<SharedString> {
    Some(texts::clock(song?.duration?))
}

fn stretch(part: f32) -> Div {
    div().flex_1().flex_basis(relative(part)).min_w_0()
}

fn fixed(width: f32) -> Div {
    div().flex_none().w(u(width)).flex()
}

fn text_cell(part: f32, text: SharedString) -> Div {
    stretch(part).truncate().child(text)
}

fn end_cell(width: f32, text: SharedString) -> Div {
    fixed(width)
        .justify_end()
        .text_size(TextSize::Note)
        .child(div().truncate().child(text))
}

fn explicit(cx: &Context<PageView>) -> impl IntoElement + use<> {
    let look = Look::of(cx);
    div()
        .id("explicit")
        .aria_label(texts::explicit())
        .flex_none()
        .px(Space::Tight)
        .rounded(u(3.0))
        .bg(look.muted.opacity(0.25))
        .text_size(TextSize::Tiny)
        .line_height(u(16.0))
        .child("E")
}

pub fn words(item: &Item) -> (SharedString, SharedString) {
    let words = words_of(item);
    (words.title, words.second)
}

pub fn picture(item: &Item) -> Option<&Cover> {
    cover_of(item)
}
