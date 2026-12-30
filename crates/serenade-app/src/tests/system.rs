use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use global_hotkey::hotkey::HotKey;
use gpui_kit::{Role, TestAppContext, test::TestWindowExt};
use serenade_audio::PlayState;
use serenade_core::{
    Volume, brand,
    catalogue::Named,
    settings::{Settings, Shortcut, WhenClosed},
};
use serenade_player::{Command, Sleep, SleepRule};
use serenade_win::TaskbarProgress;

use super::{Stand, song};
use crate::{
    arrangement::{Mini, Presence, Side},
    desk::Desk,
    main_window,
    router::Route,
    system::{Request, shortcuts::Keyboard, taskbar::TaskbarShown, tray::TrayShown},
};

const TALL: [f32; 2] = [1200.0, 5800.0];

#[derive(Default)]
struct Keys {
    held: RefCell<Vec<u32>>,
    is_full: Cell<bool>,
}

impl Keyboard for Rc<Keys> {
    fn hold(&self, keys: HotKey) -> bool {
        if !self.is_full.get() {
            self.held.borrow_mut().push(keys.id());
        }
        !self.is_full.get()
    }

    fn let_go(&self, keys: HotKey) {
        self.held.borrow_mut().retain(|held| *held != keys.id());
    }
}

fn settings(cx: &mut TestAppContext) -> Settings {
    cx.update(|cx| Desk::of(cx).preferences.read(cx).settings().clone())
}

fn ask(request: Request, cx: &mut TestAppContext) {
    cx.update(|cx| request.obey(cx));
    cx.run_until_parked();
}

fn presence(cx: &mut TestAppContext) -> Presence {
    cx.update(|cx| Desk::of(cx).arrangement.read(cx).presence)
}

fn hot_key(keys: &str) -> u32 {
    keys.parse::<HotKey>().unwrap().id()
}

impl Stand {
    fn put_into_tray(cx: &mut TestAppContext) {
        cx.update(|cx| Desk::arrange(cx, |arrangement| arrangement.has_tray = true));
        cx.run_until_parked();
    }

    fn may_close(&self, cx: &mut TestAppContext) -> bool {
        self.act(cx, main_window::may_close)
    }

    fn plug_in(cx: &mut TestAppContext) -> Rc<Keys> {
        let keys = Rc::new(Keys::default());
        cx.update(|cx| {
            let shortcuts = Desk::of(cx).shortcuts.clone();
            let keyboard = Box::new(keys.clone());
            shortcuts.update(cx, |shortcuts, cx| shortcuts.start(keyboard, cx));
        });
        keys
    }

    fn sees(&self, text: &str, cx: &mut TestAppContext) -> bool {
        let shown = cx.update(|cx| {
            let shortcuts = Desk::of(cx).shortcuts.read(cx);
            shortcuts.trouble(Shortcut::Next, cx)
        });
        format!("{shown:?}").contains(text)
    }
}

#[gpui_kit::test]
async fn the_first_close_asks_once_and_the_music_goes_on(cx: &mut TestAppContext) {
    let mut stand = Stand::new(cx).await;
    Stand::put_into_tray(cx);
    assert!(!stand.may_close(cx));
    let question = stand.act(cx, |window, _| window.find("close-question").role());
    assert_eq!(question, Some(Role::Dialog));
    stand.press(&["escape"], cx);
    assert!(stand.act(cx, |window, _| window.try_find("close-question").is_none()));
    assert_eq!(settings(cx).when_closed, None);

    assert!(!stand.may_close(cx));
    stand.press(&["enter"], cx);
    assert_eq!(settings(cx).when_closed, Some(WhenClosed::Tray));
    assert_eq!(presence(cx), Presence::Hidden);
    assert_eq!(cx.windows().len(), 0);
    ask(Request::Show, cx);
    ask(Request::Show, cx);
    assert_eq!(presence(cx), Presence::Shown);
    stand.look_for_the_window(cx);
    assert!(stand.act(cx, |window, _| window.try_find("close-question").is_none()));
    assert!(!stand.may_close(cx));
    assert_eq!(presence(cx), Presence::Hidden);
    assert_eq!(cx.windows().len(), 0);
}

