use std::time::Duration;

use gpui_kit::{
    MouseButton, Pixels, Point, Role, TestAppContext,
    test::{TestEventExt, TestQueryExt, TestWindowExt},
};
use serenade_core::{
    account::Opinion,
    bans::Ban,
    catalogue::{Named, Song, SongKind},
    cuts::Cuts,
    settings::{Place, Settings},
};
use serenade_player::Command;
use serenade_testkit::song;

use super::{ALBUM, ARTIST, Stand, clerk::Asked, first_song, page_link};
use crate::{
    desk::Desk,
    playing::{How, Rest},
    router::{Part, Route},
};

const TALL: [f32; 2] = [1200.0, 5200.0];
const IDS: [&str; 4] = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc", "ddddddddddd"];

fn settings(cx: &mut TestAppContext) -> Settings {
    cx.update(|cx| Desk::of(cx).preferences.read(cx).settings().clone())
}

pub(super) fn change(cx: &mut TestAppContext, change: impl FnOnce(&mut Settings)) {
    cx.update(|cx| Desk::change_settings(cx, change));
    cx.run_until_parked();
}

fn by(artist: &str, id: &str) -> Song {
    Song {
        artists: vec![Named {
            name: artist.to_owned(),
            page: None,
        }],
        ..song(id)
    }
}

fn play_all(songs: Vec<Song>, how: How, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let playing = Desk::of(cx).playing.clone();
        playing.update(cx, |playing, cx| {
            playing.play_all(songs, None, how, Rest::Nothing, cx);
        });
    });
    cx.run_until_parked();
}

impl Stand {
    pub(super) fn labels(&self, role: Role, cx: &mut TestAppContext) -> Vec<String> {
        let elements = self.act(cx, |window, _| window.elements());
        let named = elements.iter().filter(|it| it.role() == Some(role));
        named
            .filter_map(|it| it.label().map(str::to_owned))
            .collect()
    }

    pub(super) fn in_menu(&self, label: &str, cx: &mut TestAppContext) -> Point<Pixels> {
        let elements = self.act(cx, |window, _| window.elements());
        let mut entries = elements
            .iter()
            .filter(|it| it.role() == Some(Role::MenuItem));
        let entry = entries.find(|it| it.label() == Some(label));
        let entry = entry.unwrap_or_else(|| panic!("the menu has no {label}"));
        entry.bounds().center()
    }

    pub(super) fn pick(&self, path: &[&str], cx: &mut TestAppContext) {
        let mut place = Point::default();
        for label in path {
            place = self.in_menu(label, cx);
            self.act(cx, |window, cx| window.pointer_move(place, None, cx));
        }
        self.act(cx, |window, cx| {
            window.pointer_down(place, MouseButton::Left, cx);
            window.pointer_up(place, MouseButton::Left, cx);
        });
    }

    pub(super) fn right_click(&self, id: &'static str, cx: &mut TestAppContext) {
        self.act(cx, |window, cx| window.right_click(id, cx));
    }
}

#[gpui_kit::test]
async fn songs_and_artists_are_banned_in_menus_and_come_back(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.open(Route::Page(page_link(ALBUM)), cx).await;
    stand.right_click("row-0-1", cx);
    stand.pick(&["Never play", "This song"], cx);
    let bans = settings(cx).never_play;
    let banned: Vec<_> = bans.iter().cloned().collect();
    assert!(matches!(&banned[..], [Ban::Song { .. }]), "{banned:?}");
    stand.act(cx, |window, cx| window.click("notice-button", cx));
    assert_eq!(settings(cx).never_play.iter().len(), 0);

    stand.open(Route::Page(page_link(ARTIST)), cx).await;
    stand.act(cx, |window, cx| window.click("more", cx));
    stand.pick(&["Never play this artist"], cx);
    let bans = settings(cx).never_play;
    let artist = bans.iter().next().cloned();
    assert!(matches!(&artist, Some(Ban::Artist(artist)) if artist.page.is_some()));
    assert!(stand.sent().iter().any(|command| {
        matches!(command, Command::UseSettings(settings) if settings.never_play == bans)
    }));
    stand.act(cx, |window, cx| window.click("more", cx));
    stand.in_menu("Play this artist again", cx);
    stand.press(&["escape"], cx);

    stand.open(Route::Settings, cx).await;
    stand.act(cx, |window, cx| window.click(("lift-ban", 0usize), cx));
    assert_eq!(settings(cx).never_play.iter().len(), 0);
}

#[gpui_kit::test]
async fn a_list_starts_with_the_first_song_that_is_wanted(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let songs = || vec![by("A", IDS[0]), by("B", IDS[1]), by("C", IDS[2])];
    let started = |stand: &Stand| {
        let sent = stand.sent();
        let first = sent.iter().find_map(first_song);
        first.map(|song| song.id.as_str().to_owned())
    };
    let ban = |name: &str| Ban::Artist(by(name, IDS[0]).artists.remove(0));
    change(cx, |settings| settings.never_play.add(ban("A")));
    cx.update(|cx| {
        let household = Desk::of(cx).household.clone();
        let disliked = song(IDS[1]);
        household.update(cx, |household, cx| {
            household.rate(&disliked, Opinion::Disliked, cx);
        });
    });
    cx.run_until_parked();
    for how in [How::InOrder, How::Shuffled] {
        play_all(songs(), how, cx);
        assert_eq!(started(&stand).as_deref(), Some(IDS[2]), "{how:?}");
    }
    change(cx, |settings| settings.never_play.add(ban("C")));
    play_all(songs(), How::InOrder, cx);
    assert_eq!(started(&stand), None);
    stand.see("notice", cx).await;
    change(cx, |settings| settings.skip_disliked = false);
    play_all(songs(), How::InOrder, cx);
    assert_eq!(started(&stand).as_deref(), Some(IDS[1]));
}

