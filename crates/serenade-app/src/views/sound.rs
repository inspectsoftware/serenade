use std::time::Duration;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, FontWeight, Render, Role, SharedString,
    TestSupportExt, Window,
    component::{
        Disableable,
        input::{Input, InputEvent, InputState},
        menu::PopupMenu,
        switch::Switch,
    },
    div,
    prelude::*,
    px, relative,
};
use serenade_core::effects::{BANDS, Curve, Decibels, Equalizer, Pitch, Preset, Speed, Tune};
use serenade_player::{Command, Sleep, SleepRule};

use super::side_panel::bare_head;
use crate::{
    arrangement::Side,
    desk::Desk,
    keys::CloseTop,
    menus, texts,
    theme::Look,
    ui::{
        Button, EdgeExt, FADED, Icon, IconButton, Space, TextSize, Track, TrackEvent, heading,
        icon, scrolling, text_button, u,
    },
};

const SPEED_STEP: u16 = 5;
const DECIBEL_STEPS_IN_ONE: f32 = 2.0;
const SHORT_TEXTS: f32 = 46.0;
const SHORTEST_SLIDER: f32 = 100.0;
const LONGEST_SLIDER: f32 = 160.0;
const LONGEST_MENU: f32 = 420.0;
const LONGEST_NAME: usize = 40;
const MINUTE: Duration = Duration::from_mins(1);
pub const MINUTES_TO_SLEEP: [u64; 6] = [10, 15, 30, 45, 60, 90];
const MINUTES_MORE: u64 = 5;

pub struct SoundPanel {
    speed: Entity<Track>,
    pitch: Entity<Track>,
    preamp: Entity<Track>,
    bands: [Entity<Track>; BANDS.len()],
    naming: Option<Entity<InputState>>,
}

