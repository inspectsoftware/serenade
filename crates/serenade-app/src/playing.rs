use std::{sync::Arc, time::Duration};

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, SharedString, Task, WeakEntity};
use serenade_audio::PlayState;
use serenade_core::{
    PlaylistId, VideoId, Volume, brand,
    catalogue::{Continuation, Cover, Found, Item, Named, Song, SongKind},
    effects::Tune,
    names,
    provider::{SimilarTo, Tried},
    queue::{Queue, Repeat},
    stream::WayId,
};
use serenade_innertube::request::catalogue::SearchFilter;
use serenade_player::{Command, Message, Now, Player, Position, View};
use tokio::sync::{mpsc::UnboundedReceiver, watch};

use crate::{
    catalogue::{Answer, Catalogue, Trouble},
    covers::Covers,
    downloads,
    notices::{Notice, why_official},
    texts,
    theme::{Hues, Look, hues_of},
};

const MOST_SONGS: usize = 5_000;
const COVER_FOR_HUES: u32 = 128;
const BEFORE_NEW_HUES: Duration = Duration::from_millis(200);

pub struct Playing {
    catalogue: Arc<dyn Catalogue>,
    covers: Entity<Covers>,
    player: Option<Box<dyn Fn(Command)>>,
    unsent: Vec<Command>,
    view: View,
    pub position: Entity<Position>,
    colours_of: Option<Cover>,
    colouring: Option<Task<()>>,
    finding: Option<Task<()>>,
    looking_for_video: Option<Task<()>>,
    listening: Vec<Task<()>>,
}

pub struct Remote {
    pub send: Box<dyn Fn(Command)>,
    pub view: watch::Receiver<View>,
    pub position: watch::Receiver<Position>,
    pub messages: UnboundedReceiver<Message>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rest {
    Nothing,
    OfQueue(Continuation),
    OfPage(Continuation),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    InOrder,
    Shuffled,
}

impl EventEmitter<Message> for Playing {}

impl Remote {
    pub fn to(player: &Player, messages: UnboundedReceiver<Message>) -> Self {
        Self {
            send: Box::new(player.sender()),
            view: player.view(),
            position: player.position(),
            messages,
        }
    }
}

impl Playing {
    pub fn new(
        catalogue: Arc<dyn Catalogue>,
        covers: Entity<Covers>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            catalogue,
            covers,
            player: None,
            unsent: Vec::new(),
            view: nothing_yet(),
            position: cx.new(|_| Position::default()),
            colours_of: None,
            colouring: None,
            finding: None,
            looking_for_video: None,
            listening: Vec::new(),
        }
    }

    pub fn connect(&mut self, remote: Remote, cx: &mut Context<Self>) {
        let Remote {
            send,
            mut view,
            mut position,
            mut messages,
        } = remote;
        for command in self.unsent.drain(..) {
            send(command);
        }
        self.player = Some(send);
        let first = view.borrow_and_update().clone();
        self.show(first, cx);
        let at = *position.borrow_and_update();
        self.position.update(cx, |shown, cx| {
            *shown = at;
            cx.notify();
        });
        let place = self.position.downgrade();
        self.listening = vec![
            cx.spawn(async move |playing, cx| {
                while view.changed().await.is_ok() {
                    let now = view.borrow_and_update().clone();
                    if playing
                        .update(cx, |playing, cx| playing.show(now, cx))
                        .is_err()
                    {
                        return;
                    }
                }
            }),
            cx.spawn(async move |_, cx| {
                while position.changed().await.is_ok() {
                    let at = *position.borrow_and_update();
                    let shown = place.update(cx, |shown, cx| {
                        *shown = at;
                        cx.notify();
                    });
                    if shown.is_err() {
                        return;
                    }
                }
            }),
            cx.spawn(async move |playing: WeakEntity<Self>, cx| {
                while let Some(message) = messages.recv().await {
                    if playing.update(cx, |_, cx| cx.emit(message)).is_err() {
                        return;
                    }
                }
            }),
        ];
    }

    pub fn queue(&self) -> &Arc<Queue> {
        &self.view.queue
    }

    pub fn now(&self) -> &Now {
        &self.view.now
    }

    pub fn song(&self) -> Option<&Arc<Song>> {
        self.view.queue.current().map(|entry| &entry.song)
    }

    pub fn why_official(&self) -> Option<SharedString> {
        let now = self.now();
        (now.way == Some(WayId::Official)).then(|| why_official(&now.tried))
    }

