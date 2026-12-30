use std::{
    io::BufRead,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use clap::Args;
use serenade_audio::{Engine, PlayState, WindowsDevices};
use serenade_core::{
    PlaylistId, VideoId, Volume,
    account::Marks,
    catalogue::{Song, SongKind},
    link::{self, Pasted},
    log,
    provider::StreamProvider,
    queue::{EntryId, Repeat},
};
use serenade_innertube::{Place, Resolver, Tube};
use serenade_net::Net;
use serenade_player::{
    Command, Message, Parts, Player, Reporter, Stands, View, helper_beside_this_app,
    windows_network,
};
use serenade_services::{Accounts, Feed, Keys};
use serenade_store::{Folders, Secrets, SettingsFile, SongStore, Store};
use tokio::{
    runtime::{Handle, Runtime},
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
};

use crate::{Failure, accounts, helper};

const KEYS: &str = "keys: p, n, b, a second to seek to, v 40, m, s, r, w, q";
const HLS: &str = "visionos.hls";

#[derive(Args)]
pub struct Songs {
    /// Video ids, playlist ids or links; without any the last queue comes back
    songs: Vec<String>,
    /// Uses only the live-style segments, never the file
    #[arg(long)]
    hls: bool,
    /// Uses only YouTube's own player, in the helper process
    #[arg(long, conflicts_with = "hls")]
    official: bool,
    /// Loudness in percent
    #[arg(long)]
    volume: Option<u8>,
    /// Where the queue, the kept songs, the sign-ins and the log are
    #[arg(long, default_value = "target/play")]
    folder: PathBuf,
}

struct Nobody;

impl Reporter for Nobody {
    fn starts(&self, _: &Song, _: Option<Duration>) {}

    fn counts(&self, _: &Song, _: Option<Duration>, _: Instant) {}
}

#[derive(PartialEq)]
struct Shown {
    entry: Option<EntryId>,
    state: PlayState,
    way: Option<String>,
    has_ad: bool,
}

struct Screen {
    started: Instant,
    shown: Option<Shown>,
    has_played: bool,
}

pub fn run(songs: &Songs) -> Result<(), Failure> {
    let folders = Folders::under(&songs.folder);
    let _log = log::start(&folders.logs())?;
    let runtime = Runtime::new()?;
    runtime.block_on(play(songs, &folders))
}

async fn play(wanted: &Songs, folders: &Folders) -> Result<(), Failure> {
    let net = Net::new()?;
    let tube = Arc::new(Tube::new(net.clone(), Place::default(), None));
    let songs = find_songs(&tube, &wanted.songs).await?;
    let (player, messages, accounts) = start(wanted, folders, net, tube).await?;
    if let Some(volume) = wanted.volume {
        player.send(Command::SetVolume(Volume::from(volume)));
    }
    if !songs.is_empty() {
        player.send(Command::PlaySongs {
            songs,
            origin: None,
            first: 0,
            from: Duration::ZERO,
        });
    }
    let screen = Screen {
        started: Instant::now(),
        shown: None,
        has_played: false,
    };
    screen.follow(&player, messages).await;
    player.close().await;
    accounts.close();
    Ok(())
}

async fn start(
    wanted: &Songs,
    folders: &Folders,
    net: Net,
    tube: Arc<Tube>,
) -> Result<(Player, UnboundedReceiver<Message>, Accounts), Failure> {
    let (store, recovery) = Store::open(&folders.database())?;
    if let Some(recovery) = recovery {
        println!("the database was damaged: {recovery:?}");
    }
    let settings = SettingsFile::open(folders.settings())?.settings();
    let key = Secrets::new(folders.secrets()).key("audio")?;
    let one_way = match (wanted.hls, wanted.official) {
        (true, _) => Some(("hls", vec![HLS.to_owned()])),
        (_, true) => Some(("official", Vec::new())),
        _ => None,
    };
    let kept = one_way.as_ref().map_or("", |(folder, _)| folder);
    let kept = folders.audio().join(kept);
    let songs = SongStore::open(kept, &key, store.clone(), settings.song_cache_mb)?;
    let (accounts, solver) = accounts::open(&net, &tube, &store, folders).await?;
    let provider = Resolver::new(tube, store.clone(), songs.clone(), solver);
    let feed = Feed::new(net.clone(), folders.rules(), Keys::built_in());
    let has_every_way = one_way.is_none();
    if let Some((_, order)) = one_way {
        let mut rules = feed.best_known();
        rules.order.guest = order;
        provider.use_rules(rules);
    }
    helper::build_beside_this_tool()?;
    let devices = |notice| WindowsDevices::new(notice).expect("Windows lists its sound devices");
    let (engine, events) = Engine::start(net, songs.clone(), Handle::current(), devices)?;
    let parts = Parts {
        provider: Arc::new(provider),
        engine,
        events,
        store,
        songs,
        settings,
        feed: has_every_way.then(|| Arc::new(feed)),
        network: Arc::new(windows_network),
        listener: Arc::new(accounts.clone()),
        reporter: Arc::new(Nobody),
        start_helper: helper_beside_this_app(folders.data().to_owned()),
        parts_without_music: Arc::new(|_| Box::pin(async { Some(Arc::default()) })),
        consent_title: "YouTube asks for your consent".to_owned(),
    };
    let (player, messages) = Player::start(parts).await?;
    Ok((player, messages, accounts))
}

async fn find_songs(tube: &Tube, texts: &[String]) -> Result<Vec<Song>, Failure> {
    let mut songs = Vec::new();
    for text in texts {
        let (song, list) = match link::read(text) {
            Pasted::Song { song, list, .. } => (Some(song), list),
            Pasted::Page(page) => (None, PlaylistId::parse(page.id.as_str())),
            _ => match VideoId::parse(text) {
                Some(song) => (Some(song), None),
                None => (None, PlaylistId::parse(text)),
            },
        };
        match (song, list) {
            (Some(song), None) => songs.push(describe(tube, song).await),
            (_, Some(list)) => songs.extend(tube.up_next(None, list).await?.songs),
            (None, None) => return Err(format!("{text} is no song and no playlist").into()),
        }
    }
    Ok(songs)
}

async fn describe(tube: &Tube, id: VideoId) -> Song {
    let found = tube.up_next(Some(id.clone()), id.radio()).await;
    let known = found.ok().and_then(|found| {
        let mut songs = found.songs.into_iter();
        songs.find(|song| song.id == id)
    });
    known.unwrap_or_else(|| Song {
        title: id.as_str().to_owned(),
        id,
        artists: Vec::new(),
        album: None,
        duration: None,
        cover: None,
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    })
}

fn typed_lines() -> UnboundedReceiver<String> {
    let (send, lines) = unbounded_channel();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                return;
            }
        }
    });
    lines
}

