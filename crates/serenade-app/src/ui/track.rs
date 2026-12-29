use std::ops::Range;

use gpui_kit::{
    AccessibleAction, App, Bounds, Context, EventEmitter, FocusHandle, Focusable, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Orientation, Pixels,
    Point, Render, Role, ScrollDelta, ScrollEvent, SharedString, TestSupportExt, Window,
    accesskit::ActionData, base::A11yDisabledExt, canvas, div, prelude::*, px, relative,
};

use super::{button::FADED, focus_ring, u};
use crate::theme::Look;

const WHEEL_LINE: f32 = 20.0;
const GAP_LINE: f32 = 1.0;
const GAP_LINE_TOP: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackEvent {
    Moving(f32),
    Set(f32),
}

type Describe = Box<dyn Fn(f32, &App) -> SharedString>;

pub struct Track {
    name: SharedString,
    label: SharedString,
    steps: f32,
    describe: Describe,
    lies: Orientation,
    rest: Option<f32>,
    value: f32,
    held: Option<f32>,
    is_off: bool,
    is_muted: bool,
    gaps: Vec<Range<f32>>,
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
        name: impl Into<SharedString>,
        label: SharedString,
        steps: f32,
        describe: impl Fn(f32, &App) -> SharedString + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            name: name.into(),
            label,
            steps,
            describe: Box::new(describe),
            lies: Orientation::Horizontal,
            rest: None,
            value: 0.0,
            held: None,
            is_off: false,
            is_muted: false,
            gaps: Vec::new(),
            bounds: Bounds::default(),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
        }
    }

    pub fn upright(mut self) -> Self {
        self.lies = Orientation::Vertical;
        self
    }

    pub fn resting_at(mut self, rest: f32) -> Self {
        self.rest = Some(rest);
        self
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

    pub fn mute(&mut self, is_muted: bool, cx: &mut Context<Self>) {
        if self.is_muted != is_muted {
            self.is_muted = is_muted;
            cx.notify();
        }
    }

    /// Shows parts that are passed over, in order and apart from each other.
    pub fn leave_out(&mut self, gaps: Vec<Range<f32>>, cx: &mut Context<Self>) {
        if self.gaps != gaps {
            self.gaps = gaps;
            cx.notify();
        }
    }

    pub fn use_steps(&mut self, steps: f32) {
        self.steps = steps.max(1.0);
    }

    pub fn shown(&self) -> f32 {
        self.held.unwrap_or(self.value)
    }

    fn at(&self, place: Point<Pixels>) -> f32 {
        let size = self.bounds.size;
        let part = match self.lies {
            Orientation::Horizontal => (place.x - self.bounds.left()) / size.width.max(px(1.0)),
            Orientation::Vertical => (self.bounds.bottom() - place.y) / size.height.max(px(1.0)),
        };
        let part = part.clamp(0.0, 1.0);
        match self.rest {
            Some(_) => (part * self.steps).round() / self.steps,
            None => part,
        }
    }

    fn hold(&mut self, place: Point<Pixels>, cx: &mut Context<Self>) {
        let value = self.at(place);
        if self.held.replace(value) == Some(value) {
            return;
        }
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

    fn ask_for(&mut self, step: f32, cx: &mut Context<Self>) {
        if !self.is_off {
            self.set(step.round() / self.steps, cx);
        }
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
        let ground = look.groove();
        let colour = if self.is_muted {
            look.muted
        } else {
            look.accent
        };
        let value = self.shown();
        let rest = self.rest.unwrap_or(0.0);
        let (from, to) = (rest.min(value), rest.max(value));
        let is_upright = self.lies == Orientation::Vertical;
        let bar = |part: &Range<f32>, colour| {
            let (start, length) = (relative(part.start), relative(part.end - part.start));
            let bar = div().absolute().rounded_full().bg(colour);
            if is_upright {
                bar.w_full().bottom(start).h(length)
            } else {
                bar.h_full().left(start).w(length)
            }
        };
        let always_has_thumb = self.rest.is_some();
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
                    moving.update(cx, |track, cx| track.hold(event.position, cx));
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    track.update(cx, |track, cx| track.let_go(cx));
                });
            },
        );
        div()
            .id(self.name.clone())
            .group(self.name.clone())
            .role(Role::Slider)
            .aria_label(self.label.clone())
            .aria_orientation(self.lies)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(f64::from(self.steps))
            .aria_numeric_value(f64::from((value * self.steps).round()))
            .aria_value((self.describe)(value, cx))
            .test_support()
            .track_focus(&self.focus)
            .relative()
            .flex()
            .rounded(u(4.0))
            .map(|track| {
                if is_upright {
                    track.justify_center().h_full().w(u(16.0))
                } else {
                    track.items_center().w_full().h(u(16.0))
                }
            })
            .focus_visible(focus_ring(cx))
            .when(is_off, |track| track.opacity(FADED))
            .when(!is_off, |track| {
                track.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|track, event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        match track.rest {
                            Some(rest) if event.click_count == 2 => track.set(rest, cx),
                            _ => track.hold(event.position, cx),
                        }
                    }),
                )
            })
            .on_key_down(cx.listener(Self::key))
            .on_a11y_action(AccessibleAction::SetValue, {
                let track = cx.entity();
                move |value, _, cx| {
                    if let Some(ActionData::NumericValue(value)) = value {
                        track.update(cx, |track, cx| track.ask_for(*value as f32, cx));
                    }
                }
            })
            .child(
                div()
                    .relative()
                    .map(|rail| {
                        if is_upright {
                            rail.h_full().w(u(4.0))
                        } else {
                            rail.w_full().h(u(4.0))
                        }
                    })
                    .children(between(&self.gaps, 0.0..1.0).map(|part| bar(&part, ground)))
                    .children(between(&self.gaps, from..to).map(|part| bar(&part, colour)))
                    .children(self.gaps.iter().enumerate().map(|(number, gap)| {
                        let line = bar(gap, ground).h(u(GAP_LINE)).top(u(GAP_LINE_TOP));
                        line.id(("gap", number)).test_support()
                    })),
            )
            .child(
                div()
                    .absolute()
                    .size(u(12.0))
                    .rounded_full()
                    .bg(colour)
                    .map(|thumb| {
                        if is_upright {
                            thumb.bottom(relative(value)).mb(u(-6.0))
                        } else {
                            thumb.left(relative(value)).ml(u(-6.0))
                        }
                    })
                    .when(!is_held && !always_has_thumb, |thumb| {
                        let thumb = thumb.invisible();
                        if is_off {
                            thumb
                        } else {
                            thumb.group_hover(self.name.clone(), |thumb| thumb.visible())
                        }
                    }),
            )
            .child(hold.absolute().size_full())
            .a11y_disabled(is_off)
    }
}

fn between(gaps: &[Range<f32>], within: Range<f32>) -> impl Iterator<Item = Range<f32>> {
    let starts = [0.0].into_iter().chain(gaps.iter().map(|gap| gap.end));
    let ends = gaps.iter().map(|gap| gap.start).chain([1.0]);
    let parts = starts.zip(ends);
    parts
        .map(move |(start, end)| start.max(within.start)..end.min(within.end))
        .filter(|part| part.start < part.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_is_drawn_around_its_gaps() {
        let gaps = [0.0..0.1, 0.5..0.6];
        let parts = |within| between(&gaps, within).collect::<Vec<_>>();
        assert_eq!(parts(0.0..1.0), [0.1..0.5, 0.6..1.0]);
        assert_eq!(parts(0.0..0.3), [0.1..0.3]);
        assert_eq!(parts(0.0..0.05), []);
        assert_eq!(between(&[], 0.0..0.4).collect::<Vec<_>>(), [0.0..0.4]);
    }
}