    pub fn is_playing(&self) -> bool {
        matches!(
            self.view.now.state,
            PlayState::Playing | PlayState::Loading | PlayState::Reconnecting
        )
    }

    pub fn is_finding(&self) -> bool {
        self.finding.is_some()
    }

    pub fn send(&mut self, command: Command, _: &mut Context<Self>) {
        if matches!(
            command,
            Command::PlaySongs { .. } | Command::PlaySimilar(_) | Command::Clear
        ) {
            self.finding = None;
        }
        self.pass_on(command);
    }

    pub fn play(
        &mut self,
        songs: Vec<Song>,
        origin: Option<Named>,
        first: usize,
        rest: Rest,
        cx: &mut Context<Self>,
    ) {
        let have = songs.len();
        let command = Command::PlaySongs {
            songs,
            origin: origin.clone(),
            first,
            from: Duration::ZERO,
        };
        self.send(command, cx);
        self.add_rest(have, origin, rest, cx);
    }

    pub fn play_all(
        &mut self,
        songs: Vec<Song>,
        origin: Option<Named>,
        how: How,
        rest: Rest,
        cx: &mut Context<Self>,
    ) {
        let first = match how {
            How::InOrder => 0,
            How::Shuffled => any_below(songs.len()),
        };
        self.pass_on(Command::Shuffle(how == How::Shuffled));
        self.play(songs, origin, first, rest, cx);
    }

    pub fn play_list(
        &mut self,
        list: &PlaylistId,
        origin: Option<Named>,
        how: How,
        cx: &mut Context<Self>,
    ) {
        let answer = self.catalogue.songs(None, list);
        let list = list.clone();
        self.finding = Some(cx.spawn(async move |playing, cx| {
            let answer = answer.await;
            let _ = playing.update(cx, |playing, cx| {
                playing.finding = None;
                cx.notify();
                match answer {
                    Ok(found) if !found.songs.is_empty() => {
                        let rest = found.next.map_or(Rest::Nothing, Rest::OfQueue);
                        playing.play_all(found.songs, origin, how, rest, cx);
                    }
                    Ok(_) => Notice::problem(texts::list_is_empty()).show(cx),
                    Err(trouble) => match without_internet(&trouble, &list, cx) {
                        Some(songs) => playing.play_all(songs, origin, how, Rest::Nothing, cx),
                        None => tell_about_list(&trouble, cx),
                    },
                }
            });
        }));
        cx.notify();
    }

    pub fn play_link(
        &mut self,
        song: VideoId,
        list: Option<PlaylistId>,
        from: Duration,
        cx: &mut Context<Self>,
    ) {
        let is_alone = list.is_none();
        let list = list.unwrap_or_else(|| song.radio());
        let answer = self.catalogue.songs(Some(&song), &list);
        self.finding = Some(cx.spawn(async move |playing, cx| {
            let answer = answer.await;
            let _ = playing.update(cx, |playing, cx| {
                playing.finding = None;
                cx.notify();
                let found = match answer {
                    Ok(found) => found,
                    Err(trouble) => {
                        let why = describe(&trouble).to_string();
                        Notice::problem(texts::cannot_open_link(why)).show(cx);
                        return;
                    }
                };
                let place = found.songs.iter().position(|found| found.id == song);
                let Some(place) = place else {
                    Notice::problem(texts::cannot_open_link(texts::why_not_found().to_string()))
                        .show(cx);
                    return;
                };
                let (songs, first, rest) = if is_alone {
                    (vec![found.songs[place].clone()], 0, Rest::Nothing)
                } else {
                    let rest = found.next.map_or(Rest::Nothing, Rest::OfQueue);
                    (found.songs, place, rest)
                };
                let have = songs.len();
                playing.send(
                    Command::PlaySongs {
                        songs,
                        origin: None,
                        first,
                        from,
                    },
                    cx,
                );
                playing.add_rest(have, None, rest, cx);
            });
        }));
        cx.notify();
    }

