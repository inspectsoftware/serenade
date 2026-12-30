use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, LineFragment, SharedString, TestSupportExt,
    Window, div, font, prelude::*, px, relative,
};
use serenade_core::{
    account::Wish,
    catalogue::{Header, Named, PageLink},
    settings::{ListKind, WHOLE_WORLD},
};
use serenade_innertube::request::catalogue::SearchFilter;

use super::{
    COLLAPSED_ABOUT, Content, PageView,
    content::{Layout, Section},
    load::offers_downloads,
    plan::{ABOUT_LINE, HeaderShape, PLAIN_HEADER},
};
use crate::{
    catalogue::Trouble,
    desk::Desk,
    downloads,
    household::{self, owned},
    menus,
    playing::{How, Rest, describe},
    router::{self, Part, Route},
    texts,
    theme::Look,
    ui::{
        Button, Icon, IconButton, Space, TextSize, chip, cover, heading, icon, link_text, prose,
        scrolling_sideways, text_button, u,
    },
    views::playlist_form,
};

const ABOUT_TEXT: f32 = 14.0;

pub fn wrapped_lines(text: &str, width: f32, window: &Window, cx: &App) -> usize {
    let scale = window.rem_size() / px(16.0);
    let text_system = cx.text_system();
    let font = font(Look::of(cx).font.clone());
    let mut wrapper = text_system.line_wrapper(font, px(ABOUT_TEXT * scale));
    let wrap_at = px(width * scale);
    text.trim()
        .lines()
        .map(|line| {
            let line = [LineFragment::text(line)];
            1 + wrapper
                .wrap_line(&line, wrap_at, Default::default())
                .count()
        })
        .sum()
}

