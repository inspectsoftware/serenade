use std::{collections::BTreeMap, sync::Arc, time::Duration};

use gpui_kit::{
    MouseButton, TestAppContext,
    test::{TestEventExt, TestQueryExt, TestWindowExt},
};
use serenade_audio::PlayState;
use serenade_core::{
    PageId, Volume,
    account::Opinion,
    catalogue::{Named, Song},
    listen::ListenService,
    settings::{LOCAL_PORT, Settings},
};
use serenade_player::{Command, Position, Stands, Watched};
use serenade_services::{DiscordState, ListenAccount, ListenAccounts, LocalCommand, LocalState};

use super::{
    ARTIST, Stand,
    clerk::Asked,
    song,
    switchboard::{Dialled, PERMISSION},
};
use crate::{connections, desk::Desk, router::Route};

const TALL: [f32; 2] = [1200.0, 5800.0];
const OTHER: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";
const IDS: [&str; 3] = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"];

fn settings(cx: &mut TestAppContext) -> Settings {
    cx.update(|cx| Desk::of(cx).preferences.read(cx).settings().clone())
}

fn change(cx: &mut TestAppContext, change: impl FnOnce(&mut Settings)) {
    cx.update(|cx| Desk::change_settings(cx, change));
    cx.run_until_parked();
}

fn known(service: ListenService, is_over: bool) -> BTreeMap<ListenService, ListenAccount> {
    let name = "anna".to_owned();
    BTreeMap::from([(service, ListenAccount { name, is_over })])
}

impl Stand {
    async fn at_settings(cx: &mut TestAppContext) -> Self {
        let stand = Self::sized(TALL, cx).await;
        stand.open(Route::Settings, cx).await;
        stand
    }

    pub(super) fn click_on(&self, id: &'static str, cx: &mut TestAppContext) {
        self.act(cx, |window, cx| window.click(id, cx));
    }

    fn click_field(&self, label: &str, cx: &mut TestAppContext) {
        let elements = self.act(cx, |window, _| window.elements());
        let field = elements.iter().find(|it| it.label() == Some(label));
        let place = field.expect(label).bounds().center();
        self.act(cx, |window, cx| {
            window.pointer_down(place, MouseButton::Left, cx);
            window.pointer_up(place, MouseButton::Left, cx);
        });
    }