impl SoundPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let speed = cx.new(|cx| {
            let describe = |part, _: &App| speed_label(speed_at(part));
            Track::new("speed", texts::speed(), speed_steps(), describe, cx)
                .resting_at(part_of_speed(Speed::NORMAL))
        });
        let pitch = cx.new(|cx| {
            let describe = |part, _: &App| pitch_label(pitch_at(part));
            Track::new("pitch", texts::pitch(), pitch_steps(), describe, cx).resting_at(0.5)
        });
        let preamp = cx.new(|cx| decibel_track("preamp", texts::preamp(), cx).resting_at(0.5));
        let bands = BANDS.map(|frequency| {
            cx.new(|cx| {
                let name = format!("band-{frequency}");
                decibel_track(name, texts::band(frequency), cx)
                    .resting_at(0.5)
                    .upright()
            })
        });
        when_moved(&speed, cx, |part, cx| {
            change_tune(cx, |tune| tune.speed = speed_at(part));
        });
        when_moved(&pitch, cx, |part, cx| {
            change_tune(cx, |tune| tune.pitch = pitch_at(part));
        });
        when_moved(&preamp, cx, |part, cx| {
            change_curve(cx, |curve| curve.preamp = decibels_at(part));
        });
        for (band, track) in bands.iter().enumerate() {
            when_moved(track, cx, move |part, cx| {
                change_curve(cx, |curve| curve.bands[band] = decibels_at(part));
            });
        }
        let (playing, preferences) = (
            Desk::of(cx).playing.clone(),
            Desk::of(cx).preferences.clone(),
        );
        cx.observe(&playing, |panel, _, cx| panel.follow(cx))
            .detach();
        cx.observe(&preferences, |panel, _, cx| panel.follow(cx))
            .detach();
        let mut panel = Self {
            speed,
            pitch,
            preamp,
            bands,
            naming: None,
        };
        panel.follow(cx);
        panel
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let playing = Desk::of(cx).playing.read(cx);
        let (tune, is_off) = (playing.now().tune, playing.why_official().is_some());
        let settings = Desk::of(cx).preferences.read(cx).settings();
        let (curve, is_on) = (settings.equalizer.curve, settings.equalizer.is_on);
        let mut show = |track: &Entity<Track>, part, is_muted| {
            track.update(cx, |track, cx| {
                track.show(part, cx);
                track.switch_off(is_off, cx);
                track.mute(is_muted, cx);
            });
        };
        show(&self.speed, part_of_speed(tune.speed), false);
        show(&self.pitch, part_of_pitch(tune.pitch), false);
        show(&self.preamp, part_of_decibels(curve.preamp), !is_on);
        for (track, value) in self.bands.iter().zip(curve.bands) {
            show(track, part_of_decibels(value), !is_on);
        }
        cx.notify();
    }

    fn tune(&self, tune: Tune, cx: &App) -> impl IntoElement + use<> {
        section()
            .flex_none()
            .child(slider_row(
                texts::speed(),
                speed_label(tune.speed),
                &self.speed,
                cx,
            ))
            .child(slider_row(
                texts::pitch(),
                pitch_label(tune.pitch),
                &self.pitch,
                cx,
            ))
    }

    fn equalizer(
        &mut self,
        equalizer: &Equalizer,
        why_off: Option<&SharedString>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_off = why_off.is_some();
        let switch = Switch::new("equalizer")
            .checked(equalizer.is_on)
            .disabled(is_off)
            .accessibility_label(texts::equalizer())
            .on_click(|is_on, _, cx| {
                let is_on = *is_on;
                Desk::change_settings(cx, |settings| settings.equalizer.is_on = is_on);
            });
        let presets = match &self.naming {
            Some(name) => self.name_field(name, cx),
            None => Self::presets(equalizer, why_off, cx),
        };
        section()
            .flex_1()
            .child(section_head(texts::equalizer()).child(switch))
            .child(presets)
            .child(self.columns(&equalizer.curve, is_off, cx))
            .child(slider_row(
                texts::preamp(),
                decibel_label(equalizer.curve.preamp),
                &self.preamp,
                cx,
            ))
    }

    fn presets(
        equalizer: &Equalizer,
        why_off: Option<&SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let built_in = Preset::of(&equalizer.curve);
        let own = equalizer.own_preset().map(|own| own.name.clone());
        let label = match (built_in, &own) {
            (Some(preset), _) => preset_label(preset),
            (None, Some(name)) => name.clone().into(),
            (None, None) => texts::preset_custom(),
        };
        let choose = Button::new("preset", label.clone())
            .told_as(texts::equalizer_preset_is(label.to_string()))
            .icon(Icon::Down)
            .off_because(why_off.cloned())
            .press(|event: &ClickEvent, window, cx| {
                let told = texts::equalizer_presets();
                menus::show(told, event.position(), window, cx, |menu, _, cx| {
                    with_presets(menu, cx)
                });
            });
        let beside = match (built_in, own) {
            (Some(_), _) => None,
            (None, Some(name)) => {
                let label = texts::forget_preset(name.clone());
                let forget = IconButton::new("forget-preset", Icon::Clear, label);
                Some(forget.press(move |_, _, cx| {
                    Desk::change_settings(cx, |settings| settings.equalizer.forget(&name));
                }))
            }
            (None, None) => {
                let keep = IconButton::new("keep-preset", Icon::Save, texts::keep_preset());
                Some(keep.press(cx.listener(|panel, _, window, cx| panel.ask_name(window, cx))))
            }
        };
        div()
            .h(u(36.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(Space::Near)
            .child(div().min_w_0().child(choose))
            .children(beside.filter(|_| why_off.is_none()))
            .into_any_element()
    }

    fn name_field(&self, name: &Entity<InputState>, cx: &mut Context<Self>) -> AnyElement {
        let look = Look::of(cx);
        let (raised, corners) = (look.raised, look.corners(8.0));
        div()
            .h(u(36.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(Space::Tight)
            .on_action(cx.listener(|panel, _: &CloseTop, window, cx| {
                panel.leave_naming(window, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(Space::Tight)
                    .flex()
                    .items_center()
                    .rounded(u(corners))
                    .bg(raised.opacity(0.7))
                    .edged(look)
                    .child(
                        Input::new(name)
                            .appearance(false)
                            .aria_label(texts::preset_name()),
                    ),
            )
            .child(
                IconButton::new("save-preset", Icon::Check, texts::save_changes())
                    .press(cx.listener(|panel, _, window, cx| panel.keep(window, cx))),
            )
            .child(
                IconButton::new("cancel-preset", Icon::Close, texts::cancel())
                    .press(cx.listener(|panel, _, window, cx| panel.leave_naming(window, cx))),
            )
            .into_any_element()
    }

    fn ask_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(texts::preset_name())
                .validate(|name, _| name.chars().count() <= LONGEST_NAME)
        });
        cx.subscribe_in(&name, window, |panel, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                panel.keep(window, cx);
            }
        })
        .detach();
        name.update(cx, |name, cx| name.focus(window, cx));
        self.naming = Some(name);
        cx.notify();
    }

    fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = &self.naming else {
            return;
        };
        let name = name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        Desk::change_settings(cx, |settings| settings.equalizer.keep_as(&name));
        self.leave_naming(window, cx);
    }

    fn leave_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = None;
        Desk::rest_focus(window, cx);
        cx.notify();
    }

    fn columns(&self, curve: &Curve, is_off: bool, cx: &App) -> impl IntoElement + use<> {
        let look = Look::of(cx);
        let (muted, line) = (look.muted, look.line());
        let columns = self.bands.iter().zip(BANDS).zip(curve.bands);
        let columns = columns.map(|((track, frequency), value)| {
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(Space::Near)
                .child(short_text(short_decibels(value)))
                .child(div().flex_1().min_h_0().child(track.clone()))
                .child(short_text(short_frequency(frequency)))
        });
        let middle = div()
            .absolute()
            .left_0()
            .right_0()
            .top(relative(0.5))
            .h(px(1.0))
            .bg(line);
        div()
            .relative()
            .flex_1()
            .min_h(u(SHORTEST_SLIDER + SHORT_TEXTS))
            .max_h(u(LONGEST_SLIDER + SHORT_TEXTS))
            .text_color(muted)
            .when(is_off, |columns| columns.opacity(FADED))
            .child(middle)
            .child(div().absolute().size_full().flex().children(columns))
    }
}

