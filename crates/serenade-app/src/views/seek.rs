use std::time::Duration;

use gpui_kit::{App, Context, Entity, Render, Window, prelude::*};
use serenade_player::Command;

use crate::{
    desk::Desk,
    texts,
    ui::{Track, TrackEvent},
};

const SEEK_STEP: f32 = 5.0;

pub struct SeekBar {
    track: Entity<Track>,
}

impl SeekBar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let track = cx.new(|cx| {
            Track::new(
                "seek",
                texts::seek(),
                1.0,
                |part, cx| {
                    let length = length_now(cx);
                    texts::time_of(
                        texts::clock(length.mul_f32(part)).to_string(),
                        texts::clock(length).to_string(),
                    )
                },
                cx,
            )
        });
        let playing = Desk::of(cx).playing.clone();
        let position = playing.read(cx).position.clone();
        cx.observe(&playing, |bar, _, cx| bar.follow(cx)).detach();
        cx.observe(&position, |bar, _, cx| bar.follow(cx)).detach();
        cx.subscribe(&track, |_, _, event, cx| match event {
            TrackEvent::Moving(_) => cx.notify(),
            TrackEvent::Set(part) => {
                let to = length_now(cx).mul_f32(*part);
                Desk::play(cx, Command::Seek(to));
            }
        })
        .detach();
        let mut bar = Self { track };
        bar.follow(cx);
        bar
    }

    pub fn shown(&self, cx: &App) -> Duration {
        length_now(cx).mul_f32(self.track.read(cx).shown())
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let playing = Desk::of(cx).playing.read(cx);
        let at = playing.position.read(cx).at.as_secs_f32();
        let length = length_now(cx).as_secs_f32();
        let has_ad = playing.now().ad.is_some();
        let part = |at: f32| if length > 0.0 { at / length } else { 0.0 };
        let left_out = playing.now().cuts.iter();
        let left_out = left_out
            .map(|cut| part(cut.start.as_secs_f32())..part(cut.end.as_secs_f32()))
            .collect();
        self.track.update(cx, |track, cx| {
            track.leave_out(left_out, cx);
            track.use_steps(length / SEEK_STEP);
            track.switch_off(has_ad, cx);
            track.show(part(at), cx);
        });
        cx.notify();
    }
}

impl Render for SeekBar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.track.clone()
    }
}

pub fn length_now(cx: &App) -> Duration {
    let playing = Desk::of(cx).playing.read(cx);
    let known = playing.now().duration;
    known
        .or_else(|| playing.song()?.duration)
        .unwrap_or_default()
}