    fn trouble(service: ListenService, cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| {
            connections::of(cx)
                .trouble(service)
                .map(|it| it.to_string())
        })
    }

    fn accounts(&self, accounts: ListenAccounts, cx: &mut TestAppContext) {
        self.switchboard.accounts.send_replace(accounts);
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn the_status_on_discord_is_off_until_it_is_wanted(cx: &mut TestAppContext) {
    let stand = Stand::at_settings(cx).await;
    stand.queue(&IDS, cx);
    stand.play_at(Duration::from_secs(1), cx);
    assert!(!stand.switchboard.choice.borrow().is_on);
    assert_eq!(stand.switchboard.broadcast.borrow().song, None);
    assert!(!stand.has("discord-artist", cx));
    stand.click_on("discord", cx);
    let choice = *stand.switchboard.choice.borrow();
    assert!(choice.is_on && choice.shows_artist && choice.shows_cover);
    assert!(stand.switchboard.broadcast.borrow().is_playing);
    for part in [
        "discord-artist",
        "discord-cover",
        "discord-time",
        "discord-link",
        "discord-invitation",
    ] {
        stand.click_on(part, cx);
    }
    let choice = *stand.switchboard.choice.borrow();
    assert_eq!(settings(cx).discord, choice);
    assert!(choice.is_on && !choice.shows_artist && !choice.shows_cover);
    assert!(!choice.shows_time && !choice.shows_link && !choice.shows_invitation);
    stand
        .switchboard
        .discord
        .send_replace(DiscordState::NotFound);
    cx.run_until_parked();
    let state = cx.update(|cx| connections::of(cx).discord());
    assert_eq!(state, DiscordState::NotFound);
}

fn by(id: &str, artist: &str, page: &str) -> Song {
    let mut song = song(id);
    song.artists = vec![Named {
        name: artist.to_owned(),
        page: PageId::parse(page),
    }];
    song
}

#[gpui_kit::test]
async fn the_picture_of_an_artist_is_asked_for_once(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let [first, second, third] = IDS;
    let songs = [
        by(first, "Anna", ARTIST),
        by(second, "Anna", ARTIST),
        by(third, "Bob", OTHER),
    ];
    let asked = || {
        let pages = stand.catalogue.asked_pages.lock().unwrap();
        pages
            .iter()
            .filter(|page| page.starts_with("UC"))
            .cloned()
            .collect::<Vec<_>>()
    };
    let told = || stand.switchboard.broadcast.borrow().portrait.clone();
    let turn_on = |settings: &mut Settings| settings.discord.is_on = true;

    stand.queue_songs(songs.to_vec(), cx);
    stand.play_at(Duration::from_secs(1), cx);
    assert!(asked().is_empty());
    change(cx, |settings| settings.is_private = true);
    change(cx, turn_on);
    assert!(asked().is_empty() && told().is_none());
    change(cx, |settings| settings.is_private = false);
    assert_eq!(asked(), [ARTIST]);
    assert_eq!(told().unwrap().name, "Anna");

    for (songs, name) in [
        (&songs[1..], "Anna"),
        (&songs[2..], "Bob"),
        (&songs[..], "Anna"),
    ] {
        stand.queue_songs(songs.to_vec(), cx);
        assert_eq!(told().unwrap().name, name);
    }
    assert_eq!(asked(), [ARTIST, OTHER]);
}

#[gpui_kit::test]
async fn what_plays_is_told_and_private_mode_tells_nothing(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    change(cx, |settings| settings.local_connection = true);
    stand.queue(&IDS, cx);
    stand.view.send_modify(|view| {
        view.now.duration = Some(Duration::from_secs(200));
        view.now.volume = Volume::from(30);
    });
    let entry = stand.view.borrow().queue.current().map(|entry| entry.id);
    stand
        .position
        .send_modify(|position| position.entry = entry);
    stand.play_at(Duration::from_secs(10), cx);
    let told = stand.switchboard.broadcast.borrow().clone();
    assert_eq!(told.song.as_ref().unwrap().id.as_str(), IDS[0]);
    assert_eq!(told.place.at, Duration::from_secs(10));
    assert!(told.is_playing && told.place.rate > 0.0 && !told.is_liked);
    assert_eq!(told.length, Some(Duration::from_secs(200)));
    assert_eq!(told.volume, Volume::from(30));
    let next: Vec<_> = told.next.iter().map(|song| song.id.as_str()).collect();
    assert_eq!(next, IDS[1..]);
    assert!(told.colours.accent.starts_with('#') && told.colours.accent.len() == 7);

    change(cx, |settings| settings.is_private = true);
    let told = stand.switchboard.broadcast.borrow().clone();
    assert!(told.is_private && told.is_playing);
    assert!(told.song.is_none() && told.next.is_empty() && told.cover.is_none());
    assert_eq!(told.length, None);

    change(cx, |settings| settings.is_private = false);
    stand
        .view
        .send_modify(|view| view.now.state = PlayState::Paused);
    cx.run_until_parked();
    let told = stand.switchboard.broadcast.borrow().clone();
    assert!(!told.is_playing && told.place.rate.abs() < f64::EPSILON);
    assert!(told.song.is_some());
}

#[gpui_kit::test]
async fn a_video_that_plays_is_shown_instead_of_the_song(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    change(cx, |settings| settings.discord.is_on = true);
    stand.queue(&IDS, cx);
    let length = Duration::from_secs(90);
    let at = Duration::from_secs(30);
    let told = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        let told = stand.switchboard.broadcast.borrow().clone();
        let id = told.song.unwrap().id.to_string();
        (id, told.is_playing, told.length, told.place)
    };
    stand.position.send_replace(Position {
        entry: None,
        at,
        rate: 1.0,
    });
    for stands in [Stands::Inside, Stands::OwnWindow] {
        stand.view.send_modify(|view| {
            view.now.state = PlayState::Playing;
            view.now.duration = Some(length);
            view.now.ad = None;
            view.now.watched = Some(Watched {
                song: Arc::new(song("vvvvvvvvvvv")),
                stands,
            });
        });
        let (id, is_playing, told_length, place) = told(cx);
        assert_eq!((id.as_str(), is_playing), ("vvvvvvvvvvv", true));
        assert_eq!((told_length, place.at), (Some(length), at));
    }
    let ad = Some(Duration::from_secs(9));
    stand.view.send_modify(|view| view.now.ad = ad);
    let (_, _, told_length, place) = told(cx);
    assert_eq!(told_length, None);
    assert!(place.rate.abs() < f64::EPSILON);
    stand.view.send_modify(|view| {
        view.now.state = PlayState::Paused;
        view.now.watched = None;
    });
    let (id, is_playing, ..) = told(cx);
    assert_eq!((id.as_str(), is_playing), (IDS[0], false));
}

