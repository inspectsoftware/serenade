use gpui_kit::{
    App, ClipboardItem, Context, DismissEvent, Entity, FocusHandle, Focusable, Pixels, Point,
    SharedString, Subscription, Window,
    component::menu::{PopupMenu, PopupMenuItem},
    px,
};
use serenade_core::{
    PlaylistId, VideoId,
    account::{Opinion, Tie, Wish},
    bans::Ban,
    catalogue::{Collection, CollectionKind, Header, Named, PageLink, Song, SongKind},
    link,
};
use serenade_player::Order;
use serenade_store::Pin;

use crate::{
    desk::Desk,
    downloads, household,
    notices::Notice,
    playing::{How, describe},
    router::{self, Route},
    texts,
    ui::Icon,
    views::playlist_form::{self, PlaylistForm},
};

const LONGEST_SUBMENU: f32 = 360.0;

#[derive(Default)]
pub struct OpenMenu {
    shown: Option<(Entity<PopupMenu>, Point<Pixels>)>,
    form: Option<(Entity<PlaylistForm>, Point<Pixels>)>,
    focus_before: Option<FocusHandle>,
    closing: Option<Subscription>,
}

impl OpenMenu {
    pub fn shown(&self) -> Option<&(Entity<PopupMenu>, Point<Pixels>)> {
        self.shown.as_ref()
    }

    pub fn form(&self) -> Option<&(Entity<PlaylistForm>, Point<Pixels>)> {
        self.form.as_ref()
    }

    pub fn show_form(
        &mut self,
        form: Option<(Entity<PlaylistForm>, Point<Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        self.form = form;
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((menu, _)) = self.shown.take() else {
            return;
        };
        self.closing = None;
        let has_focus = menu.focus_handle(cx).contains_focused(window, cx);
        if let Some(before) = self.focus_before.take().filter(|_| has_focus) {
            window.focus(&before, cx);
        }
        cx.notify();
    }
}

pub fn show(
    told: SharedString,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    fill: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
) {
    let menu = PopupMenu::build(window, cx, |menu, window, cx| {
        fill(menu.accessibility_label(told), window, cx)
    });
    let open = Desk::of(cx).menu.clone();
    open.update(cx, |open, cx| {
        if open.shown.is_none() {
            open.focus_before = window.focused(cx);
        }
        let closing = cx.subscribe_in(&menu, window, |open, _, _: &DismissEvent, window, cx| {
            open.close(window, cx);
        });
        window.focus(&menu.focus_handle(cx), cx);
        open.shown = Some((menu, at));
        open.closing = Some(closing);
        cx.notify();
    });
}

pub fn close(window: &mut Window, cx: &mut App) {
    let open = Desk::of(cx).menu.clone();
    open.update(cx, |open, cx| open.close(window, cx));
}

pub fn entry(
    icon: Icon,
    label: SharedString,
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(icon.for_kit())
        .on_click(move |_, window, cx| act(window, cx))
}

pub fn choice(
    label: SharedString,
    is_chosen: bool,
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .checked(is_chosen)
        .on_click(move |_, window, cx| act(window, cx))
}

pub fn for_song(
    menu: PopupMenu,
    song: &Song,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (next, last, radio) = (song.clone(), song.clone(), song.id.radio());
    let watched = song.clone();
    let is_upload = song.kind == SongKind::Upload;
    let mut menu = menu
        .item(entry(Icon::PlayNext, texts::play_next(), move |_, cx| {
            add(vec![next.clone()], true, cx);
        }))
        .item(entry(Icon::Later, texts::add_to_queue(), move |_, cx| {
            add(vec![last.clone()], false, cx);
        }));
    if !is_upload {
        menu = menu
            .item(entry(Icon::Radio, texts::start_radio(), move |_, cx| {
                start_radio(radio.clone(), cx);
            }))
            .item(entry(Icon::Video, texts::watch_video(), move |_, cx| {
                Desk::watch(&watched, cx);
            }));
    }
    menu = with_opinion(menu.separator(), song, cx);
    menu = with_playlists(menu, &song.id, window, cx);
    menu = with_library(menu, song, cx);
    menu = with_bans(menu, song, window, cx);
    if song.playable || downloads::of(cx).has(&Pin::of_song(song)) {
        let save = Order::SaveSong(song.clone().into());
        menu = with_download(menu, Pin::of_song(song), save, &song.title, cx);
    }
    let pages = song.artists.iter().map(|artist| (Icon::Artist, artist));
    let album = song.album.iter().map(|album| (Icon::Album, album));
    let pages: Vec<_> = pages.chain(album).filter_map(page_entry).collect();
    if !pages.is_empty() {
        menu = menu.separator();
    }
    menu = pages.into_iter().fold(menu, PopupMenu::item);
    if is_upload {
        return menu;
    }
    with_link(menu, link::to_song(&song.id))
}

fn with_opinion(menu: PopupMenu, song: &Song, cx: &App) -> PopupMenu {
    let household = household::of(cx);
    let now = household.opinion(&song.id);
    let rate = |opinion: Opinion| {
        let song = song.clone();
        move |_: &mut Window, cx: &mut App| {
            household::with(cx, |household, cx| household.rate(&song, opinion, cx));
        }
    };
    let menu = match now {
        Opinion::Liked => menu.item(entry(Icon::Unlike, texts::unlike(), rate(Opinion::Neutral))),
        _ => menu.item(entry(Icon::Like, texts::like(), rate(Opinion::Liked))),
    };
    if household.active().is_none() {
        return menu;
    }
    match now {
        Opinion::Disliked => {
            let undo = rate(Opinion::Neutral);
            menu.item(entry(Icon::Dislike, texts::undislike(), undo))
        }
        _ => {
            let dislike = rate(Opinion::Disliked);
            menu.item(entry(Icon::Dislike, texts::dislike(), dislike))
        }
    }
}

fn with_playlists(
    menu: PopupMenu,
    song: &VideoId,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    if household::of(cx).signed_in().is_none() {
        return menu;
    }
    let songs = vec![song.clone()];
    let fill = move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
        let new = songs.clone();
        let at = window.mouse_position();
        let menu = menu
            .scrollable(true)
            .max_h(px(LONGEST_SUBMENU))
            .item(entry(
                Icon::Plus,
                texts::new_playlist(),
                move |window, cx| playlist_form::create(at, new.clone(), window, cx),
            ))
            .separator();
        let lists = household::of(cx).own_playlists();
        let lists: Vec<_> = lists
            .map(|(list, title)| (list.clone(), title.to_owned()))
            .collect();
        lists.into_iter().fold(menu, |menu, (list, title)| {
            let songs = songs.clone();
            let label = title.clone().into();
            menu.item(entry(Icon::Queue, label, move |_, cx| {
                let (list, title, songs) = (list.clone(), title.clone(), songs.clone());
                household::with(cx, |household, cx| {
                    household.add_to_playlist(list, title, songs, false, cx);
                });
            }))
        })
    };
    let icon = Some(Icon::Playlist.for_kit());
    menu.submenu_with_icon(icon, texts::add_to_playlist(), window, cx, fill)
}

