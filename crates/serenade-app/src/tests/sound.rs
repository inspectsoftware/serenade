use std::time::Duration;

use gpui_kit::{AppContext, Pixels, Point, TestAppContext, point, px, test::TestWindowExt};
use serenade_core::{
    effects::{Crossfade, Equalizer, Pitch, Preset, Speed, Tune},
    settings::Settings,
};
use serenade_player::{Command, Sleep, SleepRule};

use super::{HALF_A_SECOND, Stand, three_lines};
use crate::{desk::Desk, router::Route};

const MINUTE: Duration = Duration::from_mins(1);
const TALL: [f32; 2] = [1200.0, 2400.0];

fn settings(cx: &mut TestAppContext) -> Settings {
    cx.update(|cx| Desk::of(cx).preferences.read(cx).settings().clone())
}

fn equalizer(cx: &mut TestAppContext) -> Equalizer {
    settings(cx).equalizer
}

fn tune(percent: u16, semitones: i8) -> Tune {
    Tune {
        speed: Speed::from_percent(percent),
        pitch: Pitch::from_semitones(semitones),
    }
}

impl Stand {
    fn pull(
        &self,
        id: &'static str,
        to: impl Fn([Pixels; 4]) -> [Pixels; 2],
        cx: &mut TestAppContext,
    ) {
        self.act(cx, |window, cx| {
            let bounds = window.find(id).bounds();
            let sides = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
            let [x, y] = to(sides);
            let to: Point<Pixels> = point(x, y);
            window.drag(bounds.center(), to, cx);
        });
    }

    fn walk_to(&self, id: &'static str, cx: &mut TestAppContext) {
        for _ in 0..80 {
            if self.act(cx, |window, _| window.find(id).focused()) == Some(true) {
                return;
            }
            self.press(&["tab"], cx);
        }
        panic!("the tab key does not reach {id}");
    }

    pub(super) fn has(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        self.act(cx, |window, _| window.try_find(id).is_some())
    }

    fn tune_is(&self, tune: Tune, cx: &mut TestAppContext) {
        self.view.send_modify(|view| view.now.tune = tune);
        cx.run_until_parked();
    }

    fn sleep_is(&self, sleep: Option<Sleep>, cx: &mut TestAppContext) {
        self.view.send_modify(|view| view.now.sleep = sleep);
        cx.run_until_parked();
    }

    fn last_tune(&self) -> Option<Tune> {
        let mut tunes = self.sent().into_iter().filter_map(|command| match command {
            Command::SetTune(tune) => Some(tune),
            _ => None,
        });
        tunes.next_back()
    }
}

#[gpui_kit::test]
async fn speed_and_pitch_change_and_go_back_to_normal(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.press(&["e"], cx);
    stand.sent();
    stand.pull("speed", |[_, top, right, _]| [right, top], cx);
    assert_eq!(stand.last_tune(), Some(tune(200, 0)));
    stand.tune_is(tune(200, 0), cx);
    stand.walk_to("pitch", cx);
    stand.press(&["right"], cx);
    assert_eq!(stand.last_tune(), Some(tune(200, 1)));
    stand.tune_is(tune(125, 1), cx);
    let chip = stand.act(cx, |window, _| window.find("tune"));
    assert_eq!(chip.label(), Some("1.25×"));
    stand.act(cx, |window, cx| window.click("normal-tune", cx));
    assert_eq!(stand.last_tune(), Some(Tune::default()));
    stand.tune_is(Tune::default(), cx);
    assert!(!stand.has("normal-tune", cx) && !stand.has("tune", cx));
}

#[gpui_kit::test]
async fn a_moved_band_switches_the_equalizer_on(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.press(&["e"], cx);
    stand.pull("band-1000", |[left, top, _, _]| [left, top], cx);
    let now = equalizer(cx);
    assert!(now.is_on);
    assert_eq!(now.curve.bands.map(|band| band.get()), {
        let mut bands = [0.0; 10];
        bands[5] = 12.0;
        bands
    });
    stand.walk_to("band-31", cx);
    stand.press(&["down"], cx);
    assert_eq!(equalizer(cx).curve.bands[0].get(), -0.5);
    stand.act(cx, |window, cx| window.double_click("band-1000", cx));
    assert!(equalizer(cx).curve.bands[5].is_zero());
    let used = stand
        .sent()
        .into_iter()
        .rev()
        .find_map(|command| match command {
            Command::UseSettings(settings) => Some(settings.equalizer),
            _ => None,
        });
    assert_eq!(used, Some(equalizer(cx)));
    stand.act(cx, |window, cx| window.click("equalizer", cx));
    assert!(!equalizer(cx).is_on);
}

