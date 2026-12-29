use std::time::Duration;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, FontWeight, MouseButton, MouseDownEvent, Render,
    Role, ScrollEvent, SharedString, TestSupportExt, Window,
    component::input::{Input, InputEvent, InputState},
    deferred, div,
    prelude::*,
};
use serenade_audio::{DeviceState, PlayState};
use serenade_core::{
    Volume,
    catalogue::{PageLink, Song},
    effects::Speed,
    queue::Repeat,
};
use serenade_player::Command;

use super::{
    heart::heart,
    mini,
    page::names,
    seek::{SeekBar, length_now},
    sound::{pitch_label, sleep_label, sleep_menu, speed_label},
    transport,
};
use crate::{
    arrangement::Side,
    desk::Desk,
    frame::{FOOTER, Frame, MARGIN},
    menus,
    notices::Notice,
    playing::after,
    router::{self, Route},
    texts,
    theme::Look,
    ui::{
        EdgeExt, Icon, IconButton, PressExt, SpokenExt, Track, TrackEvent, cover, focus_ring, icon,
        link_text, prose, text_button, tip, u,
    },
};

const VOLUME_STEPS: f32 = 100.0;
const PLAY_BUTTON: f32 = 38.0;
const COVER: f32 = 60.0;

pub struct Footer {
    seek: Entity<SeekBar>,
    volume: Entity<Track>,
    typing: Option<Entity<InputState>>,
    shows_volume: bool,
}