fn with_library(menu: PopupMenu, song: &Song, cx: &App) -> PopupMenu {
    let household = household::of(cx);
    let (Some(is_kept), Some(mark)) = (household.is_kept(song), &song.marks.library) else {
        return menu;
    };
    let wish = Wish::Keep {
        song: song.id.clone(),
        is_kept: !is_kept,
        token: mark.token(!is_kept).to_owned(),
    };
    let (icon, label) = if is_kept {
        (Icon::Saved, texts::remove_from_library())
    } else {
        (Icon::Save, texts::add_to_library())
    };
    menu.item(entry(icon, label, move |_, cx| {
        let wish = wish.clone();
        household::with(cx, |household, cx| household.wish(wish, None, cx));
    }))
}

fn with_bans(
    menu: PopupMenu,
    song: &Song,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let artists = song.artists.iter().cloned().map(Ban::Artist);
    let labelled = artists.map(|ban| (ban.name().to_owned().into(), ban));
    let this_song = (texts::this_song(), Ban::of_song(song));
    let choices: Vec<_> = [this_song].into_iter().chain(labelled).collect();
    let fill = move |menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>| {
        choices.iter().fold(menu, |menu, (label, ban)| {
            let (is_banned, ban) = (is_banned(ban, cx), ban.clone());
            menu.item(choice(label.clone(), is_banned, move |_, cx| {
                set_ban(ban.clone(), !is_banned, cx);
            }))
        })
    };
    let icon = Some(Icon::Ban.for_kit());
    menu.submenu_with_icon(icon, texts::never_play(), window, cx, fill)
}

fn with_ban_of_artist(menu: PopupMenu, artist: Named, cx: &App) -> PopupMenu {
    let ban = Ban::Artist(artist);
    let is_banned = is_banned(&ban, cx);
    let (icon, label) = if is_banned {
        (Icon::Undo, texts::play_artist_again())
    } else {
        (Icon::Ban, texts::never_play_artist())
    };
    menu.item(entry(icon, label, move |_, cx| {
        set_ban(ban.clone(), !is_banned, cx);
    }))
}