impl PageView {
    pub(super) fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(Content {
            header: Some(header),
            countries,
            ..
        }) = self.content().cloned()
        else {
            return div().into_any_element();
        };
        let shape = HeaderShape::fitting(self.width());
        let muted = Look::of(cx).muted;
        let is_artist = self.kind == Some(ListKind::Artist);
        let title = div()
            .min_w_0()
            .text_size(shape.title)
            .line_height(relative(1.2))
            .font_weight(FontWeight::BOLD)
            .line_clamp(2)
            .child(heading(header.title.clone()));
        let Some(picture) = &header.cover else {
            let is_list = matches!(self.kind, Some(ListKind::Album | ListKind::Playlist));
            let is_of_songs = matches!(
                self.route,
                Route::Downloads | Route::Library(Part::Songs | Part::UploadedSongs)
            );
            let download = is_list.then(|| self.download_button(&header, cx)).flatten();
            let size = (self.route == Route::Downloads).then(|| {
                let size = prose(downloads::of(cx).size());
                div()
                    .text_size(TextSize::Note)
                    .text_color(muted)
                    .child(size)
            });
            let play = if is_list || is_of_songs {
                self.play_buttons(&header, shape, cx)
            } else {
                Vec::new()
            };
            let has_chips = self.planned_for.is_some_and(|(room, _)| room.has_chips);
            let compact = self.compact_button(cx).filter(|_| !has_chips);
            return div()
                .h(u(PLAIN_HEADER))
                .flex()
                .items_center()
                .justify_between()
                .gap(Space::Block)
                .child(title)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(Space::Near)
                        .when(!countries.is_empty(), |tools| {
                            tools.child(self.country_button(countries, cx))
                        })
                        .children(size)
                        .children(play)
                        .children(download)
                        .children(self.new_playlist_button(cx))
                        .children(compact),
                )
                .into_any_element();
        };
        let look_corners = Look::of(cx).corners(12.0);
        let corners = if is_artist {
            shape.cover / 2.0
        } else {
            look_corners
        };
        let picture = cover(Some(picture), shape.cover, corners, window, cx);
        let progress = self.progress_note(cx).map(|note| note.to_string());
        let notes: Vec<_> = header.notes.iter().cloned().chain(progress).collect();
        let notes = notes.join(" · ");
        let compact = self.compact_button(cx).filter(|_| shape.has_every_button);
        div()
            .flex()
            .items_center()
            .gap(u(shape.gap))
            .h(u(shape.height))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(title)
                    .when(!header.by.is_empty(), |text| {
                        text.child(names("by", &header.by).mt(Space::Tight))
                    })
                    .when(!notes.is_empty(), |text| {
                        text.child(
                            div()
                                .mt(Space::Hair)
                                .text_color(muted)
                                .text_size(TextSize::Note)
                                .truncate()
                                .child(prose(notes)),
                        )
                    })
                    .child(
                        div()
                            .mt(Space::Part)
                            .flex()
                            .items_center()
                            .gap(Space::Near)
                            .children(self.play_buttons(&header, shape, cx))
                            .children(self.tie_button(&header, shape, cx))
                            .children(self.download_button(&header, cx))
                            .child(self.more_button(cx))
                            .children(compact),
                    ),
            )
            .into_any_element()
    }

    fn play_buttons(
        &self,
        header: &Header,
        shape: HeaderShape,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let is_artist = self.kind == Some(ListKind::Artist);
        let mut buttons = Vec::new();
        let has_songs = match self.route {
            Route::Downloads => !downloads::of(cx).songs_here().is_empty(),
            _ => self.first_rows().is_some(),
        };
        if is_artist {
            if header.plays.is_some() {
                let shuffle = Button::new("shuffle", texts::shuffle()).icon(Icon::Shuffle);
                let shuffle = shuffle.main().press(cx.listener(|page, _, _, cx| {
                    page.play_header(How::InOrder, cx);
                }));
                buttons.push(shuffle.into_any_element());
            }
        } else if has_songs || header.plays.is_some() {
            let play = Button::new("play", texts::play()).icon(Icon::Play).main();
            let play = play.press(cx.listener(|page, _, _, cx| {
                page.play_header(How::InOrder, cx);
            }));
            let shuffle = Button::new("shuffle", texts::shuffle()).icon(Icon::Shuffle);
            let shuffle = shuffle
                .short(!shape.has_labels)
                .press(cx.listener(|page, _, _, cx| {
                    page.play_header(How::Shuffled, cx);
                }));
            buttons.extend([play.into_any_element(), shuffle.into_any_element()]);
        }
        if let Some(radio) = header.radio.clone().filter(|_| shape.has_every_button) {
            let button = Button::new("radio", texts::radio()).icon(Icon::Radio);
            let button = button.short(!shape.has_labels);
            let button = button.press(move |_, _, cx| menus::start_radio(radio.clone(), cx));
            buttons.push(button.into_any_element());
        }
        buttons
    }

    /// What the account can do with this page: save it, follow it or edit it.
    fn tie_button(&self, header: &Header, shape: HeaderShape, cx: &App) -> Option<AnyElement> {
        let tie = header.tie.as_ref()?;
        let Some((_, _, wish)) = menus::turned(tie, cx) else {
            owned(Some(tie))?;
            household::of(cx).signed_in()?;
            let header = header.clone();
            let edit = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                playlist_form::edit(event.position(), &header, window, cx);
            };
            let button = IconButton::new("edit", Icon::Edit, texts::edit_playlist()).press(edit);
            return Some(button.into_any_element());
        };
        let about = header.as_collection(&self.route.link()?);
        let wanted = wish.clone();
        let act = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let wish = wanted.clone();
            household::with(cx, |household, cx| household.wish(wish, Some(&about), cx));
        };
        Some(match wish {
            Wish::Follow { is_followed, .. } => {
                let (icon, label) = if is_followed {
                    (Icon::Follow, texts::follow())
                } else {
                    (Icon::Followed, texts::following())
                };
                let button = Button::new("follow", label).icon(icon);
                let button = button.short(!shape.has_labels).press(act);
                button.into_any_element()
            }
            wish => {
                let is_saved = matches!(wish, Wish::Save { is_saved, .. } if !is_saved);
                let icon = if is_saved { Icon::Saved } else { Icon::Save };
                let button = IconButton::new("save", icon, texts::save()).on(is_saved);
                button.press(act).into_any_element()
            }
        })
    }

    fn first_rows(&self) -> Option<&Section> {
        let sections = &self.content()?.sections;
        let rows = sections
            .iter()
            .find(|section| section.layout == Layout::Rows)?;
        rows.songs().next().is_some().then_some(rows)
    }

    fn play_header(&mut self, how: How, cx: &mut Context<Self>) {
        let origin = self.origin();
        let plays = self
            .content()
            .and_then(|content| content.header.as_ref()?.plays.clone());
        let playing = Desk::of(cx).playing.clone();
        let is_list = self.kind != Some(ListKind::Artist);
        if self.route == Route::Downloads {
            let songs = downloads::of(cx).songs_here().into_iter();
            let songs = songs.map(Arc::unwrap_or_clone).collect();
            playing.update(cx, |playing, cx| {
                playing.play_all(songs, origin, how, Rest::Nothing, cx);
            });
        } else if let Some(rows) = self.first_rows().filter(|_| is_list) {
            let songs = rows.songs().map(|(_, song)| song);
            let songs: Vec<_> = songs
                .filter(|song| self.plays_along(song, cx))
                .cloned()
                .collect();
            let rest = rows.next.clone().map_or(Rest::Nothing, Rest::OfPage);
            playing.update(cx, |playing, cx| {
                playing.play_all(songs, origin, how, rest, cx);
            });
        } else if let Some(list) = plays {
            playing.update(cx, |playing, cx| playing.play_list(&list, origin, how, cx));
        }
    }

    fn more_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        IconButton::new("more", Icon::More, texts::more()).press(cx.listener(
            |page, event: &ClickEvent, window, cx| {
                let header = page.content().and_then(|content| content.header.clone());
                if let (Some(header), Some(link)) = (header, page.route.link()) {
                    let told = texts::more_about(header.title.to_string());
                    menus::show(told, event.position(), window, cx, |menu, _, cx| {
                        menus::for_header(menu, &header, &link, cx)
                    });
                }
            },
        ))
    }

    pub(super) fn compact_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.has_rows() {
            return None;
        }
        let button = IconButton::new("compact", Icon::Compact, texts::compact_list())
            .on(self.is_compact(cx))
            .press(cx.listener(|page, _, _, cx| page.toggle_compact(cx)));
        Some(button.into_any_element())
    }

    fn country_button(
        &self,
        countries: Vec<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let chosen = Desk::of(cx).preferences.read(cx).settings();
        let chosen = chosen.chart_country.clone();
        Button::new("country", country_label(&chosen))
            .told_as(texts::country_is(country_label(&chosen).to_string()))
            .icon(Icon::Down)
            .press(cx.listener(move |_, event: &ClickEvent, window, cx| {
                let page = cx.entity();
                let mut names: Vec<_> = countries
                    .iter()
                    .map(|code| (country_label(code), code.clone()))
                    .collect();
                names.sort_by_key(|(name, code)| (code != WHOLE_WORLD, name.to_lowercase()));
                let chosen = chosen.clone();
                let told = texts::country();
                menus::show(told, event.position(), window, cx, move |menu, _, _| {
                    let menu = menu.scrollable(true).max_h(px(420.0));
                    names.into_iter().fold(menu, |menu, (name, code)| {
                        let page = page.clone();
                        let is_chosen = code == chosen;
                        menu.item(menus::choice(name, is_chosen, move |_, cx| {
                            page.update(cx, |page, cx| page.choose_country(&code, cx));
                        }))
                    })
                });
            }))
    }

    fn choose_country(&mut self, code: &str, cx: &mut Context<Self>) {
        let preferences = Desk::of(cx).preferences.clone();
        preferences.update(cx, |preferences, cx| {
            preferences.change(cx, |settings| code.clone_into(&mut settings.chart_country));
        });
        self.start_over(cx);
    }

    pub(super) fn about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let about = self
            .content()
            .and_then(|content| content.header.as_ref()?.description.clone());
        let lines = self.planned_for.map_or(0, |(room, _)| room.about_lines);
        let has_button = lines > COLLAPSED_ABOUT;
        let label = if self.shows_all_about {
            texts::show_less()
        } else {
            texts::show_more()
        };
        let text_lines = lines - usize::from(has_button);
        let text = about.unwrap_or_default().trim().to_owned();
        div()
            .text_size(u(ABOUT_TEXT))
            .line_height(u(ABOUT_LINE))
            .text_color(Look::of(cx).muted)
            .child(
                div()
                    .h(u(ABOUT_LINE * text_lines as f32))
                    .overflow_hidden()
                    .when(!self.shows_all_about, |about| {
                        about.line_clamp(COLLAPSED_ABOUT).text_ellipsis()
                    })
                    .child(prose(text)),
            )
            .when(has_button, |about| {
                about.child(div().flex().child(text_button(
                    label.clone(),
                    "more-about",
                    label,
                    cx.listener(|page, _, _, cx| {
                        page.shows_all_about = !page.shows_all_about;
                        cx.notify();
                    }),
                    cx,
                )))
            })
            .into_any_element()
    }

    pub(super) fn chips(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let chips: Vec<_> = if let Route::Library(part) = self.route {
            self.library_chips(part, cx)
        } else if let Route::Search { text, filter } = &self.route {
            let is_private = Desk::of(cx).preferences.read(cx).settings().is_private;
            let has_library = household::of(cx).signed_in().is_some() && !is_private;
            let own = [
                (Some(SearchFilter::Library), texts::filter_library()),
                (Some(SearchFilter::Uploads), texts::filter_uploads()),
            ];
            let kinds = [
                (None, texts::all()),
                (Some(SearchFilter::Songs), texts::filter_songs()),
                (Some(SearchFilter::Videos), texts::filter_videos()),
                (Some(SearchFilter::Albums), texts::filter_albums()),
                (Some(SearchFilter::Artists), texts::filter_artists()),
                (Some(SearchFilter::Playlists), texts::filter_playlists()),
                (Some(SearchFilter::Podcasts), texts::filter_podcasts()),
                (Some(SearchFilter::Episodes), texts::filter_episodes()),
                (Some(SearchFilter::YouTube), texts::filter_youtube()),
            ];
            let own = own.into_iter().filter(|_| has_library);
            let kinds = kinds.into_iter().chain(own).enumerate();
            kinds
                .map(|(number, (kind, label))| {
                    let route = Route::Search {
                        text: text.clone(),
                        filter: kind,
                    };
                    let open = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        router::open(route.clone(), cx);
                    };
                    chip(("chip", number), label, kind == *filter, open, cx)
                })
                .collect()
        } else {
            let chips = self.content().map(|content| content.chips.clone());
            let chips = chips.unwrap_or_default().into_iter().enumerate();
            chips
                .map(|(number, category)| {
                    let is_on = self.chip.as_ref() == Some(&category.link);
                    let choose = cx.listener(move |page: &mut Self, _: &ClickEvent, _, cx| {
                        page.choose_chip(category.link.clone(), cx);
                    });
                    chip(("chip", number), category.title, is_on, choose, cx)
                })
                .collect()
        };
        div()
            .flex()
            .items_center()
            .gap(Space::Near)
            .child(
                scrolling_sideways(div().id("chips"), &self.chips)
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .h(u(40.0))
                    .flex()
                    .items_center()
                    .gap(Space::Near)
                    .children(chips),
            )
            .children(self.compact_button(cx))
            .into_any_element()
    }

    fn choose_chip(&mut self, link: PageLink, cx: &mut Context<Self>) {
        self.chip = (self.chip.as_ref() != Some(&link)).then_some(link);
        self.load(cx);
        cx.notify();
    }

    pub(super) fn corrected(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let corrected = self.content().and_then(|content| content.corrected.clone());
        let text = corrected.unwrap_or_default();
        div()
            .flex()
            .items_center()
            .gap(Space::Close)
            .text_color(Look::of(cx).muted)
            .child(prose(texts::did_you_mean()))
            .child(link_text(
                "corrected",
                text.clone().into(),
                move |_, _, cx| {
                    let text = text.clone();
                    router::open(Route::Search { text, filter: None }, cx);
                },
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn nothing_here(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (picture, title, hint) = match &self.route {
            Route::Library(part) => return self.empty_library(*part, cx),
            Route::Liked => (
                Icon::Like,
                texts::no_liked_songs(),
                texts::no_liked_songs_hint(),
            ),
            Route::SavedFromYouTube => (
                Icon::Video,
                texts::nothing_saved_here(),
                texts::nothing_saved_here_hint(),
            ),
            Route::Downloads => (
                Icon::Download,
                texts::no_downloads(),
                texts::no_downloads_hint(),
            ),
            Route::Search { text, .. } => {
                let shown: String = text.chars().take(80).collect();
                let title = texts::nothing_found(shown);
                (Icon::Search, title, texts::nothing_found_hint())
            }
            _ => (
                Icon::Search,
                texts::nothing_here(),
                texts::nothing_here_hint(),
            ),
        };
        let is_filtered = matches!(
            self.route,
            Route::Search {
                filter: Some(_),
                ..
            }
        );
        let top = match self.route {
            Route::Search { .. } => Some(self.chips(cx)),
            Route::Liked | Route::Downloads | Route::SavedFromYouTube => Some(self.own_top(cx)),
            _ => None,
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(Space::Wide)
            .px(Space::Wide)
            .children(top)
            .child(
                message(picture, title, hint, cx).when(is_filtered, |message| {
                    message.child(Button::new("all", texts::search_everything()).press(
                        cx.listener(|page, _, _, cx| {
                            if let Route::Search { text, .. } = &page.route {
                                let text = text.clone();
                                router::open(Route::Search { text, filter: None }, cx);
                            }
                        }),
                    ))
                }),
            )
            .into_any_element()
    }

    pub(super) fn failure(&mut self, trouble: &Trouble, cx: &mut Context<Self>) -> AnyElement {
        let (title, details) = match trouble {
            Trouble::Offline => (texts::page_offline(), None),
            Trouble::SlowDown { .. } => (texts::page_slow_down(), None),
            Trouble::Changed(what) => (texts::page_changed(), Some(what.clone())),
            Trouble::NotFound => (texts::page_not_found(), None),
            Trouble::NeedsAccount => return self.asks_for_account(cx),
            Trouble::WrongClock => (texts::page_wrong_clock(), None),
            Trouble::NotDone | Trouble::Refused(_) => (texts::page_failed(), None),
            Trouble::Other(what) => (texts::page_failed(), Some(what.clone())),
        };
        let hint = describe(trouble);
        let address = self
            .route
            .link()
            .map(|link| serenade_core::link::to_page(&link.id));
        let shows_details = self.shows_details;
        let buttons = div()
            .flex()
            .gap(Space::Near)
            .child(
                Button::new("retry", texts::try_again())
                    .main()
                    .press(cx.listener(|page, _, _, cx| page.start_over(cx))),
            )
            .when(offers_downloads(trouble, cx), |buttons| {
                let button = Button::new("show-downloads", texts::show_downloads());
                buttons.child(button.icon(Icon::Download).press(|_, _, cx| {
                    router::open(Route::Downloads, cx);
                }))
            })
            .children(address.map(|address| {
                Button::new("browser", texts::open_in_browser())
                    .icon(Icon::Open)
                    .press(move |_, _, cx| cx.open_url(&address))
            }))
            .when(details.is_some(), |buttons| {
                buttons.child(Button::new("details", texts::details()).press(cx.listener(
                    |page, _, _, cx| {
                        page.shows_details = !page.shows_details;
                        cx.notify();
                    },
                )))
            });
        message(Icon::Problem, title, hint, cx)
            .child(buttons)
            .children(details.filter(|_| shows_details).map(|details| {
                div()
                    .max_w(u(480.0))
                    .text_size(TextSize::Small)
                    .text_color(Look::of(cx).muted)
                    .child(prose(details))
            }))
            .into_any_element()
    }
}

pub(super) fn message(
    icon_name: Icon,
    title: SharedString,
    hint: SharedString,
    cx: &App,
) -> gpui_kit::Div {
    let muted = Look::of(cx).muted;
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(Space::Part)
        .p(Space::Wide)
        .text_center()
        .child(icon(icon_name, 34.0).text_color(muted))
        .child(
            div()
                .text_size(TextSize::Head)
                .font_weight(FontWeight::SEMIBOLD)
                .child(heading(title)),
        )
        .child(div().text_color(muted).max_w(u(420.0)).child(prose(hint)))
}

pub fn names(id: &'static str, names: &[Named]) -> Names {
    Names {
        id,
        names: names.to_vec(),
        style: Default::default(),
    }
}

#[derive(IntoElement)]
pub struct Names {
    id: &'static str,
    names: Vec<Named>,
    style: gpui_kit::StyleRefinement,
}

impl gpui_kit::Styled for Names {
    fn style(&mut self) -> &mut gpui_kit::StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Names {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let last = self.names.len().saturating_sub(1);
        let id = self.id;
        let mut line = div().flex().min_w_0().overflow_hidden().whitespace_nowrap();
        *line.style() = {
            let mut style = line.style().clone();
            gpui_kit::Refineable::refine(&mut style, &self.style);
            style
        };
        line.children(self.names.into_iter().enumerate().map(|(number, named)| {
            let comma = if number < last { ", " } else { "" };
            let name = match named.page {
                Some(page) => link_text(
                    (id, number),
                    named.name.into(),
                    move |_, _, cx| {
                        let link = PageLink {
                            id: page.clone(),
                            params: None,
                        };
                        router::open(Route::from(link), cx);
                    },
                    cx,
                ),
                None => div().child(prose(named.name)).into_any_element(),
            };
            div()
                .flex()
                .min_w_0()
                .when(number < last, |name| name.flex_none())
                .child(div().min_w_0().child(name))
                .child(comma)
        }))
    }
}

fn country_label(code: &str) -> SharedString {
    if code == WHOLE_WORLD {
        return texts::whole_world();
    }
    let name = serenade_win::country_name(code);
    name.unwrap_or_else(|| code.to_owned()).into()
}