impl Render for SoundPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let playing = Desk::of(cx).playing.read(cx);
        let (tune, sleep) = (playing.now().tune, playing.now().sleep);
        let why_off = playing.why_official().map(|_| texts::sound_rests());
        let equalizer = Desk::of(cx).preferences.read(cx).settings();
        let equalizer = equalizer.equalizer.clone();
        let look = Look::of(cx);
        let (muted, line) = (look.muted, look.line());
        let reason = why_off.clone().map(|reason| {
            div()
                .id("sound-rests")
                .role(Role::Status)
                .aria_label(reason.clone())
                .test_support()
                .flex()
                .gap(Space::Near)
                .text_size(TextSize::Note)
                .text_color(muted)
                .child(icon(Icon::Info, 16.0).text_color(muted))
                .child(div().flex_1().min_w_0().child(reason))
        });
        let back = (!tune.is_normal() && why_off.is_none()).then(|| {
            div().text_size(TextSize::Note).child(text_button(
                texts::normal_tune(),
                "normal-tune",
                texts::normal_tune(),
                |_, _, cx| Desk::play(cx, Command::SetTune(Tune::default())),
                cx,
            ))
        });
        let parting = || div().flex_none().h(px(1.0)).bg(line);
        div()
            .id("sound-panel")
            .role(Role::Complementary)
            .aria_label(texts::sound())
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .child(bare_head(texts::sound(), back, Side::Sound))
            .child(
                scrolling(div().id("sound-controls"), "sound-scroll", window, cx)
                    .flex_1()
                    .min_h_0()
                    .pt(Space::Close)
                    .pb(Space::Part)
                    .pl(Space::Block)
                    .pr(Space::Block)
                    .flex()
                    .flex_col()
                    .gap(Space::Part)
                    .child(sleep_row(sleep))
                    .child(parting())
                    .children(reason)
                    .child(self.tune(tune, cx))
                    .child(parting())
                    .child(self.equalizer(&equalizer, why_off.as_ref(), cx)),
            )
    }
}

pub fn sleep_menu(event: &ClickEvent, window: &mut Window, cx: &mut App) {
    let running = Desk::of(cx).playing.read(cx).now().sleep;
    let told = texts::sleep_timer();
    menus::show(told, event.position(), window, cx, |menu, _, _| {
        let set = |rule: Option<SleepRule>| {
            move |_: &mut Window, cx: &mut App| Desk::play(cx, Command::SetSleepTimer(rule))
        };
        let after = |minutes: u64| {
            let rule = SleepRule::After(MINUTE * minutes as u32);
            menus::choice(texts::sleep_after(minutes), false, set(Some(rule)))
        };
        let mut menu = menu.item(menus::choice(
            texts::sleep_off(),
            running.is_none(),
            set(None),
        ));
        if let Some(Sleep::InMinutes(left)) = running {
            let rule = SleepRule::After(MINUTE * (left + MINUTES_MORE) as u32);
            let more = texts::sleep_longer(MINUTES_MORE);
            menu = menu.item(menus::choice(more, false, set(Some(rule))));
        }
        let menu = MINUTES_TO_SLEEP
            .into_iter()
            .fold(menu.separator(), |menu, minutes| menu.item(after(minutes)));
        menu.separator()
            .item(menus::choice(
                texts::sleep_after_song(),
                running == Some(Sleep::AfterSong),
                set(Some(SleepRule::EndOfSong)),
            ))
            .item(menus::choice(
                texts::sleep_after_queue(),
                running == Some(Sleep::AfterQueue),
                set(Some(SleepRule::EndOfQueue)),
            ))
    });
}