#[gpui_kit::test]
async fn the_status_on_discord_is_offered_once(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let offer = |cx: &mut TestAppContext| {
        cx.update(connections::offer_discord);
        stand.has("notice", cx)
    };
    change(cx, |settings| settings.is_private = true);
    assert!(!offer(cx));
    change(cx, |settings| settings.is_private = false);
    assert!(offer(cx));
    stand.click_on("notice-button", cx);
    assert!(settings(cx).discord.is_on);
    change(cx, |settings| settings.discord.is_on = false);
    assert!(!offer(cx));
}

#[gpui_kit::test]
async fn a_status_that_was_chosen_is_not_offered(cx: &mut TestAppContext) {
    let stand = Stand::at_settings(cx).await;
    stand.click_on("discord", cx);
    cx.update(connections::offer_discord);
    assert!(!stand.has("notice", cx));
    stand.click_on("discord", cx);
    cx.update(connections::offer_discord);
    assert!(!stand.has("notice", cx));
}

#[gpui_kit::test]
async fn last_fm_is_connected_in_the_browser(cx: &mut TestAppContext) {
    let stand = Stand::at_settings(cx).await;
    stand.click_on("connect-last-fm", cx);
    assert_eq!(stand.switchboard.dialled(), [Dialled::LastFm]);
    assert_eq!(cx.opened_url().as_deref(), Some(PERMISSION));
    let offered = ListenAccounts {
        offers_last_fm: true,
        ..ListenAccounts::default()
    };
    let waiting = ListenAccounts {
        waits_for_browser: true,
        ..offered.clone()
    };
    stand.accounts(waiting, cx);
    assert!(!stand.has("connect-last-fm", cx));
    stand.click_on("stop-connecting", cx);
    assert_eq!(stand.switchboard.dialled(), [Dialled::Stop]);
    let joined = |is_over| ListenAccounts {
        known: known(ListenService::LastFm, is_over),
        ..offered.clone()
    };
    stand.accounts(joined(false), cx);
    assert!(!stand.has("connect-last-fm", cx));
    stand.accounts(joined(true), cx);
    assert!(stand.has("connect-last-fm", cx));
    stand.click_on("leave-last-fm", cx);
    let left = Dialled::Leave(ListenService::LastFm);
    assert_eq!(stand.switchboard.dialled(), [left]);

    stand.accounts(offered, cx);
    stand.switchboard.refuse();
    stand.click_on("connect-last-fm", cx);
    assert!(Stand::trouble(ListenService::LastFm, cx).is_some());
    assert!(stand.has("audioscrobbler", cx));
    stand.accounts(ListenAccounts::default(), cx);
    assert!(!stand.has("connect-last-fm", cx));
    assert!(!stand.has("audioscrobbler", cx));
}