impl Footer {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let seek = cx.new(SeekBar::new);
        let volume = cx.new(|cx| {
            Track::new(
                "volume",
                texts::volume(),
                VOLUME_STEPS,
                |part, _| percent((part * VOLUME_STEPS).round() as u8),
                cx,
            )
        });
        let playing = Desk::of(cx).playing.clone();
        cx.observe(&playing, |footer, _, cx| {
            footer.follow_volume(cx);
            cx.notify();
        })
        .detach();
        let arrangement = Desk::of(cx).arrangement.clone();
        cx.observe(&arrangement, |_, _, cx| cx.notify()).detach();
        cx.observe(&seek, |_, _, cx| cx.notify()).detach();
        let household = Desk::of(cx).household.clone();
        cx.observe(&household, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&volume, |_, _, event, cx| {
            let (TrackEvent::Moving(part) | TrackEvent::Set(part)) = event;
            let volume = Volume::from((part * VOLUME_STEPS).round() as u8);
            Desk::play(cx, Command::SetVolume(volume));
        })
        .detach();
        let mut footer = Self {
            seek,
            volume,
            typing: None,
            shows_volume: false,
        };
        footer.follow_volume(cx);
        footer
    }

    fn follow_volume(&mut self, cx: &mut Context<Self>) {
        let now = Desk::of(cx).playing.read(cx).now();
        let part = if now.is_muted {
            0.0
        } else {
            f32::from(now.volume.percent()) / VOLUME_STEPS
        };
        self.volume.update(cx, |track, cx| track.show(part, cx));
    }

    fn song(&mut self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let playing = Desk::of(cx).playing.read(cx);
        let backup = playing.why_official().filter(|_| frame.side_panel_covers);
        let backup = backup.map(|why| backup_chip(why, true, cx));
        let is_finding = playing.is_finding();
        let song = playing.song().cloned();
        let look = Look::of(cx);
        let (muted, corners) = (look.muted, look.corners(9.0));
        let Some(song) = song else {
            let text = if is_finding {
                texts::loading()
            } else {
                texts::nothing_playing()
            };
            return div()
                .text_color(muted)
                .child(prose(text))
                .into_any_element();
        };
        let album = song.album.as_ref().and_then(|album| album.page.clone());
        let title: SharedString = song.title.clone().into();
        let title = match album {
            Some(id) => link_text(
                "playing-title",
                title,
                move |_, _, cx| {
                    let link = PageLink {
                        id: id.clone(),
                        params: None,
                    };
                    router::open(Route::from(link), cx);
                },
                cx,
            ),
            None => div().truncate().child(prose(title)).into_any_element(),
        };
        let menu_song = song.clone();
        let (heart, _) = heart("like-playing", &song, cx);
        div()
            .id("playing-song")
            .role(Role::Group)
            .aria_label(texts::now_playing(song.title.clone()))
            .size_full()
            .flex()
            .items_center()
            .gap(u(12.0))
            .on_mouse_down(
                MouseButton::Right,
                move |event: &MouseDownEvent, window, cx| {
                    let told = texts::more_about(menu_song.title.clone());
                    menus::show(told, event.position, window, cx, |menu, window, cx| {
                        menus::for_song(menu, &menu_song, window, cx)
                    });
                },
            )
            .child(self.cover(&song, corners, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(5.0))
                            .children(backup)
                            .child(
                                names("playing-artist", &song.artists)
                                    .min_w_0()
                                    .text_size(u(13.0))
                                    .text_color(muted),
                            ),
                    ),
            )
            .when(frame.has_heart, |song| song.child(heart.size(17.0, 30.0)))
            .into_any_element()
    }

    fn cover(
        &self,
        song: &Song,
        corners: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fills_window = Desk::of(cx).arrangement.read(cx).fills_window();
        let shade = Look::of(cx).base.opacity(0.55);
        let icon_colour = Look::of(cx).text;
        let label = if fills_window {
            texts::back_to_pages()
        } else {
            texts::open_now_playing()
        };
        let picture = if fills_window { Icon::Down } else { Icon::Fill };
        div()
            .id("playing-cover")
            .role(Role::Button)
            .aria_label(label)
            .test_support()
            .tab_index(0)
            .group("playing-cover")
            .relative()
            .flex_none()
            .rounded(u(corners))
            .cursor_pointer()
            .focus_visible(focus_ring(cx))
            .on_press(|_, window, cx| Desk::toggle_now_playing(window, cx))
            .child(cover(song.cover.as_ref(), COVER, corners, window, cx))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(corners))
                    .bg(shade)
                    .opacity(0.0)
                    .group_hover("playing-cover", |shade| shade.opacity(1.0))
                    .child(icon(picture, 20.0).text_color(icon_colour)),
            )
            .into_any_element()
    }

    fn buttons(&self, frame: Frame, cx: &App) -> impl IntoElement + use<> {
        let playing = Desk::of(cx).playing.read(cx);
        let is_shuffled = playing.queue().is_shuffled();
        let repeat = playing.queue().repeat();
        let (repeat_icon, repeat_label) = match repeat {
            Repeat::Off => (Icon::Repeat, texts::repeat_off()),
            Repeat::All => (Icon::Repeat, texts::repeat_all()),
            Repeat::One => (Icon::RepeatOne, texts::repeat_one()),
        };
        div()
            .flex()
            .items_center()
            .justify_center()
            .gap(u(if frame.has_heart { 12.0 } else { 4.0 }))
            .child(
                IconButton::new("shuffle", Icon::Shuffle, texts::shuffle())
                    .on(is_shuffled)
                    .press(move |_, _, cx| Desk::play(cx, Command::Shuffle(!is_shuffled))),
            )
            .children(transport::buttons(PLAY_BUTTON, cx))
            .child(
                IconButton::new("repeat", repeat_icon, repeat_label)
                    .on(repeat != Repeat::Off)
                    .press(move |_, _, cx| Desk::play(cx, Command::Repeat(after(repeat)))),
            )
    }

    fn time(&self, frame: Frame, cx: &App) -> impl IntoElement + use<> {
        let playing = Desk::of(cx).playing.read(cx);
        let ad = playing.now().ad.map(|left| ad_label(left, cx));
        let length = length_now(cx);
        let at = self.seek.read(cx).shown(cx);
        let left = match playing.now().state {
            PlayState::Loading => texts::loading(),
            PlayState::Reconnecting => texts::reconnecting(),
            _ => texts::clock(at),
        };
        let muted = Look::of(cx).muted;
        let end = |text: SharedString| {
            div()
                .min_w(u(38.0))
                .flex_none()
                .text_size(u(12.0))
                .text_color(muted)
                .child(text)
        };
        let backup = playing.why_official().filter(|_| !frame.side_panel_covers);
        let backup = backup.map(|why| backup_chip(why, false, cx));
        div()
            .flex()
            .items_center()
            .gap(u(10.0))
            .child(match ad {
                Some(ad) => ad,
                None => end(left).flex().justify_end().into_any_element(),
            })
            .child(div().flex_1().min_w_0().child(self.seek.clone()))
            .child(end(if length.is_zero() {
                SharedString::default()
            } else {
                texts::clock(length)
            }))
            .children(backup)
            .when(frame.has_sound_button, |time| {
                time.children(tune_chip(frame.side_panel_covers, cx))
                    .children(sleep_chip(frame.side_panel_covers, cx))
            })
    }

    fn device(&self, cx: &App) -> Option<AnyElement> {
        let device = Desk::of(cx).playing.read(cx).now().device.clone()?;
        let text = match device {
            DeviceState::Open(_) => return None,
            DeviceState::NoDevice => texts::no_sound_device(),
            DeviceState::Vanished => texts::sound_device_gone(),
            DeviceState::Busy(_) => texts::sound_device_busy(),
            DeviceState::Failed(_) => texts::sound_device_failed(),
        };
        let accent = Look::of(cx).accent;
        Some(
            div()
                .id("device-trouble")
                .role(Role::Status)
                .aria_label(text.clone())
                .max_w(u(110.0))
                .text_size(u(12.0))
                .text_color(accent)
                .line_clamp(2)
                .child(text)
                .told_at_once(true)
                .into_any_element(),
        )
    }

    fn end(&mut self, frame: Frame, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let arrangement = Desk::of(cx).arrangement.read(cx);
        let (side, fills_window) = (arrangement.side(), arrangement.fills_window());
        let playing = Desk::of(cx).playing.read(cx);
        let (now, song) = (playing.now().clone(), playing.song().cloned());
        let picture = match now.volume.percent() {
            _ if now.is_muted => Icon::Muted,
            0 => Icon::Quiet,
            1..=50 => Icon::Middle,
            _ => Icon::Loud,
        };
        let label = if now.is_muted {
            texts::sound_on()
        } else {
            texts::mute()
        };
        let is_folded = !frame.has_volume_track;
        let button =
            IconButton::new("mute", picture, label).press(cx.listener(move |footer, _, _, cx| {
                if is_folded {
                    footer.shows_volume = !footer.shows_volume;
                    cx.notify();
                } else {
                    Desk::play(cx, Command::Mute(!now.is_muted));
                }
            }));
        let track = self.volume.clone();
        let wheel = move |event: &ScrollEvent, window: &mut Window, cx: &mut App| {
            track.update(cx, |track, cx| track.wheel(event, window, cx));
        };
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(u(4.0))
            .children(self.device(cx))
            .when_some(song.filter(|_| !frame.side_panel_covers), |end, song| {
                end.child(
                    IconButton::new("video", Icon::Video, texts::watch_video())
                        .press(move |_, _, cx| Desk::watch(&song, cx)),
                )
            })
            .child(
                IconButton::new("lyrics-button", Icon::Lyrics, texts::lyrics())
                    .on(side == Some(Side::Lyrics))
                    .press(|_, window, cx| Desk::toggle_side(Side::Lyrics, window, cx)),
            )
            .child(
                IconButton::new("queue", Icon::Queue, texts::queue_title())
                    .on(side == Some(Side::Queue))
                    .press(|_, window, cx| Desk::toggle_side(Side::Queue, window, cx)),
            )
            .when(frame.has_sound_button, |end| {
                end.child(
                    IconButton::new("sound", Icon::Sound, texts::sound())
                        .on(side == Some(Side::Sound))
                        .press(|_, window, cx| Desk::toggle_side(Side::Sound, window, cx)),
                )
            })
            .child(
                div()
                    .id("volume-area")
                    .relative()
                    .flex()
                    .items_center()
                    .gap(u(6.0))
                    .on_scroll(wheel)
                    .child(button)
                    .when(frame.has_volume_track, |area| {
                        area.child(div().w(u(84.0)).child(self.volume.clone()))
                            .child(self.typed_volume(cx))
                    })
                    .when(is_folded && self.shows_volume, |area| {
                        area.child(self.volume_bubble(cx))
                    }),
            )
            .when(frame.has_volume_track, |end| {
                end.child(
                    IconButton::new("fill-window", Icon::Fill, texts::now_playing_title())
                        .size(16.0, 32.0)
                        .on(fills_window)
                        .press(|_, window, cx| Desk::toggle_now_playing(window, cx)),
                )
                .child(
                    IconButton::new("mini-player", Icon::Mini, texts::mini_player())
                        .press(|_, _, cx| mini::open(cx)),
                )
            })
    }

    fn volume_bubble(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = Look::of(cx);
        let (panel, line, corners) = (look.panel, look.line(), look.corners(10.0));
        let muted = Desk::of(cx).playing.read(cx).now().is_muted;
        let label = if muted {
            texts::sound_on()
        } else {
            texts::mute()
        };
        deferred(
            div()
                .id("volume-bubble")
                .occlude()
                .absolute()
                .bottom(u(42.0))
                .right_0()
                .flex()
                .items_center()
                .gap(u(8.0))
                .p(u(10.0))
                .rounded(u(corners))
                .bg(panel)
                .border_1()
                .border_color(line)
                .shadow_lg()
                .on_mouse_down_out(cx.listener(|footer, _, _, cx| {
                    footer.shows_volume = false;
                    cx.notify();
                }))
                .child(
                    IconButton::new("bubble-mute", Icon::Muted, label)
                        .on(muted)
                        .press(move |_, _, cx| Desk::play(cx, Command::Mute(!muted))),
                )
                .child(div().w(u(120.0)).child(self.volume.clone()))
                .child(self.typed_volume(cx)),
        )
        .with_priority(1)
    }

    fn typed_volume(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = Look::of(cx).muted;
        let place = div()
            .w(u(44.0))
            .flex_none()
            .flex()
            .justify_end()
            .text_size(u(12.0))
            .text_color(muted);
        if let Some(input) = &self.typing {
            let input = Input::new(input)
                .appearance(false)
                .aria_label(texts::volume());
            return place.child(input).into_any_element();
        }
        let volume = Desk::of(cx).playing.read(cx).now().volume;
        let shown = percent(volume.percent());
        place
            .child(text_button(
                texts::type_volume(shown.to_string()),
                "type-volume",
                shown,
                cx.listener(move |footer, _, window, cx| footer.type_volume(volume, window, cx)),
                cx,
            ))
            .into_any_element()
    }

    fn type_volume(&mut self, volume: Volume, window: &mut Window, cx: &mut Context<Self>) {
        let input =
            cx.new(|cx| InputState::new(window, cx).default_value(volume.percent().to_string()));
        cx.subscribe_in(&input, window, |footer, input, event, window, cx| {
            let is_done = matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur);
            if !is_done || footer.typing.is_none() {
                return;
            }
            if let Some(volume) = Volume::typed(&input.read(cx).value()) {
                Desk::play(cx, Command::SetVolume(volume));
            }
            footer.typing = None;
            if matches!(event, InputEvent::PressEnter { .. }) {
                Desk::rest_focus(window, cx);
            }
            cx.notify();
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.typing = Some(input);
        cx.notify();
    }
}

