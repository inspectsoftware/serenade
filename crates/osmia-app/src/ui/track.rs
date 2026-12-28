use gpui_kit::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Orientation, Pixels, Render, Role,
    ScrollDelta, ScrollEvent, SharedString, TestSupportExt, Window, canvas, div, prelude::*, px,
    relative,
};

use super::{button::FADED, focus_ring, u};
use crate::theme::Look;

const WHEEL_LINE: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackEvent {
    Moving(f32),
    Set(f32),
}

type Describe = Box<dyn Fn(f32, &App) -> SharedString>;

pub struct Track {
    name: &'static str,
    label: SharedString,
    steps: f32,
    describe: Describe,
    value: f32,
    held: Option<f32>,
    is_off: bool,
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
}

impl EventEmitter<TrackEvent> for Track {}

impl Focusable for Track {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Track {
    pub fn new(
        name: &'static str,
        label: SharedString,
        steps: f32,
        describe: impl Fn(f32, &App) -> SharedString + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            name,
            label,
            steps,
            describe: Box::new(describe),
            value: 0.0,
            held: None,
            is_off: false,
            bounds: Bounds::default(),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
        }
    }

    pub fn show(&mut self, value: f32, cx: &mut Context<Self>) {
        let value = value.clamp(0.0, 1.0);
        if self.value != value {
            self.value = value;
            cx.notify();
        }
    }

    pub fn switch_off(&mut self, is_off: bool, cx: &mut Context<Self>) {
        if self.is_off != is_off {
            self.is_off = is_off;
            self.held = None;
            self.focus = self.focus.clone().tab_stop(!is_off);
            cx.notify();
        }
    }

    pub fn use_steps(&mut self, steps: f32) {
        self.steps = steps.max(1.0);
    }

    pub fn shown(&self) -> f32 {
        self.held.unwrap_or(self.value)
    }

    fn at(&self, x: Pixels) -> f32 {
        let width = self.bounds.size.width.max(px(1.0));
        ((x - self.bounds.left()) / width).clamp(0.0, 1.0)
    }

    fn hold(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let value = self.at(x);
        self.held = Some(value);
        cx.emit(TrackEvent::Moving(value));
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Some(value) = self.held.take() {
            self.set(value, cx);
        }
    }

    fn set(&mut self, value: f32, cx: &mut Context<Self>) {
        self.value = value.clamp(0.0, 1.0);
        cx.emit(TrackEvent::Set(self.value));
        cx.notify();
    }

    pub fn step(&mut self, steps: f32, cx: &mut Context<Self>) {
        let place = (self.value * self.steps).round() + steps;
        self.set(place / self.steps, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_off || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "left" | "down" => self.step(-1.0, cx),
            "right" | "up" => self.step(1.0, cx),
            "home" => self.set(0.0, cx),
            "end" => self.set(1.0, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let lines = match event.delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(pixels) => pixels.y / px(WHEEL_LINE),
        };
        if lines != 0.0 {
            self.step(lines.signum() * lines.abs().max(1.0).round(), cx);
            cx.stop_propagation();
        }
    }
}

impl Render for Track {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(cx);
        let (accent, text) = (look.accent, look.text);
        let value = self.shown();
        let track = cx.entity();
        let (is_held, is_off) = (self.held.is_some(), self.is_off);
        let hold = canvas(
            {
                let track = track.clone();
                move |bounds, _, cx| track.update(cx, |track, _| track.bounds = bounds)
            },
            move |_, (), window, _| {
                if !is_held {
                    return;
                }
                let moving = track.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                    moving.update(cx, |track, cx| track.hold(event.position.x, cx));
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    track.update(cx, |track, cx| track.let_go(cx));
                });
            },
        );
        div()
            .id(self.name)
            .group(self.name)
            .track_focus(&self.focus)
            .role(Role::Slider)
            .aria_label(self.label.clone())
            .aria_orientation(Orientation::Horizontal)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(f64::from(self.steps))
            .aria_numeric_value(f64::from((value * self.steps).round()))
            .aria_value((self.describe)(value, cx))
            .test_support()
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(u(16.0))
            .rounded(u(4.0))
            .focus_visible(focus_ring(cx))
            .when(is_off, |track| track.opacity(FADED))
            .when(!is_off, |track| {
                track.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|track, event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        track.hold(event.position.x, cx);
                    }),
                )
            })
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .w_full()
                    .h(u(4.0))
                    .rounded_full()
                    .bg(text.opacity(0.22))
                    .child(div().h_full().w(relative(value)).rounded_full().bg(accent)),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(value))
                    .ml(u(-6.0))
                    .size(u(12.0))
                    .rounded_full()
                    .bg(accent)
                    .when(!is_held, |thumb| thumb.invisible())
                    .when(!is_held && !is_off, |thumb| {
                        thumb.group_hover(self.name, |thumb| thumb.visible())
                    }),
            )
            .child(hold.absolute().size_full())
    }
}