fn is_banned(ban: &Ban, cx: &App) -> bool {
    let settings = Desk::of(cx).preferences.read(cx).settings();
    settings.never_play.has(ban)
}

pub fn set_ban(ban: Ban, is_banned: bool, cx: &mut App) {
    let name = ban.name().to_owned();
    Desk::change_settings(cx, |settings| {
        if is_banned {
            settings.never_play.add(ban.clone());
        } else {
            settings.never_play.lift(&ban);
        }
    });
    let text = if is_banned {
        texts::never_plays_now(name)
    } else {
        texts::plays_again(name)
    };
    Notice::news(text)
        .button(texts::undo(), move |_, cx| {
            set_ban(ban.clone(), !is_banned, cx);
        })
        .show(cx);
}

fn with_download(menu: PopupMenu, pin: Pin, save: Order, title: &str, cx: &App) -> PopupMenu {
    let downloads = downloads::of(cx);
    if downloads.has(&pin) {
        let label = texts::remove_download();
        return menu.item(entry(Icon::Downloaded, label, move |_, cx| {
            downloads::remove(&pin, cx);
        }));
    }
    let is_of_list = match &save {
        Order::SaveSong(song) => downloads.mark(&song.id).is_some(),
        _ => false,
    };
    if is_of_list {
        return menu;
    }
    let title = title.to_owned();
    menu.item(entry(Icon::Download, texts::download(), move |_, cx| {
        downloads::download(save.clone(), title.clone(), cx);
    }))
}

fn with_list_download(menu: PopupMenu, about: &Collection, cx: &App) -> PopupMenu {
    match Pin::of_list(about) {
        Some(pin) => {
            let save = Order::SaveList(about.clone());
            with_download(menu, pin, save, &about.title, cx)
        }
        None => menu,
    }
}

/// The opposite of how things are now, and how to say it.
pub fn turned(tie: &Tie, cx: &App) -> Option<(Icon, SharedString, Wish)> {
    let household = household::of(cx);
    household.active()?;
    Some(match tie {
        Tie::Saving { list, is_saved } => {
            let is_saved = !household.is_saved(list, *is_saved);
            let (icon, label) = if is_saved {
                (Icon::Save, texts::save())
            } else {
                (Icon::Saved, texts::remove_from_library())
            };
            let list = list.clone();
            (icon, label, Wish::Save { list, is_saved })
        }
        Tie::Following {
            channel,
            is_followed,
        } => {
            let is_followed = !household.is_followed(channel, *is_followed);
            let (icon, label) = if is_followed {
                (Icon::Follow, texts::follow())
            } else {
                (Icon::Followed, texts::unfollow())
            };
            let wish = Wish::Follow {
                channel: channel.clone(),
                is_followed,
            };
            (icon, label, wish)
        }
        Tie::Owning { .. } => return None,
    })
}

fn with_tie(menu: PopupMenu, about: &Collection, cx: &App) -> PopupMenu {
    let Some(tie) = &about.tie else {
        return menu;
    };
    if let Some((icon, label, wish)) = turned(tie, cx) {
        let about = about.clone();
        return menu.separator().item(entry(icon, label, move |_, cx| {
            let wish = wish.clone();
            household::with(cx, |household, cx| household.wish(wish, Some(&about), cx));
        }));
    }
    let Tie::Owning { list, .. } = tie else {
        return menu;
    };
    if household::of(cx).signed_in().is_none() {
        return menu;
    }
    let (list, title, link) = (list.clone(), about.title.clone(), about.link.clone());
    menu.separator()
        .item(entry(Icon::Edit, texts::edit_playlist(), {
            move |window, cx| edit_playlist(&link, window, cx)
        }))
        .item(entry(
            Icon::Clear,
            texts::delete_playlist(),
            move |_, cx| {
                let (list, title) = (list.clone(), title.clone());
                Notice::news(texts::delete_playlist_ask(title.clone()))
                    .button(texts::delete(), move |_, cx| {
                        let (list, title) = (list.clone(), title.clone());
                        household::with(cx, |household, cx| {
                            household.delete_playlist(list, title, cx);
                        });
                    })
                    .show(cx);
            },
        ))
}

/// Looks at the playlist's page first, because a card does not tell its description.
fn edit_playlist(link: &PageLink, window: &mut Window, cx: &mut App) {
    let at = window.mouse_position();
    let answer = Desk::of(cx).catalogue.page(link);
    let editing = window.spawn(cx, async move |cx| {
        let answer = answer.await;
        let _ = cx.update(|window, cx| match answer.map(|page| page.header) {
            Ok(Some(header)) => playlist_form::edit(at, &header, window, cx),
            Ok(None) => {}
            Err(trouble) => {
                let why = describe(&trouble).to_string();
                Notice::problem(texts::cannot_change_playlist(why)).show(cx);
            }
        });
    });
    editing.detach();
}

