use gpui_kit::{
    App, ClipboardItem, Context, DismissEvent, Entity, FocusHandle, Focusable, Pixels, Point,
    SharedString, Subscription, Window,
    component::menu::{PopupMenu, PopupMenuItem},
};
use serenade_core::{
    PlaylistId,
    catalogue::{Collection, CollectionKind, Header, Named, PageLink, Song},
    link,
    queue::EntryId,
};
use serenade_player::Command;

use crate::{
    desk::Desk,
    notices::Notice,
    playing::How,
    router::{self, Route},
    texts,
    ui::Icon,
};

#[derive(Default)]
pub struct OpenMenu {
    shown: Option<(Entity<PopupMenu>, Point<Pixels>)>,
    focus_before: Option<FocusHandle>,
    closing: Option<Subscription>,
}

impl OpenMenu {
    pub fn shown(&self) -> Option<&(Entity<PopupMenu>, Point<Pixels>)> {
        self.shown.as_ref()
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
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    fill: impl FnOnce(PopupMenu) -> PopupMenu,
) {
    let menu = PopupMenu::build(window, cx, |menu, _, _| fill(menu));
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

pub fn for_song(menu: PopupMenu, song: &Song, in_queue: Option<EntryId>) -> PopupMenu {
    let (next, last, radio) = (song.clone(), song.clone(), song.id.radio());
    let watched = song.clone();
    let mut menu = menu;
    if let Some(entry_id) = in_queue {
        menu = menu.item(entry(
            Icon::Close,
            texts::remove_from_queue(),
            move |_, cx| {
                Desk::play(cx, Command::Remove(vec![entry_id]));
            },
        ));
    }
    menu = menu
        .item(entry(Icon::PlayNext, texts::play_next(), move |_, cx| {
            add(vec![next.clone()], true, cx);
        }))
        .item(entry(Icon::Later, texts::add_to_queue(), move |_, cx| {
            add(vec![last.clone()], false, cx);
        }))
        .item(entry(Icon::Radio, texts::start_radio(), move |_, cx| {
            start_radio(radio.clone(), cx);
        }))
        .item(entry(Icon::Video, texts::watch_video(), move |_, cx| {
            Desk::watch(&watched, cx);
        }));
    let pages = song.artists.iter().map(|artist| (Icon::Artist, artist));
    let album = song.album.iter().map(|album| (Icon::Album, album));
    let pages: Vec<_> = pages.chain(album).filter_map(page_entry).collect();
    if !pages.is_empty() {
        menu = menu.separator();
    }
    menu = pages.into_iter().fold(menu, PopupMenu::item);
    with_link(menu, link::to_song(&song.id))
}

pub fn for_collection(menu: PopupMenu, collection: &Collection) -> PopupMenu {
    let origin = Named {
        name: collection.title.clone(),
        page: Some(collection.link.id.clone()),
    };
    let open = collection.link.clone();
    let menu = menu.item(entry(Icon::Right, texts::open_page(), move |_, cx| {
        router::open(Route::from(open.clone()), cx);
    }));
    let menu = match &collection.plays {
        Some(list) if collection.kind == CollectionKind::Artist => with_artist(menu, list, origin),
        Some(list) => with_list(menu, list, origin),
        None => menu,
    };
    with_link(menu, link::to_page(&collection.link.id))
}

pub fn for_header(menu: PopupMenu, header: &Header, page: &PageLink) -> PopupMenu {
    let origin = Named {
        name: header.title.clone(),
        page: Some(page.id.clone()),
    };
    let menu = match &header.plays {
        Some(list) if header.radio.is_none() => with_list(menu, list, origin),
        _ => menu,
    };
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