impl Render for Footer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = Frame::of(window, cx);
        let song = self.song(frame, window, cx);
        let end = self.end(frame, cx);
        let look = Look::of(cx);
        let left = match (frame.side_panel_covers, frame.has_wide_sidebar) {
            (false, _) => 276.0,
            (true, true) => 210.0,
            (true, false) if frame.has_heart => 180.0,
            (true, false) => 146.0,
        };
        let right = if !frame.has_sound_button {
            112.0
        } else if !frame.has_volume_track {
            148.0
        } else if frame.side_panel_covers {
            352.0
        } else {
            388.0
        };
        div()
            .id("footer")
            .role(Role::ContentInfo)
            .aria_label(texts::player())
            .test_support()
            .mx(u(MARGIN))
            .mb(u(MARGIN))
            .h(u(FOOTER - MARGIN))
            .pl(u(10.0))
            .pr(u(16.0))
            .flex()
            .items_center()
            .gap(u(if frame.has_heart { 16.0 } else { 6.0 }))
            .rounded(u(look.corners(14.0)))
            .bg(look.panel)
            .edged(look)
            .child(div().w(u(left)).flex_none().child(song))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(u(3.0))
                    .child(self.buttons(frame, cx))
                    .child(self.time(frame, cx)),
            )
            .child(div().w(u(right)).flex_none().child(end))
    }
}