pub fn for_collection(menu: PopupMenu, collection: &Collection, cx: &App) -> PopupMenu {
    let origin = Named {
        name: collection.title.clone(),
        page: Some(collection.link.id.clone()),
    };
    let open = collection.link.clone();
    let menu = menu.item(entry(Icon::Right, texts::open_page(), move |_, cx| {
        router::open(Route::from(open.clone()), cx);
    }));
    let menu = match &collection.plays {
        Some(list) if collection.kind == CollectionKind::Artist => {
            with_artist(menu, list, origin.clone())
        }
        Some(list) => with_list(menu, list, origin.clone()),
        None => menu,
    };
    let menu = match collection.kind {
        CollectionKind::Artist => with_ban_of_artist(menu, origin, cx),
        _ => menu,
    };
    let menu = with_list_download(menu, collection, cx);
    let menu = with_tie(menu, collection, cx);
    with_link(menu, link::to_page(&collection.link.id))
}

pub fn for_header(menu: PopupMenu, header: &Header, page: &PageLink, cx: &App) -> PopupMenu {
    let origin = Named {
        name: header.title.clone(),
        page: Some(page.id.clone()),
    };
    let menu = match &header.plays {
        Some(list) if header.radio.is_none() => with_list(menu, list, origin.clone()),
        _ => menu,
    };
    let about = header.as_collection(page);
    let menu = match about.kind {
        CollectionKind::Artist => with_ban_of_artist(menu, origin, cx),
        _ => menu,
    };
    let menu = with_list_download(menu, &about, cx);
    let menu = with_tie(menu, &about, cx);
    with_link(menu, link::to_page(&page.id))
}

fn with_artist(menu: PopupMenu, list: &PlaylistId, origin: Named) -> PopupMenu {
    let list = list.clone();
    menu.item(entry(Icon::Shuffle, texts::shuffle(), move |_, cx| {
        play_list(&list, origin.clone(), How::InOrder, cx);
    }))
}

fn with_list(menu: PopupMenu, list: &PlaylistId, origin: Named) -> PopupMenu {
    let play = |how| {
        let (list, origin) = (list.clone(), origin.clone());
        move |_: &mut Window, cx: &mut App| play_list(&list, origin.clone(), how, cx)
    };
    let add = |is_next| {
        let (list, origin) = (list.clone(), origin.clone());
        move |_: &mut Window, cx: &mut App| {
            let playing = Desk::of(cx).playing.clone();
            playing.update(cx, |playing, cx| {
                playing.add_list(&list, Some(origin.clone()), is_next, cx);
            });
        }
    };
    let radio = list.radio();
    menu.item(entry(Icon::Play, texts::play(), play(How::InOrder)))
        .item(entry(Icon::Shuffle, texts::shuffle(), play(How::Shuffled)))
        .item(entry(Icon::PlayNext, texts::play_next(), add(true)))
        .item(entry(Icon::Later, texts::add_to_queue(), add(false)))
        .item(entry(Icon::Radio, texts::start_radio(), move |_, cx| {
            start_radio(radio.clone(), cx);
        }))
}

fn page_entry((icon, named): (Icon, &Named)) -> Option<PopupMenuItem> {
    let id = named.page.clone()?;
    let label = texts::go_to(named.name.clone());
    Some(entry(icon, label, move |_, cx| {
        let link = PageLink {
            id: id.clone(),
            params: None,
        };
        router::open(Route::from(link), cx);
    }))
}

fn with_link(menu: PopupMenu, address: String) -> PopupMenu {
    let copied = address.clone();
    menu.separator()
        .item(entry(Icon::Link, texts::copy_link(), move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            Notice::news(texts::link_copied()).show(cx);
        }))
        .item(entry(Icon::Open, texts::open_in_browser(), move |_, cx| {
            cx.open_url(&address);
        }))
}

pub fn play_list(list: &PlaylistId, origin: Named, how: How, cx: &mut App) {
    let playing = Desk::of(cx).playing.clone();
    playing.update(cx, |playing, cx| {
        playing.play_list(list, Some(origin), how, cx);
    });
}

pub fn start_radio(list: PlaylistId, cx: &mut App) {
    let playing = Desk::of(cx).playing.clone();
    playing.update(cx, |playing, cx| playing.radio(list, cx));
}

fn add(songs: Vec<Song>, is_next: bool, cx: &mut App) {
    let playing = Desk::of(cx).playing.clone();
    playing.update(cx, |playing, cx| playing.add(songs, None, is_next, cx));
}