#[gpui_kit::test]
async fn presets_are_chosen_kept_and_removed(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.press(&["e"], cx);
    assert!(!stand.has("keep-preset", cx), "flat needs no preset");
    stand.act(cx, |window, cx| window.click("preset", cx));
    stand.press(&["down", "enter"], cx);
    let now = equalizer(cx);
    assert!(now.is_on);
    assert_eq!(now.curve, Preset::MoreBass.curve());
    stand.walk_to("preamp", cx);
    stand.press(&["right"], cx);
    let own = equalizer(cx).curve;
    stand.act(cx, |window, cx| window.click("keep-preset", cx));
    stand.press(&["enter"], cx);
    assert!(equalizer(cx).own.is_empty(), "a preset needs a name");
    stand.press(&["escape"], cx);
    assert!(stand.has("sound-panel", cx) && stand.has("keep-preset", cx));
    stand.act(cx, |window, cx| window.click("keep-preset", cx));
    stand.act(cx, |window, cx| window.input("Kitchen", cx));
    stand.press(&["enter"], cx);
    assert_eq!(equalizer(cx).own_preset().map(|own| own.curve), Some(own));
    let button = stand.act(cx, |window, _| window.find("preset"));
    assert_eq!(button.label(), Some("Equalizer preset: Kitchen"));
    stand.act(cx, |window, cx| window.click("forget-preset", cx));
    let now = equalizer(cx);
    assert!(now.own.is_empty() && now.curve == own, "the sound stays");
}

#[gpui_kit::test]
async fn the_sleep_timer_is_set_seen_and_stopped(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.press(&["e"], cx);
    stand.sent();
    stand.act(cx, |window, cx| window.click("sleep", cx));
    stand.press(&["down", "down", "enter"], cx);
    let quarter = SleepRule::After(15 * MINUTE);
    assert_eq!(stand.sent(), [Command::SetSleepTimer(Some(quarter))]);
    stand.press(&["e"], cx);
    stand.sleep_is(Some(Sleep::InMinutes(12)), cx);
    let chip = stand.act(cx, |window, _| window.find("sleep-timer"));
    assert_eq!(chip.label(), Some("12 min"));
    stand.act(cx, |window, cx| window.click("sleep-timer", cx));
    stand.press(&["down", "down", "enter"], cx);
    let longer = SleepRule::After(17 * MINUTE);
    assert_eq!(stand.sent(), [Command::SetSleepTimer(Some(longer))]);
    stand.sleep_is(Some(Sleep::AfterSong), cx);
    stand.act(cx, |window, cx| window.click("sleep-timer", cx));
    stand.press(&["down", "down", "enter"], cx);
    assert_eq!(stand.sent(), [Command::SetSleepTimer(None)]);
    stand.sleep_is(None, cx);
    assert!(!stand.has("sleep-timer", cx));
}

#[gpui_kit::test]
async fn the_sound_controls_rest_while_the_official_player_plays(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.tune_is(tune(150, 0), cx);
    stand.press(&["e"], cx);
    stand.play_officially(cx);
    stand.act(cx, |window, _| window.find("sound-rests"));
    assert!(!stand.has("tune", cx) && !stand.has("normal-tune", cx));
    let before = settings(cx);
    stand.sent();
    let to_the_corner = |[left, top, _, _]: [Pixels; 4]| [left, top];
    for id in ["speed", "pitch", "band-62", "preamp"] {
        stand.pull(id, to_the_corner, cx);
    }
    for id in ["equalizer", "preset"] {
        stand.act(cx, |window, cx| window.click(id, cx));
    }
    stand.open(Route::Settings, cx).await;
    stand.pull("crossfade", |[_, top, right, _]| [right, top], cx);
    stand.act(cx, |window, cx| window.click("skip-silence", cx));
    stand.act(cx, |window, cx| window.click("device", cx));
    let menu = cx.update(|cx| Desk::of(cx).menu.read(cx).shown().is_some());
    assert!(!menu);
    assert_eq!(settings(cx), before);
    assert_eq!(stand.last_tune(), None);
    stand.act(cx, |window, cx| window.click("sleep", cx));
    let menu = cx.update(|cx| Desk::of(cx).menu.read(cx).shown().is_some());
    assert!(menu, "the sleep timer works with every player");
}