    pub fn watch(&mut self, song: &Song, cx: &mut Context<Self>) {
        let title = song.title.clone();
        if song.kind != SongKind::Song {
            let is_playing = self.song().is_some_and(|playing| playing.id == song.id);
            let at = self.position.read(cx).at;
            let from = if is_playing { at } else { Duration::ZERO };
            return self.open_video(song.id.clone(), from, title);
        }
        if let Some(video) = song.counterpart.clone() {
            return self.open_video(video, Duration::ZERO, title);
        }
        let song = song.clone();
        let artist = song.artists.first().map_or("", |artist| &artist.name);
        let text = format!("{title} {artist}");
        let answer = self.catalogue.search(&text, Some(SearchFilter::Videos));
        self.looking_for_video = Some(cx.spawn(async move |playing, cx| {
            let answer = answer.await;
            let _ = playing.update(cx, |playing, cx| {
                playing.looking_for_video = None;
                let found = match answer {
                    Ok(found) => found,
                    Err(trouble) => {
                        let why = describe(&trouble).to_string();
                        Notice::problem(texts::cannot_find_video(why)).show(cx);
                        return;
                    }
                };
                match music_video_of(&song, &found) {
                    Some(video) => playing.open_video(video, Duration::ZERO, title),
                    None => Notice::news(texts::has_no_video(title)).show(cx),
                }
            });
        }));
    }

    fn open_video(&mut self, video: VideoId, from: Duration, title: String) {
        self.pass_on(Command::OpenVideo {
            video,
            from,
            title: format!("{title} - {}", brand::NAME),
        });
    }

    pub fn add_list(
        &mut self,
        list: &PlaylistId,
        origin: Option<Named>,
        is_next: bool,
        cx: &mut Context<Self>,
    ) {
        let first = self.catalogue.songs(None, list);
        let (catalogue, list) = (self.catalogue.clone(), list.clone());
        cx.spawn(async move |playing, cx| {
            let songs = all_songs(first, &catalogue).await;
            let _ = playing.update(cx, |playing, cx| match songs {
                Ok(songs) => playing.add(songs, origin, is_next, cx),
                Err(trouble) => match without_internet(&trouble, &list, cx) {
                    Some(songs) => playing.add(songs, origin, is_next, cx),
                    None => tell_about_list(&trouble, cx),
                },
            });
        })
        .detach();
    }

    pub fn add(
        &mut self,
        songs: Vec<Song>,
        origin: Option<Named>,
        is_next: bool,
        cx: &mut Context<Self>,
    ) {
        let count = songs.len();
        if is_next {
            self.send(Command::AddNext { songs, origin }, cx);
            Notice::news(texts::added_next(count)).show(cx);
        } else {
            self.send(Command::AddLast { songs, origin }, cx);
            Notice::news(texts::added_last(count)).show(cx);
        }
    }

    pub fn radio(&mut self, list: PlaylistId, cx: &mut Context<Self>) {
        self.send(Command::PlaySimilar(SimilarTo::List(list)), cx);
    }

    fn pass_on(&mut self, command: Command) {
        match &self.player {
            Some(send) => send(command),
            None => self.unsent.push(command),
        }
    }

    fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.take_colours(cx);
        cx.notify();
    }

    fn take_colours(&mut self, cx: &mut Context<Self>) {
        let cover = self.song().and_then(|song| song.cover.clone());
        if cover == self.colours_of || (cover.is_none() && self.song().is_none()) {
            return;
        }
        self.colours_of.clone_from(&cover);
        let covers = self.covers.clone();
        self.colouring = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(BEFORE_NEW_HUES).await;
            let hues = match cover {
                None => Hues::SERENADE,
                Some(cover) => {
                    let picture =
                        covers.read_with(cx, |covers, cx| covers.ask(&cover, COVER_FOR_HUES, cx));
                    let Some(picture) = picture.await else {
                        return;
                    };
                    cx.background_spawn(async move { hues_of(&picture) }).await
                }
            };
            cx.update(|cx| Look::change(cx, |wishes| wishes.hues = hues));
        }));
    }

    fn add_rest(
        &mut self,
        mut have: usize,
        origin: Option<Named>,
        mut rest: Rest,
        cx: &mut Context<Self>,
    ) {
        if rest == Rest::Nothing {
            return;
        }
        let catalogue = self.catalogue.clone();
        self.finding = Some(cx.spawn(async move |playing, cx| {
            while have < MOST_SONGS
                && let Some(more) = ask_more(&catalogue, &rest)
            {
                let Ok((songs, next)) = more.await else {
                    break;
                };
                (have, rest) = (have + songs.len(), next);
                let origin = origin.clone();
                let added = playing.update(cx, |playing, _| {
                    playing.pass_on(Command::AddLast { songs, origin });
                });
                if added.is_err() {
                    return;
                }
            }
            let _ = playing.update(cx, |playing, cx| {
                if playing.view.queue.is_shuffled() {
                    playing.pass_on(Command::Shuffle(true));
                }
                playing.finding = None;
                cx.notify();
            });
        }));
    }
}