#[gpui_kit::test]
async fn the_window_comes_back_from_the_tray_as_it_was(cx: &mut TestAppContext) {
    let mut stand = Stand::new(cx).await;
    Stand::put_into_tray(cx);
    stand.open(Route::Settings, cx).await;
    cx.update(|cx| Desk::arrange(cx, |arrangement| arrangement.open(Side::Queue)));
    stand.act(cx, main_window::hide);
    ask(Request::Show, cx);
    stand.look_for_the_window(cx);
    assert!(stand.sees_id("settings-page", cx));
    let side = cx.update(|cx| Desk::of(cx).arrangement.read(cx).side());
    assert_eq!(side, Some(Side::Queue));
    stand.press(&["alt-left"], cx);
    assert!(!stand.sees_id("settings-page", cx));
}

#[gpui_kit::test]
async fn who_wants_to_quit_is_not_asked_again(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    Stand::put_into_tray(cx);
    assert!(!stand.may_close(cx));
    stand.act(cx, |window, cx| window.click("quit-instead", cx));
    assert_eq!(settings(cx).when_closed, Some(WhenClosed::Quit));
    assert_eq!(cx.windows().len(), 0);
}

#[gpui_kit::test]
async fn the_window_is_named_after_the_song(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let title = |cx: &mut TestAppContext| cx.update(|cx| crate::main_window::title(cx));
    assert_eq!(title(cx), brand::NAME);
    let mut playing = song("aaaaaaaaaaa");
    playing.title = "Digital Love".to_owned();
    playing.artists = vec![Named {
        name: "Daft Punk".to_owned(),
        page: None,
    }];
    stand.queue_songs(vec![playing], cx);
    assert_eq!(title(cx), "Digital Love · Daft Punk");
    cx.update(|cx| Desk::change_settings(cx, |settings| settings.is_private = true));
    assert_eq!(title(cx), brand::NAME);
}

#[gpui_kit::test]
async fn without_a_tray_the_window_just_closes(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    assert!(stand.may_close(cx));
    cx.update(|cx| {
        Desk::change_settings(cx, |settings| {
            settings.when_closed = Some(WhenClosed::Tray);
        });
    });
    assert!(stand.may_close(cx));
    let first_start = Stand::with([1200.0, 800.0], false, cx).await;
    Stand::put_into_tray(cx);
    assert!(first_start.may_close(cx));
}

#[gpui_kit::test]
async fn the_mini_player_leads_back_from_the_tray(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    Stand::put_into_tray(cx);
    stand.act(cx, main_window::hide);
    assert_eq!(cx.windows().len(), 0);
    ask(Request::Mini, cx);
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(presence(cx), Presence::Hidden);
    ask(Request::Show, cx);
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(presence(cx), Presence::Shown);
    let mini = cx.update(|cx| Desk::of(cx).arrangement.read(cx).mini);
    assert_eq!(mini, Mini::Closed);
}

#[gpui_kit::test]
async fn windows_shows_what_plays(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let taskbar = |cx: &mut TestAppContext| cx.update(|cx| TaskbarShown::of(cx));
    let tray = |cx: &mut TestAppContext| cx.update(|cx| TrayShown::of(cx));
    assert!(!taskbar(cx).buttons.can_press);
    assert_eq!(tray(cx).song, None);

    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.play_at(Duration::from_secs(50), cx);
    stand.view.send_modify(|view| {
        view.now.duration = Some(Duration::from_secs(200));
        view.now.sleep = Some(Sleep::AfterSong);
    });
    cx.run_until_parked();
    let shown = taskbar(cx);
    assert!(shown.buttons.can_press && shown.buttons.is_playing);
    assert_eq!(shown.buttons.toggle, "Pause");
    assert_eq!(shown.progress, TaskbarProgress::Hidden);
    let shown = tray(cx);
    let title = serenade_testkit::song("aaaaaaaaaaa").title;
    assert!(shown.song.is_some_and(|song| song.starts_with(&title)));
    assert_eq!(shown.sleep, Some(Sleep::AfterSong));

    cx.update(|cx| Desk::change_settings(cx, |settings| settings.taskbar_progress = true));
    assert_eq!(taskbar(cx).progress, TaskbarProgress::Playing(0.25));
    stand
        .view
        .send_modify(|view| view.now.state = PlayState::Paused);
    cx.run_until_parked();
    assert_eq!(taskbar(cx).progress, TaskbarProgress::Paused(0.25));
}