pub fn sleep_label(sleep: Sleep) -> SharedString {
    match sleep {
        Sleep::InMinutes(minutes) => texts::sleep_in(minutes),
        Sleep::AfterSong => texts::sleep_after_song(),
        Sleep::AfterQueue => texts::sleep_after_queue(),
    }
}

pub fn speed_label(speed: Speed) -> SharedString {
    format!("{}×", speed.factor()).into()
}

pub fn pitch_label(pitch: Pitch) -> SharedString {
    let semitones = pitch.semitones();
    let written = signed(f32::from(semitones));
    texts::semitones(semitones.unsigned_abs(), written)
}

fn sleep_row(sleep: Option<Sleep>) -> impl IntoElement {
    let label = sleep.map_or_else(texts::sleep_off, sleep_label);
    section_head(texts::sleep_timer()).h(u(36.0)).child(
        div().min_w_0().child(
            Button::new("sleep", label.clone())
                .told_as(texts::sleep_timer_is(label.to_string()))
                .icon(Icon::Down)
                .press(sleep_menu),
        ),
    )
}

fn with_presets(menu: PopupMenu, cx: &App) -> PopupMenu {
    let equalizer = &Desk::of(cx).preferences.read(cx).settings().equalizer;
    let entry = |label: SharedString, curve: Curve| {
        menus::choice(label, equalizer.curve == curve, move |_, cx| {
            change_curve(cx, |now| *now = curve);
        })
    };
    let menu = menu.scrollable(true).max_h(px(LONGEST_MENU));
    let menu = Preset::ALL.into_iter().fold(menu, |menu, preset| {
        menu.item(entry(preset_label(preset), preset.curve()))
    });
    if equalizer.own.is_empty() {
        return menu;
    }
    let own = equalizer.own.iter();
    own.fold(menu.separator(), |menu, own| {
        menu.item(entry(own.name.clone().into(), own.curve))
    })
}

fn section() -> gpui_kit::Div {
    div().flex().flex_col().gap(Space::Near)
}

