use std::{collections::HashMap, mem, sync::Arc};

use gpui_kit::{App, Context, EventEmitter, Task, WeakEntity};
use serenade_core::{
    PlaylistId, VideoId,
    account::{AccountId, Opinion, Tie, Visibility, Wish},
    catalogue::{Collection, CollectionKind, Item, Page, PageLink, Song, SongKind},
};
use serenade_innertube::{Added, NewPlaylist, PlaylistEdit, SolverState};
use serenade_player::{Command, Order};
use serenade_services::{Account, AccountNews, AccountsView};

use crate::{
    catalogue::{Answer, Catalogue, Trouble},
    desk::Desk,
    downloads, from_youtube,
    notices::Notice,
    playing::describe,
    registry::{Reception, Registry, SignInEnd},
    router::{self, LIKED, Part, Route},
    texts,
};

const MOST_PLAYLISTS: usize = 2_000;

/// Everyone who is signed in, what the one who listens likes, and that account's playlists.
pub struct Household {
    pub registry: Arc<dyn Registry>,
    catalogue: Arc<dyn Catalogue>,
    accounts: tokio::sync::watch::Receiver<AccountsView>,
    view: AccountsView,
    solver: SolverState,
    playlists: Vec<Collection>,
    listing: Option<Task<()>>,
    waiting_edits: HashMap<PlaylistId, Vec<PlaylistEdit>>,
    signing_in: Option<Task<()>>,
    last_sign_in: Option<Result<SignInEnd, Trouble>>,
    _listening: [Task<()>; 3],
}

/// Another account listens now, or none.
pub struct ListenerChanged;

impl EventEmitter<ListenerChanged> for Household {}

pub fn with<R>(cx: &mut App, act: impl FnOnce(&mut Household, &mut Context<Household>) -> R) -> R {
    let household = Desk::of(cx).household.clone();
    household.update(cx, act)
}

pub fn of(cx: &App) -> &Household {
    Desk::of(cx).household.read(cx)
}

impl Household {
    pub fn new(
        reception: Reception,
        catalogue: Arc<dyn Catalogue>,
        cx: &mut Context<Self>,
    ) -> Self {
        let Reception {
            registry,
            mut accounts,
            mut news,
            mut solver,
        } = reception;
        let view = accounts.borrow_and_update().clone();
        let solver_now = *solver.borrow_and_update();
        let latest = accounts.clone();
        let listening = [
            cx.spawn(async move |household: WeakEntity<Self>, cx| {
                while accounts.changed().await.is_ok() {
                    let view = accounts.borrow_and_update().clone();
                    let shown = household.update(cx, |household, cx| household.show(view, cx));
                    if shown.is_err() {
                        return;
                    }
                }
            }),
            cx.spawn(async move |household: WeakEntity<Self>, cx| {
                while let Some(news) = news.recv().await {
                    if household.update(cx, |_, cx| tell(&news, cx)).is_err() {
                        return;
                    }
                }
            }),
            cx.spawn(async move |household: WeakEntity<Self>, cx| {
                while solver.changed().await.is_ok() {
                    let state = *solver.borrow_and_update();
                    let shown = household.update(cx, |household, cx| {
                        household.solver = state;
                        cx.notify();
                    });
                    if shown.is_err() {
                        return;
                    }
                }
            }),
        ];
        let mut household = Self {
            registry,
            catalogue,
            accounts: latest,
            view,
            solver: solver_now,
            playlists: Vec::new(),
            listing: None,
            waiting_edits: HashMap::new(),
            signing_in: None,
            last_sign_in: None,
            _listening: listening,
        };
        household.list_playlists(cx);
        household
    }

    pub fn accounts(&self) -> &[Account] {
        &self.view.accounts
    }

    /// The chosen account, which may have to sign in again.
    pub fn active(&self) -> Option<&Account> {
        self.view.active()
    }

    pub fn signed_in(&self) -> Option<&Account> {
        self.view.signed_in()
    }

    pub fn solver(&self) -> SolverState {
        self.solver
    }

    pub fn playlists(&self) -> &[Collection] {
        &self.playlists
    }

    #[cfg(feature = "workbench")]
    pub fn borrow_playlists(&mut self, playlists: Vec<Collection>) {
        self.playlists = playlists;
    }

    pub fn own_playlists(&self) -> impl Iterator<Item = (&PlaylistId, &str)> {
        let lists = self.playlists.iter();
        lists.filter_map(|playlist| Some((owned(playlist.tie.as_ref())?, playlist.title.as_str())))
    }

    pub fn opinion(&self, song: &VideoId) -> Opinion {
        let known = self.view.standing.known_opinion(song);
        known.unwrap_or_default()
    }