fn without_internet(trouble: &Trouble, list: &PlaylistId, cx: &App) -> Option<Vec<Song>> {
    let songs = match trouble {
        Trouble::Offline => downloads::of(cx).songs_of(list),
        _ => Vec::new(),
    };
    Some(songs).filter(|songs| !songs.is_empty())
}

fn tell_about_list(trouble: &Trouble, cx: &mut App) {
    let why = describe(trouble).to_string();
    Notice::problem(texts::cannot_open_list(why)).show(cx);
}

fn nothing_yet() -> View {
    View {
        queue: Arc::default(),
        now: Now {
            state: PlayState::Idle,
            duration: None,
            way: None,
            tried: Tried::new(),
            ad: None,
            volume: Volume::default(),
            is_muted: false,
            can_undo_clear: false,
            is_finding_similar: false,
            device: None,
            devices: Vec::new(),
            tune: Tune::default(),
            sleep: None,
        },
    }
}

type More = std::pin::Pin<Box<dyn Future<Output = Result<(Vec<Song>, Rest), Trouble>> + Send>>;

fn ask_more(catalogue: &Arc<dyn Catalogue>, rest: &Rest) -> Option<More> {
    match rest {
        Rest::Nothing => None,
        Rest::OfQueue(next) => {
            let answer = catalogue.more_songs(next);
            Some(Box::pin(async move {
                let found = answer.await?;
                Ok((found.songs, found.next.map_or(Rest::Nothing, Rest::OfQueue)))
            }))
        }
        Rest::OfPage(next) => {
            let answer = catalogue.more_of_page(next);
            Some(Box::pin(async move {
                let mut songs = Vec::new();
                let mut rest = Rest::Nothing;
                for shelf in answer.await?.shelves {
                    songs.extend(shelf.items.into_iter().filter_map(|item| match item {
                        Item::Song(song) => Some(song),
                        _ => None,
                    }));
                    rest = shelf.next.map_or(Rest::Nothing, Rest::OfPage);
                }
                Ok((songs, rest))
            }))
        }
    }
}

async fn all_songs(
    first: Answer<serenade_core::catalogue::UpNext>,
    catalogue: &Arc<dyn Catalogue>,
) -> Result<Vec<Song>, Trouble> {
    let found = first.await?;
    let mut songs = found.songs;
    let mut rest = found.next.map_or(Rest::Nothing, Rest::OfQueue);
    while songs.len() < MOST_SONGS
        && let Some(more) = ask_more(catalogue, &rest)
    {
        let (more, next) = more.await?;
        songs.extend(more);
        rest = next;
    }
    Ok(songs)
}

fn music_video_of(song: &Song, found: &Found) -> Option<VideoId> {
    let artist = &song.artists.first()?.name;
    let title = names::title(&song.title, artist);
    let items = found.shelves.iter().flat_map(|shelf| &shelf.items);
    let videos = found
        .best
        .iter()
        .chain(items)
        .filter_map(|item| match item {
            Item::Song(video) if video.kind == SongKind::Video => Some(video),
            _ => None,
        });
    let of_artist = videos.filter(|video| {
        let mut artists = video.artists.iter();
        artists.any(|by| names::are_same(&by.name, artist))
    });
    let fitting: Vec<_> = of_artist
        .map(|video| (names::title(&video.title, artist), video))
        .filter(|(name, _)| names::are_alike(name, &title))
        .collect();
    let exact = fitting
        .iter()
        .find(|(name, _)| names::are_same(name, &title));
    exact.or(fitting.first()).map(|(_, video)| video.id.clone())
}

fn any_below(count: usize) -> usize {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let number = RandomState::new().build_hasher().finish();
    usize::try_from(number % count.max(1) as u64).unwrap_or(0)
}

pub fn describe(trouble: &Trouble) -> SharedString {
    match trouble {
        Trouble::Offline => texts::why_offline(),
        Trouble::SlowDown {
            retry_in: Some(wait),
        } => texts::why_slow_down(texts::clock(*wait).to_string()),
        Trouble::SlowDown { retry_in: None } => texts::why_slow_down_a_while(),
        Trouble::Changed(_) => texts::why_changed(),
        Trouble::NotFound => texts::why_not_found(),
        Trouble::NeedsAccount => texts::why_needs_account(),
        Trouble::WrongClock => texts::why_wrong_clock(),
        Trouble::NotDone => texts::why_not_done(),
        Trouble::Refused(words) => words.clone().into(),
        Trouble::Other(_) => texts::why_unknown(),
    }
}

pub fn after(repeat: Repeat) -> Repeat {
    match repeat {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    }
}