#[gpui_kit::test]
async fn requests_reach_the_player_and_the_window(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let sleep = Some(SleepRule::EndOfSong);
    let to = Duration::from_secs(7);
    for (request, command) in [
        (Request::Pause, Command::Pause),
        (Request::Next, Command::Next),
        (Request::SeekTo(to), Command::Seek(to)),
        (Request::Louder, Command::SetVolume(Volume::from(55))),
        (Request::Sleep(sleep), Command::SetSleepTimer(sleep)),
    ] {
        ask(request, cx);
        assert_eq!(stand.sent(), [command]);
    }
    ask(Request::TogglePrivate, cx);
    assert!(settings(cx).is_private);
    ask(Request::TogglePrivate, cx);
    assert!(!settings(cx).is_private);
    stand.sent();

    ask(Request::Open("not a link".to_owned()), cx);
    assert_eq!(stand.sent(), []);
    let link = "https://music.youtube.com/watch?v=JV7ij6ZB4u4";
    ask(Request::Open(link.to_owned()), cx);
    let asked = stand.sent();
    assert!(!asked.is_empty() || cx.update(|cx| Desk::of(cx).notices.read(cx).shown().is_some()));
}

#[gpui_kit::test]
async fn shortcuts_are_chosen_by_pressing_them(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    let keys = Stand::plug_in(cx);
    stand.open(Route::Settings, cx).await;
    stand.sent();
    let choose = |number: usize, cx: &mut TestAppContext| {
        stand.act(cx, |window, cx| window.click(("choose-keys", number), cx));
    };
    let chosen = |shortcut, cx: &mut TestAppContext| settings(cx).shortcuts.get(&shortcut).cloned();

    choose(1, cx);
    stand.press(&["escape"], cx);
    assert_eq!(chosen(Shortcut::Next, cx), None);
    choose(1, cx);
    stand.press(&["ctrl-alt-n"], cx);
    assert_eq!(chosen(Shortcut::Next, cx).as_deref(), Some("Ctrl+Alt+N"));
    assert_eq!(*keys.held.borrow(), [hot_key("Ctrl+Alt+N")]);
    let sent = stand.sent();
    assert!(matches!(sent[..], [Command::UseSettings(_)]), "{sent:?}");

    for (pressed, trouble) in [("n", "NeedsModifier"), ("ctrl-f12", "OfWindows")] {
        choose(1, cx);
        stand.press(&[pressed], cx);
        assert!(stand.sees(trouble, cx), "{pressed}");
        assert_eq!(chosen(Shortcut::Next, cx).as_deref(), Some("Ctrl+Alt+N"));
    }
    keys.is_full.set(true);
    choose(1, cx);
    stand.press(&["ctrl-alt-m"], cx);
    assert!(stand.sees("InUse", cx));
    assert_eq!(*keys.held.borrow(), [hot_key("Ctrl+Alt+N")]);
    keys.is_full.set(false);

    choose(2, cx);
    stand.press(&["ctrl-alt-n"], cx);
    assert_eq!(chosen(Shortcut::Previous, cx), None);
    choose(1, cx);
    stand.press(&["ctrl-alt-m"], cx);
    assert_eq!(*keys.held.borrow(), [hot_key("Ctrl+Alt+M")]);
    stand.act(cx, |window, cx| window.click(("remove-keys", 1usize), cx));
    assert_eq!(chosen(Shortcut::Next, cx), None);
    assert!(keys.held.borrow().is_empty());
}

#[gpui_kit::test]
async fn keys_taken_by_another_app_are_marked_after_a_start(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    cx.update(|cx| {
        Desk::change_settings(cx, |settings| {
            let shortcuts = [(Shortcut::Next, "F9"), (Shortcut::Show, "Fish")];
            settings.shortcuts = shortcuts
                .map(|(shortcut, keys)| (shortcut, keys.to_owned()))
                .into();
        });
    });
    let keys = Stand::plug_in(cx);
    assert_eq!(*keys.held.borrow(), [hot_key("F9")]);
    assert!(!stand.sees("InUse", cx));
    keys.is_full.set(true);
    cx.update(|cx| {
        let shortcuts = Desk::of(cx).shortcuts.clone();
        let keyboard = Box::new(keys.clone());
        shortcuts.update(cx, |shortcuts, cx| shortcuts.start(keyboard, cx));
    });
    assert!(stand.sees("InUse", cx));
}