fn section_head(title: SharedString) -> gpui_kit::Div {
    div()
        .min_h(u(24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(Space::Part)
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(heading(title)),
        )
}

fn slider_row(
    label: SharedString,
    value: SharedString,
    track: &Entity<Track>,
    cx: &App,
) -> impl IntoElement + use<> {
    let muted = Look::of(cx).muted;
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(Space::Tight)
        .child(
            div()
                .flex()
                .justify_between()
                .gap(Space::Part)
                .text_size(TextSize::Note)
                .child(div().min_w_0().truncate().text_color(muted).child(label))
                .child(div().flex_none().child(value)),
        )
        .child(track.clone())
}

fn short_text(text: SharedString) -> impl IntoElement {
    div()
        .text_size(TextSize::Tiny)
        .whitespace_nowrap()
        .child(text)
}

fn when_moved(
    track: &Entity<Track>,
    cx: &mut Context<SoundPanel>,
    act: impl Fn(f32, &mut App) + 'static,
) {
    cx.subscribe(track, move |_, _, event, cx| {
        let (TrackEvent::Moving(part) | TrackEvent::Set(part)) = event;
        act(*part, cx);
    })
    .detach();
}

fn change_tune(cx: &mut App, change: impl FnOnce(&mut Tune)) {
    let before = Desk::of(cx).playing.read(cx).now().tune;
    let mut tune = before;
    change(&mut tune);
    if tune != before {
        Desk::play(cx, Command::SetTune(tune));
    }
}

fn change_curve(cx: &mut App, change: impl FnOnce(&mut Curve)) {
    Desk::change_settings(cx, |settings| {
        settings.equalizer.is_on = true;
        change(&mut settings.equalizer.curve);
    });
}

fn decibel_track(
    name: impl Into<SharedString>,
    label: SharedString,
    cx: &mut Context<Track>,
) -> Track {
    let steps = (Decibels::MOST.get() - Decibels::LEAST.get()) * DECIBEL_STEPS_IN_ONE;
    let describe = |part, _: &App| decibel_label(decibels_at(part));
    Track::new(name, label, steps, describe, cx)
}

fn speed_steps() -> f32 {
    f32::from((Speed::FASTEST.percent() - Speed::SLOWEST.percent()) / SPEED_STEP)
}

fn speed_at(part: f32) -> Speed {
    let steps = (part * speed_steps()).round() as u16;
    Speed::from_percent(Speed::SLOWEST.percent() + steps * SPEED_STEP)
}

fn part_of_speed(speed: Speed) -> f32 {
    let above = speed.percent() - Speed::SLOWEST.percent();
    f32::from(above) / f32::from(SPEED_STEP) / speed_steps()
}

fn pitch_steps() -> f32 {
    f32::from(Pitch::HIGHEST.semitones() - Pitch::LOWEST.semitones())
}

fn pitch_at(part: f32) -> Pitch {
    let steps = (part * pitch_steps()).round() as i8;
    Pitch::from_semitones(Pitch::LOWEST.semitones() + steps)
}

fn part_of_pitch(pitch: Pitch) -> f32 {
    f32::from(pitch.semitones() - Pitch::LOWEST.semitones()) / pitch_steps()
}

fn decibels_at(part: f32) -> Decibels {
    let (least, most) = (Decibels::LEAST.get(), Decibels::MOST.get());
    let steps = (part * (most - least) * DECIBEL_STEPS_IN_ONE).round();
    Decibels::from(least + steps / DECIBEL_STEPS_IN_ONE)
}

fn part_of_decibels(value: Decibels) -> f32 {
    let (least, most) = (Decibels::LEAST.get(), Decibels::MOST.get());
    (value.get() - least) / (most - least)
}

fn decibel_label(value: Decibels) -> SharedString {
    texts::decibels(signed(value.get()))
}

fn short_decibels(value: Decibels) -> SharedString {
    signed(value.get()).into()
}

fn short_frequency(frequency: u16) -> SharedString {
    if frequency >= 1_000 {
        format!("{}k", frequency / 1_000).into()
    } else {
        frequency.to_string().into()
    }
}

fn signed(value: f32) -> String {
    let sign = match value {
        above if above > 0.0 => "+",
        below if below < 0.0 => "−",
        _ => "",
    };
    format!("{sign}{}", value.abs())
}

fn preset_label(preset: Preset) -> SharedString {
    match preset {
        Preset::Flat => texts::preset_flat(),
        Preset::MoreBass => texts::preset_more_bass(),
        Preset::LessBass => texts::preset_less_bass(),
        Preset::MoreTreble => texts::preset_more_treble(),
        Preset::LessTreble => texts::preset_less_treble(),
        Preset::Voices => texts::preset_voices(),
        Preset::Acoustic => texts::preset_acoustic(),
        Preset::Classical => texts::preset_classical(),
        Preset::Electronic => texts::preset_electronic(),
        Preset::HipHop => texts::preset_hip_hop(),
        Preset::Jazz => texts::preset_jazz(),
        Preset::Pop => texts::preset_pop(),
        Preset::Rock => texts::preset_rock(),
        Preset::SmallSpeakers => texts::preset_small_speakers(),
        Preset::LateNight => texts::preset_late_night(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_on_a_slider_means_what_it_shows() {
        for percent in (50..=200).step_by(5) {
            let speed = Speed::from_percent(percent);
            assert_eq!(speed_at(part_of_speed(speed)), speed);
        }
        for semitones in -12..=12 {
            let pitch = Pitch::from_semitones(semitones);
            assert_eq!(pitch_at(part_of_pitch(pitch)), pitch);
        }
        for halves in -24_i8..=24 {
            let value = Decibels::from(f32::from(halves) / 2.0);
            assert_eq!(decibels_at(part_of_decibels(value)), value);
        }
    }

    #[test]
    fn values_are_written_with_their_sign() {
        assert_eq!(speed_label(Speed::from_percent(125)), "1.25×");
        assert_eq!(speed_label(Speed::NORMAL), "1×");
        assert_eq!(pitch_label(Pitch::from_semitones(-1)), "−1 semitone");
        assert_eq!(pitch_label(Pitch::from_semitones(3)), "+3 semitones");
        assert_eq!(decibel_label(Decibels::from(-2.5)), "−2.5 dB");
        assert_eq!(short_decibels(Decibels::default()), "0");
        assert_eq!([62, 16_000].map(short_frequency), ["62", "16k"]);
    }
}