#[gpui_kit::test]
async fn crossfade_and_silence_are_settings(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.open(Route::Settings, cx).await;
    let before = settings(cx);
    assert_eq!(before.crossfade_seconds, Crossfade::default());
    assert!(!before.skip_silence);
    stand.walk_to("crossfade", cx);
    stand.press(&["right", "right", "right"], cx);
    stand.act(cx, |window, cx| window.click("skip-silence", cx));
    let now = settings(cx);
    assert_eq!(now.crossfade_seconds, Crossfade::from(3));
    assert!(now.skip_silence);
    assert!(matches!(stand.sent().last(), Some(Command::UseSettings(used)) if *used == now));
    stand.act(cx, |window, cx| window.click("open-sound", cx));
    assert!(stand.has("sound-panel", cx));
}

#[gpui_kit::test]
async fn the_sound_panel_opens_in_the_smallest_window(cx: &mut TestAppContext) {
    let stand = Stand::sized([760.0, 520.0], cx).await;
    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.act(cx, |window, cx| window.click("sound", cx));
    assert!(stand.has("sound-panel", cx));
    assert_eq!(stand.unnamed_controls(cx).1, Vec::<String>::new());
    stand.press(&["escape"], cx);
    assert!(!stand.has("sound-panel", cx));
}

#[gpui_kit::test]
async fn speed_and_sleep_leave_room_for_the_rest_of_the_footer(cx: &mut TestAppContext) {
    for width in [674.0, 760.0, 820.0, 854.0, 900.0, 1060.0] {
        let stand = Stand::sized([width, 600.0], cx).await;
        stand.queue(&["aaaaaaaaaaa"], cx);
        stand.tune_is(tune(125, -2), cx);
        stand.sleep_is(Some(Sleep::InMinutes(90)), cx);
        let ids = [
            "shuffle",
            "repeat",
            "seek",
            "tune",
            "sleep-timer",
            "sound",
            "queue",
        ];
        let places = ids.map(|id| stand.act(cx, |window, _| window.find(id).bounds()));
        let [shuffle, repeat, seek, tune, sleep, sound, queue] = places;
        assert!(seek.size.width >= px(40.0), "{width}: {seek:?}");
        assert!(
            seek.right() < tune.left() && tune.right() < sleep.left(),
            "{width}"
        );
        assert!(
            sleep.right() < queue.left() && repeat.right() < queue.left(),
            "{width}"
        );
        assert!(queue.right() < sound.left() && sound.right() < px(width));
        let heart = stand.act(cx, |window, _| window.find("like-playing").bounds());
        assert!(heart.right() <= shuffle.left(), "{width}");
        cx.update_window(stand.window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn lyrics_keep_up_with_the_speed(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    *stand.lyricist.lyrics.lock().unwrap() = Some(three_lines());
    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.press(&["y"], cx);
    stand.line_after(HALF_A_SECOND, cx);
    let ms = Duration::from_millis;
    for (rate, second, third) in [(0.5, 2000, 6000), (2.0, 500, 1500)] {
        stand.position.send_modify(|position| position.rate = rate);
        stand.play_at(Duration::from_secs(9), cx);
        stand.play_at(ms(1000), cx);
        let mut waited = 0;
        for (at, before, after) in [(second, "one", "two"), (third, "two", "three")] {
            let line = stand.line_after(ms(at - waited - 1), cx);
            assert_eq!(line.as_deref(), Some(before), "{rate} at {at}");
            assert_eq!(stand.line_after(ms(1), cx).as_deref(), Some(after));
            waited = at;
        }
    }
}