pub fn ad_label(left: Duration, cx: &App) -> AnyElement {
    div()
        .id("ad")
        .role(Role::Status)
        .aria_label(texts::ad_plays())
        .test_support()
        .flex_none()
        .text_size(u(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(Look::of(cx).accent)
        .child(texts::ad_left(left.as_secs()))
        .into_any_element()
}

fn backup_chip(why: SharedString, is_short: bool, cx: &App) -> AnyElement {
    let about = texts::backup_player_why(why.to_string());
    let news = about.clone();
    let chip = Chip {
        id: "backup-player",
        icon: Icon::Info,
        text: texts::backup_player(),
        about,
        is_short,
    };
    chip.show(move |_, _, cx| Notice::news(news.clone()).show(cx), cx)
}

fn sleep_chip(is_short: bool, cx: &App) -> Option<AnyElement> {
    let sleep = Desk::of(cx).playing.read(cx).now().sleep?;
    let text = sleep_label(sleep);
    let chip = Chip {
        id: "sleep-timer",
        icon: Icon::Sleep,
        about: texts::sleep_timer_is(text.to_string()),
        text,
        is_short,
    };
    Some(chip.show(sleep_menu, cx))
}

fn tune_chip(is_short: bool, cx: &App) -> Option<AnyElement> {
    let playing = Desk::of(cx).playing.read(cx);
    let tune = playing.now().tune;
    if tune.is_normal() || playing.why_official().is_some() {
        return None;
    }
    let (speed, pitch) = (speed_label(tune.speed), pitch_label(tune.pitch));
    let chip = Chip {
        id: "tune",
        icon: Icon::Sound,
        text: if tune.speed == Speed::NORMAL {
            pitch.clone()
        } else {
            speed.clone()
        },
        about: texts::speed_and_pitch_are(pitch.to_string(), speed.to_string()),
        is_short,
    };
    let open = |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        Desk::arrange(cx, |arrangement| arrangement.open(Side::Sound));
        window.refresh();
    };
    Some(chip.show(open, cx))
}

struct Chip {
    id: &'static str,
    icon: Icon,
    text: SharedString,
    about: SharedString,
    is_short: bool,
}

impl Chip {
    fn show(
        self,
        act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let Self {
            id,
            icon: picture,
            text: label,
            about,
            is_short,
        } = self;
        let look = Look::of(cx);
        let (raised, muted, text) = (look.raised, look.muted, look.text);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_description(about.clone())
            .test_support()
            .tab_index(0)
            .flex_none()
            .h(u(22.0))
            .px(u(if is_short { 4.5 } else { 8.0 }))
            .flex()
            .items_center()
            .gap(u(5.0))
            .rounded_full()
            .bg(raised)
            .edged(look)
            .text_size(u(11.5))
            .text_color(muted)
            .cursor_pointer()
            .hover(move |chip| chip.text_color(text))
            .focus_visible(focus_ring(cx))
            .tooltip(tip(about))
            .on_press(act)
            .child(icon(picture, 13.0).text_color(muted))
            .when(!is_short, |chip| chip.whitespace_nowrap().child(label))
            .into_any_element()
    }
}

fn percent(value: u8) -> SharedString {
    format!("{value} %").into()
}