#[gpui_kit::test]
async fn listenbrainz_takes_a_token(cx: &mut TestAppContext) {
    let stand = Stand::at_settings(cx).await;
    stand.click_on("connect-listenbrainz", cx);
    assert_eq!(stand.switchboard.dialled(), []);
    stand.act(cx, |window, cx| window.input("my-token", cx));
    stand.press(&["enter"], cx);
    let asked = [Dialled::ListenBrainz("my-token".into())];
    assert_eq!(stand.switchboard.dialled(), asked);
    assert_eq!(Stand::trouble(ListenService::ListenBrainz, cx), None);
    stand.switchboard.refuse();
    stand.act(cx, |window, cx| window.input("wrong", cx));
    stand.click_on("connect-listenbrainz", cx);
    let asked = [Dialled::ListenBrainz("wrong".into())];
    assert_eq!(stand.switchboard.dialled(), asked);
    let trouble = Stand::trouble(ListenService::ListenBrainz, cx).unwrap();
    assert!(trouble.contains("does not know"), "{trouble}");
    let joined = ListenAccounts {
        known: known(ListenService::ListenBrainz, false),
        ..ListenAccounts::default()
    };
    stand.accounts(joined, cx);
    assert!(!stand.has("connect-listenbrainz", cx));
    stand.click_on("leave-listenbrainz", cx);
    let left = Dialled::Leave(ListenService::ListenBrainz);
    assert_eq!(stand.switchboard.dialled(), [left]);
}

#[gpui_kit::test]
async fn the_local_connection_opens_moves_and_gets_new_tokens(cx: &mut TestAppContext) {
    let stand = Stand::at_settings(cx).await;
    let door = || {
        let door = stand.switchboard.door.borrow().clone();
        door.map(|door| (door.port, door.token))
    };
    assert_eq!(door(), None);
    assert!(!stand.has("copy-overlay", cx));
    stand.click_on("local-connection", cx);
    assert_eq!(door(), Some((LOCAL_PORT, "token-0".into())));
    let taken = LocalState::Taken {
        port: LOCAL_PORT,
        free: Some(26_540),
    };
    stand.switchboard.local.send_replace(taken);
    cx.run_until_parked();
    stand.click_on("use-free-port", cx);
    assert_eq!(door(), Some((26_540, "token-0".into())));
    stand
        .switchboard
        .local
        .send_replace(LocalState::Open { port: 26_540 });
    cx.run_until_parked();
    assert!(!stand.has("use-free-port", cx));
    stand.click_on("new-token", cx);
    assert_eq!(door(), Some((26_540, "token-1".into())));
    stand.click_on("copy-overlay", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let link = "http://127.0.0.1:26540/overlay?token=token-1";
    assert_eq!(copied.as_deref(), Some(link));
    for (typed, port) in [("80", 26_540), ("30000", 30_000)] {
        stand.click_field("Port", cx);
        stand.press(&["ctrl-a"], cx);
        stand.act(cx, |window, cx| window.input(typed, cx));
        stand.press(&["enter"], cx);
        assert_eq!(settings(cx).local_port, port);
    }
    stand.click_on("local-connection", cx);
    assert_eq!(door(), None);
}

#[gpui_kit::test]
async fn programs_on_this_pc_control_the_music(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&IDS, cx);
    stand.sent();
    let tell = |command, cx: &mut TestAppContext| {
        stand.switchboard.commands.send(command).unwrap();
        cx.run_until_parked();
    };
    tell(LocalCommand::Toggle, cx);
    tell(LocalCommand::Seek(Duration::from_secs(7)), cx);
    tell(LocalCommand::SetVolume(Volume::from(12)), cx);
    let expected = [
        Command::Toggle,
        Command::Seek(Duration::from_secs(7)),
        Command::SetVolume(Volume::from(12)),
    ];
    assert_eq!(stand.sent(), expected);
    let rated = |stand: &Stand| {
        let asked = stand.clerk.asked();
        let rated = asked.into_iter().filter_map(|asked| match asked {
            Asked::Rate(song, opinion) => Some((song.to_string(), opinion)),
            _ => None,
        });
        rated.collect::<Vec<_>>()
    };
    tell(LocalCommand::Like(Some(false)), cx);
    assert_eq!(rated(&stand), []);
    tell(LocalCommand::Like(Some(true)), cx);
    tell(LocalCommand::Like(None), cx);
    let liked = (IDS[0].to_owned(), Opinion::Liked);
    assert_eq!(rated(&stand)[0], liked);
}