    /// Whether a song is in the library, when a page has told how to change that.
    pub fn is_kept(&self, song: &Song) -> Option<bool> {
        self.active()?;
        self.view.standing.is_kept(song)
    }

    pub fn is_saved(&self, list: &PlaylistId, seen: bool) -> bool {
        self.view.standing.is_saved(list, seen)
    }

    pub fn is_followed(&self, channel: &serenade_core::PageId, seen: bool) -> bool {
        self.view.standing.is_followed(channel, seen)
    }

    pub fn rate(&self, song: &Song, opinion: Opinion, cx: &mut Context<Self>) {
        self.registry.rate(song, opinion);
        cx.defer(|cx| Desk::play(cx, Command::ReviewQueue));
    }

    pub fn toggle_like(&self, song: &Song, cx: &mut Context<Self>) {
        let opinion = match self.opinion(&song.id) {
            Opinion::Liked => Opinion::Neutral,
            _ => Opinion::Liked,
        };
        self.rate(song, opinion, cx);
    }

    pub fn wish(&mut self, wish: Wish, about: Option<&Collection>, cx: &mut Context<Self>) {
        if let Wish::Save { list, is_saved } = &wish {
            self.playlists.retain(|known| known.link.id != list.page());
            let playlist = about.filter(|about| about.kind == CollectionKind::Playlist);
            if let Some(playlist) = playlist.filter(|_| *is_saved) {
                self.playlists.insert(0, playlist.clone());
            }
            cx.notify();
        }
        self.registry.wish(wish);
    }

    pub fn ask_opinion(&self, song: &VideoId) {
        if self.signed_in().is_some() {
            self.registry.ask_opinion(song);
        }
    }

    pub fn is_signing_in(&self) -> bool {
        self.signing_in.is_some()
    }

