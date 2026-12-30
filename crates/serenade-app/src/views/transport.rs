use gpui_kit::{App, Div, InteractiveElement, Stateful};
use serenade_core::account::Opinion;
use serenade_player::Command;

use crate::{
    desk::Desk,
    household,
    keys::{
        Louder, Mute, NextSong, PreviousSong, Quieter, SeekBack, SeekForward, ToggleLike,
        TogglePlay,
    },
    texts,
    ui::{Icon, IconButton},
};
use std::time::Duration;

const JUMP: Duration = Duration::from_secs(5);
const VOLUME_STEP: i32 = 5;

pub fn buttons(play_button: f32, cx: &App) -> [IconButton; 3] {
    let playing = Desk::of(cx).playing.read(cx);
    let nothing = playing.queue().is_empty().then(texts::nothing_playing);
    let nothing_to_toggle = playing.song().is_none().then(texts::nothing_playing);
    let (play_icon, play_label) = if playing.is_playing() {
        (Icon::Pause, texts::pause())
    } else {
        (Icon::Play, texts::play())
    };
    [
        IconButton::new("previous", Icon::Previous, texts::previous())
            .off_because(nothing.clone())
            .press(|_, _, cx| Desk::play(cx, Command::Previous)),
        IconButton::new("toggle-play", play_icon, play_label)
            .size(play_button * 0.47, play_button)
            .main()
            .off_because(nothing_to_toggle)
            .press(|_, _, cx| Desk::play(cx, Command::Toggle)),
        IconButton::new("next", Icon::Next, texts::next())
            .off_because(nothing)
            .press(|_, _, cx| Desk::play(cx, Command::Next)),
    ]
}

pub fn with_keys(window_root: Stateful<Div>) -> Stateful<Div> {
    window_root
        .on_action(|_: &NextSong, _, cx| Desk::play(cx, Command::Next))
        .on_action(|_: &PreviousSong, _, cx| Desk::play(cx, Command::Previous))
        .on_action(|_: &SeekBack, _, cx| seek(false, cx))
        .on_action(|_: &SeekForward, _, cx| seek(true, cx))
        .on_action(|_: &Louder, _, cx| louder(cx))
        .on_action(|_: &Quieter, _, cx| quieter(cx))
        .on_action(|_: &Mute, _, cx| {
            let is_muted = Desk::of(cx).playing.read(cx).now().is_muted;
            Desk::play(cx, Command::Mute(!is_muted));
        })
        .on_action(|_: &ToggleLike, _, cx| toggle_like(cx))
}

pub fn with_play_key(window_root: Stateful<Div>) -> Stateful<Div> {
    window_root.on_action(|_: &TogglePlay, _, cx| Desk::play(cx, Command::Toggle))
}

fn seek(forward: bool, cx: &mut App) {
    let playing = Desk::of(cx).playing.read(cx);
    let now = playing.position.read(cx).at;
    let to = if forward {
        now + JUMP
    } else {
        now.saturating_sub(JUMP)
    };
    Desk::play(cx, Command::Seek(to));
}

pub fn louder(cx: &mut App) {
    step_volume(VOLUME_STEP, cx);
}

pub fn quieter(cx: &mut App) {
    step_volume(-VOLUME_STEP, cx);
}

pub fn toggle_like(cx: &mut App) {
    if let Some(song) = Desk::of(cx).playing.read(cx).song().cloned() {
        household::with(cx, |household, cx| household.toggle_like(&song, cx));
    }
}

pub fn set_like(is_liked: bool, cx: &mut App) {
    let Some(song) = Desk::of(cx).playing.read(cx).song().cloned() else {
        return;
    };
    let was_liked = household::of(cx).opinion(&song.id) == Opinion::Liked;
    if was_liked != is_liked {
        toggle_like(cx);
    }
}

fn step_volume(step: i32, cx: &mut App) {
    let volume = Desk::of(cx).playing.read(cx).now().volume;
    Desk::play(cx, Command::SetVolume(volume.step(step)));
}