impl Screen {
    async fn follow(mut self, player: &Player, mut messages: UnboundedReceiver<Message>) {
        let mut view = player.view();
        let mut lines = typed_lines();
        let mut has_keyboard = true;
        self.say(KEYS);
        self.list(&view.borrow().clone(), player);
        loop {
            let now = view.borrow_and_update().clone();
            self.show(&now);
            let is_idle = now.now.state == PlayState::Idle;
            if is_idle && (self.has_played || !has_keyboard) {
                return;
            }
            tokio::select! {
                changed = view.changed() => if changed.is_err() {
                    return;
                },
                Some(message) = messages.recv() => self.say(&describe_message(&message)),
                line = lines.recv(), if has_keyboard => match line.as_deref().map(str::trim) {
                    Some("q") => return,
                    Some(line) => self.obey(line, player, &now),
                    None => has_keyboard = false,
                },
            }
        }
    }

    fn list(&self, view: &View, player: &Player) {
        let count = view.queue.len();
        if let Some(entry) = view.queue.current() {
            let at = player.position().borrow().at.as_secs_f32();
            let title = &entry.song.title;
            self.say(&format!("queue: {count} songs, at {title}, {at:.1} s"));
        }
    }

    fn show(&mut self, view: &View) {
        let entry = view.queue.current();
        let way = view.now.way.as_ref().map(ToString::to_string);
        let shown = Shown {
            entry: entry.map(|entry| entry.id),
            state: view.now.state,
            way: way.clone(),
            has_ad: view.now.ad.is_some(),
        };
        self.has_played |= view.now.state == PlayState::Playing;
        if self.shown.as_ref() == Some(&shown) {
            return;
        }
        self.shown = Some(shown);
        let title = entry.map_or("nothing", |entry| &entry.song.title);
        let way = way.unwrap_or_default();
        let ad = view.now.ad.map(|left| format!(" (ad, {left:?} left)"));
        let ad = ad.unwrap_or_default();
        self.say(&format!("{:?} {way} {title}{ad}", view.now.state));
    }

    fn obey(&self, line: &str, player: &Player, view: &View) {
        let command = match line {
            "p" => Command::Toggle,
            "n" => Command::Next,
            "b" => Command::Previous,
            "w" => match view.queue.current() {
                Some(entry) => Command::OpenVideo {
                    video: entry.song.clone(),
                    of: entry.song.id.clone(),
                    stands: Stands::OwnWindow,
                    from: player.position().borrow().at,
                },
                None => return,
            },
            "m" => Command::Mute(!view.now.is_muted),
            "s" => Command::Shuffle(!view.queue.is_shuffled()),
            "r" => Command::Repeat(match view.queue.repeat() {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Off,
            }),
            other => match (
                other.parse(),
                other.strip_prefix("v ").and_then(Volume::typed),
            ) {
                (Ok(seconds), _) => Command::Seek(Duration::from_secs(seconds)),
                (_, Some(volume)) => Command::SetVolume(volume),
                _ => return self.say(KEYS),
            },
        };
        self.say(&format!("> {line}"));
        player.send(command);
    }

    fn say(&self, text: &str) {
        println!("{:8.3} {text}", self.started.elapsed().as_secs_f32());
    }
}

fn describe_message(message: &Message) -> String {
    match message {
        Message::CannotPlay { song, why } => format!("{}: {why}", song.title),
        Message::SavedSongDamaged(song) => format!("{}: the kept file is damaged", song.title),
        other => format!("{other:?}"),
    }
}