    pub fn last_sign_in(&self) -> Option<&Result<SignInEnd, Trouble>> {
        self.last_sign_in.as_ref()
    }

    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        self.await_sign_in(self.registry.sign_in(), cx);
    }

    pub fn sign_in_with(&mut self, headers: &str, cx: &mut Context<Self>) {
        self.await_sign_in(self.registry.sign_in_with(headers), cx);
    }

    pub fn stop_sign_in(&mut self, cx: &mut Context<Self>) {
        self.signing_in = None;
        cx.notify();
    }

    fn await_sign_in(&mut self, answer: Answer<SignInEnd>, cx: &mut Context<Self>) {
        self.last_sign_in = None;
        self.signing_in = Some(cx.spawn(async move |household, cx| {
            let end = answer.await;
            let _ = household.update(cx, |household, cx| household.finish_sign_in(end, cx));
        }));
        cx.notify();
    }

    fn finish_sign_in(&mut self, end: Result<SignInEnd, Trouble>, cx: &mut Context<Self>) {
        self.signing_in = None;
        cx.notify();
        if end != Ok(SignInEnd::Done) {
            self.last_sign_in = Some(end);
            return;
        }
        let view = self.accounts.borrow().clone();
        self.show(view, cx);
        if let Some(account) = self.active() {
            let name = account.channel.name.clone();
            Notice::news(texts::signed_in_as(name)).show(cx);
        }
        cx.defer(|cx| {
            let router = Desk::of(cx).router.clone();
            router.update(cx, |router, cx| router.leave(&Route::SignIn, cx));
        });
    }

    pub fn switch(&self, to: Option<AccountId>, cx: &mut Context<Self>) {
        let answer = self.registry.switch(to);
        cx.spawn(async move |_, _| drop(answer.await)).detach();
    }

    pub fn remove(&self, account: AccountId, cx: &mut Context<Self>) {
        let answer = self.registry.remove(account);
        tell_failure(answer, texts::cannot_remove_account, cx);
    }

    pub fn add_to_playlist(
        &self,
        list: PlaylistId,
        title: String,
        songs: Vec<VideoId>,
        even_twice: bool,
        cx: &mut Context<Self>,
    ) {
        let answer = self
            .registry
            .add_to_playlist(&list, songs.clone(), even_twice);
        cx.spawn(async move |_, cx| {
            let answer = answer.await;
            cx.update(|cx| match answer {
                Ok(Added::All) => {
                    downloads::order(Order::LookAgain(list), cx);
                    Notice::news(texts::added_to_playlist(title)).show(cx);
                }
                Ok(Added::SomeAreThere) => {
                    let text = if songs.len() == 1 {
                        texts::already_in_playlist(title.clone())
                    } else {
                        texts::songs_already_in_playlist(title.clone())
                    };
                    let again = move |_: &mut gpui_kit::Window, cx: &mut App| {
                        let (list, title, songs) = (list.clone(), title.clone(), songs.clone());
                        with(cx, |household, cx| {
                            household.add_to_playlist(list, title, songs, true, cx);
                        });
                    };
                    Notice::news(text)
                        .button(texts::add_again(), again)
                        .show(cx);
                }
                Err(trouble) => {
                    let why = describe(&trouble).to_string();
                    Notice::problem(texts::cannot_add_to_playlist(title, why)).show(cx);
                }
            });
        })
        .detach();
    }

    /// Asks first whether YouTube Music counts a video as music. Its playlists hide all others,
    /// so those are kept on this PC instead.
    pub fn with_music(
        &self,
        song: &Song,
        title: String,
        add: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if song.kind != SongKind::Video {
            cx.defer(add);
            return;
        }
        let song = song.clone();
        let listener = self.signed_in().map(|account| account.id);
        let answer = self.catalogue.is_music(&song.id);
        cx.spawn(async move |household, cx| {
            let answer = answer.await;
            let Ok(now) = household.read_with(cx, |household, _| {
                household.signed_in().map(|account| account.id)
            }) else {
                return;
            };
            cx.update(|cx| {
                if now != listener {
                    let why = describe(&Trouble::NeedsAccount).to_string();
                    Notice::problem(texts::cannot_add_to_playlist(title, why)).show(cx);
                } else if answer == Ok(false) {
                    from_youtube::save_instead(&song, cx);
                } else {
                    add(cx);
                }
            });
        })
        .detach();
    }

    pub fn create_playlist(
        &self,
        new: NewPlaylist,
        done: impl FnOnce(Result<(), Trouble>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let answer = self.registry.create_playlist(new.clone());
        cx.spawn(async move |household, cx| {
            let answer = answer.await;
            let _ = household.update(cx, |household, cx| match &answer {
                Ok(list) => household.playlist_was_made(list, new.title, new.visibility, cx),
                Err(_) => household.list_playlists(cx),
            });
            cx.update(|cx| done(answer.map(drop), cx));
        })
        .detach();
    }

    pub fn change_details(
        &self,
        list: PlaylistId,
        title: String,
        edits: Vec<PlaylistEdit>,
        done: impl FnOnce(Result<(), Trouble>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let answer = self.registry.edit_playlist(&list, edits);
        cx.spawn(async move |household, cx| {
            let answer = answer.await;
            let _ = household.update(cx, |household, cx| {
                if answer.is_ok() {
                    household.rename(&list, &title);
                }
                renew(Route::from(page_of(&list)), cx);
                renew(Route::Library(Part::Playlists), cx);
                cx.notify();
            });
            cx.update(|cx| done(answer, cx));
        })
        .detach();
    }

    fn playlist_was_made(
        &mut self,
        list: &PlaylistId,
        title: String,
        visibility: Visibility,
        cx: &mut Context<Self>,
    ) {
        let link = page_of(list);
        let playlist = Collection {
            kind: CollectionKind::Playlist,
            link: link.clone(),
            title: title.clone(),
            note: None,
            cover: None,
            explicit: false,
            plays: Some(list.clone()),
            tie: Some(Tie::Owning {
                list: list.clone(),
                visibility: Some(visibility),
            }),
        };
        self.playlists.insert(0, playlist);
        Notice::news(texts::playlist_created(title))
            .leading(texts::open_page(), move |_, cx| {
                router::open(link.clone(), cx);
            })
            .show(cx);
        renew(Route::Library(Part::Playlists), cx);
        cx.notify();
    }

    fn rename(&mut self, list: &PlaylistId, title: &str) {
        for playlist in &mut self.playlists {
            if playlist.link.id == list.page() {
                title.clone_into(&mut playlist.title);
            }
        }
    }

    /// Makes one change after the other, so a quick hand cannot mix up their order.
    pub fn arrange(&mut self, list: &PlaylistId, edit: PlaylistEdit, cx: &mut Context<Self>) {
        if let Some(waiting) = self.waiting_edits.get_mut(list) {
            waiting.push(edit);
        } else {
            self.waiting_edits.insert(list.clone(), Vec::new());
            self.send_edits(list.clone(), vec![edit], cx);
        }
    }

    fn send_edits(&self, list: PlaylistId, edits: Vec<PlaylistEdit>, cx: &mut Context<Self>) {
        let answer = self.registry.edit_playlist(&list, edits);
        cx.spawn(async move |household, cx| {
            let answer = answer.await;
            let _ = household.update(cx, |household, cx| {
                let waiting = household.waiting_edits.get_mut(&list).map(mem::take);
                match answer {
                    Ok(()) => match waiting.filter(|waiting| !waiting.is_empty()) {
                        Some(waiting) => household.send_edits(list, waiting, cx),
                        None => {
                            household.waiting_edits.remove(&list);
                            downloads::order(Order::LookAgain(list), cx);
                        }
                    },
                    Err(trouble) => {
                        household.waiting_edits.remove(&list);
                        let why = describe(&trouble).to_string();
                        Notice::problem(texts::cannot_change_playlist(why)).show(cx);
                        renew(Route::from(page_of(&list)), cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn delete_playlist(&self, list: PlaylistId, title: String, cx: &mut Context<Self>) {
        let answer = self.registry.delete_playlist(&list);
        cx.spawn(async move |household, cx| {
            let answer = answer.await;
            let _ = household.update(cx, |household, cx| match answer {
                Ok(()) => {
                    let page = list.page();
                    household.playlists.retain(|known| known.link.id != page);
                    Notice::news(texts::playlist_deleted(title)).show(cx);
                    cx.notify();
                    cx.defer(move |cx| {
                        let router = Desk::of(cx).router.clone();
                        let page = Route::from(page_of(&list));
                        router.update(cx, |router, cx| router.leave(&page, cx));
                    });
                    renew(Route::Library(Part::Playlists), cx);
                }
                Err(trouble) => {
                    let why = describe(&trouble).to_string();
                    Notice::problem(texts::cannot_delete_playlist(title, why)).show(cx);
                }
            });
        })
        .detach();
    }

    fn show(&mut self, view: AccountsView, cx: &mut Context<Self>) {
        let listener = |view: &AccountsView| view.signed_in().map(|account| account.id);
        let has_changed = listener(&self.view) != listener(&view);
        self.view = view;
        if has_changed {
            self.playlists.clear();
            self.list_playlists(cx);
            cx.emit(ListenerChanged);
        }
        cx.notify();
    }

    fn list_playlists(&mut self, cx: &mut Context<Self>) {
        self.listing = None;
        let link = Route::Library(Part::Playlists).link();
        let Some(link) = link.filter(|_| self.signed_in().is_some()) else {
            return;
        };
        let catalogue = self.catalogue.clone();
        self.listing = Some(cx.spawn(async move |household, cx| {
            let Some(found) = all_playlists(&link, &catalogue).await else {
                return;
            };
            let _ = household.update(cx, |household, cx| {
                household.playlists = found;
                household.listing = None;
                cx.notify();
            });
        }));
    }
}

pub fn is_liked_music(item: &Item) -> bool {
    matches!(item, Item::Collection(collection) if collection.link.id.as_str() == LIKED)
}

async fn all_playlists(link: &PageLink, catalogue: &Arc<dyn Catalogue>) -> Option<Vec<Collection>> {
    let mut page: Page = catalogue.page(link).await.ok()?;
    let mut found = Vec::new();
    loop {
        let mut next = page.next.take();
        for shelf in page.shelves {
            next = shelf.next.or(next);
            found.extend(shelf.items.into_iter().filter_map(|item| match item {
                item if is_liked_music(&item) => None,
                Item::Collection(collection) => {
                    Some(collection).filter(|it| it.kind == CollectionKind::Playlist)
                }
                _ => None,
            }));
        }
        let Some(next) = next.filter(|_| found.len() < MOST_PLAYLISTS) else {
            return Some(found);
        };
        match catalogue.more_of_page(&next).await {
            Ok(more) => page = more,
            Err(_) => return Some(found),
        }
    }
}

fn page_of(list: &PlaylistId) -> PageLink {
    PageLink {
        id: list.page(),
        params: None,
    }
}

fn renew(route: Route, cx: &mut App) {
    cx.defer(move |cx| {
        let router = Desk::of(cx).router.clone();
        router.update(cx, |router, cx| router.renew(&route, cx));
    });
}

pub fn owned(tie: Option<&Tie>) -> Option<&PlaylistId> {
    match tie {
        Some(Tie::Owning { list, .. }) => Some(list),
        _ => None,
    }
}

pub fn tell_failure<T: 'static>(
    answer: Answer<T>,
    text: impl FnOnce(String) -> gpui_kit::SharedString + 'static,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        if let Err(trouble) = answer.await {
            let why = describe(&trouble).to_string();
            cx.update(|cx| Notice::problem(text(why)).show(cx));
        }
    })
    .detach();
}

fn tell(news: &AccountNews, cx: &mut App) {
    let AccountNews::NotDone(wish) = news else {
        return;
    };
    let (what, _) = wish.subject();
    Notice::problem(texts::change_refused(what)).show(cx);
}