#[gpui_kit::test]
async fn shelves_of_home_are_hidden_and_brought_back(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    let shelves = |cx: &mut TestAppContext| stand.labels(Role::Heading, cx);
    let before = shelves(cx);
    stand.act(cx, |window, cx| {
        window.hover(("title", 0usize), cx);
    });
    stand.act(cx, |window, cx| window.click(("hide", 0usize), cx));
    let after = shelves(cx);
    assert!(!after.contains(&before[0]) && after.contains(&before[1]));
    stand.act(cx, |window, cx| window.click("notice-button", cx));
    assert_eq!(shelves(cx), before);

    stand.right_click("card-1-0", cx);
    stand.pick(&[&format!("Hide “{}”", before[1])], cx);
    let hidden = settings(cx).hidden_shelves;
    assert_eq!(hidden.iter().collect::<Vec<_>>(), [&before[1]]);
    stand.open(Route::Explore, cx).await;
    let buttons = stand.labels(Role::Button, cx);
    assert!(!buttons.iter().any(|label| label == "Hide this shelf"));

    stand.open(Route::Settings, cx).await;
    stand.act(cx, |window, cx| window.click(("show-shelf", 0usize), cx));
    assert!(settings(cx).hidden_shelves.is_empty());
}

#[gpui_kit::test]
async fn entries_of_the_sidebar_come_and_go(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.open(Route::Settings, cx).await;
    let is_there = |id: &'static str, cx: &mut TestAppContext| {
        stand.act(cx, |window, _| window.try_find(id).is_some())
    };
    for (switch, entry) in [
        ("show-explore", "explore"),
        ("show-library", "library"),
        ("show-liked", "liked-songs"),
        ("show-downloads", "downloads"),
    ] {
        assert!(is_there(entry, cx), "{entry}");
        stand.act(cx, |window, cx| window.click(switch, cx));
        assert!(!is_there(entry, cx), "{entry}");
    }
    assert!(is_there("home", cx) && is_there("settings", cx));
    assert_eq!(settings(cx).hidden_places.len(), 4);
    stand.act(cx, |window, cx| window.click("show-library", cx));
    assert!(is_there("library", cx));
    assert!(!settings(cx).hidden_places.contains(&Place::Library));
}

#[gpui_kit::test]
async fn the_row_of_a_video_shows_that_its_album_version_plays(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let video = Song {
        kind: SongKind::Video,
        ..song(IDS[0])
    };
    let version = Song {
        counterpart: Some(video.id.clone()),
        ..song(IDS[1])
    };
    assert!(video.is_same_as(&version));
    *stand.clerk.likes.lock().unwrap() = vec![video, song(IDS[2])];
    stand.open(Route::Liked, cx).await;
    let playing_rows = |cx: &mut TestAppContext| {
        cx.update(|cx| match Desk::of(cx).router.read(cx).shown() {
            Some(crate::router::Shown::Page(page)) => page.read(cx).playing_rows(),
            _ => Vec::new(),
        })
    };
    assert_eq!(playing_rows(cx), Vec::<usize>::new());
    stand.queue_songs(vec![version], cx);
    assert_eq!(playing_rows(cx), [0]);
}

#[gpui_kit::test]
async fn parts_that_are_left_out_are_marked_on_the_seek_bar(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&[IDS[0]], cx);
    let seconds = Duration::from_secs;
    stand.view.send_modify(|view| {
        view.now.duration = Some(seconds(200));
        view.now.cuts = Cuts::new([seconds(0)..seconds(20)], seconds(200));
    });
    cx.run_until_parked();
    let bar = stand.act(cx, |window, _| window.find("seek").bounds());
    let gap = stand.act(cx, |window, _| window.find(("gap", 0usize)).bounds());
    assert_eq!(gap.left(), bar.left());
    let part = gap.size.width / bar.size.width;
    assert!((0.095..0.105).contains(&part), "{part}");
}

#[gpui_kit::test]
async fn private_mode_says_what_is_forgotten_and_shows_its_own_lists(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.open(Route::Library(Part::History), cx).await;
    let notice = |cx: &mut TestAppContext| {
        let notice = stand.act(cx, |window, _| window.find("notice"));
        notice.label().unwrap().to_owned()
    };
    let set = |is_private, cx: &mut TestAppContext| {
        cx.update(|cx| crate::views::account::set_private(is_private, cx));
        cx.run_until_parked();
    };
    set(true, cx);
    assert!(notice(cx).contains("search and like"));
    assert_eq!(stand.clerk.asked(), [Asked::BePrivate(true)]);
    set(false, cx);
    assert_eq!(stand.clerk.asked(), [Asked::BePrivate(false)]);
    stand.clerk.sign_in_someone();
    cx.run_until_parked();
    set(true, cx);
    assert!(notice(cx).contains("Likes still go to your account"));
}

#[gpui_kit::test]
async fn the_first_start_asks_about_sponsorblock(cx: &mut TestAppContext) {
    let stand = Stand::with([760.0, 900.0], false, cx).await;
    let skips = |cx: &mut TestAppContext| settings(cx).in_force().skip_parts_without_music;
    stand.act(cx, |window, cx| window.click("welcome-sponsorblock", cx));
    assert!(settings(cx).skip_parts_without_music && !skips(cx));
    stand.act(cx, |window, cx| window.click("welcome-done", cx));
    assert!(skips(cx));
}
