use std::time::{Duration, Instant};

use gpui_kit::{App, EntityId, Pixels, Point, ScrollHandle, Window, point, px};

#[derive(Clone)]
struct Glide {
    handle: ScrollHandle,
    from: Point<Pixels>,
    to: Point<Pixels>,
    start: Instant,
    time: Duration,
    view: EntityId,
}

pub fn glide(
    handle: ScrollHandle,
    to: Point<Pixels>,
    time: Duration,
    view: EntityId,
    window: &mut Window,
    cx: &mut App,
) {
    let from = handle.offset();
    if cx.reduce_motion() || from == to {
        handle.set_offset(to);
        cx.notify(view);
        return;
    }
    let glide = Glide {
        handle,
        from,
        to,
        start: Instant::now(),
        time,
        view,
    };
    glide.step(from, window);
    cx.notify(view);
}

impl Glide {
    fn step(self, last: Point<Pixels>, window: &mut Window) {
        window.on_next_frame(move |window, cx| {
            if self.handle.offset() != last {
                return;
            }
            let part = self.start.elapsed().as_secs_f32() / self.time.as_secs_f32();
            let eased = 1.0 - (1.0 - part.min(1.0)).powi(3);
            let between =
                |from: Pixels, to: Pixels| px(f32::from(from) + f32::from(to - from) * eased);
            let at = if part < 1.0 {
                point(
                    between(self.from.x, self.to.x),
                    between(self.from.y, self.to.y),
                )
            } else {
                self.to
            };
            self.handle.set_offset(at);
            cx.notify(self.view);
            if part < 1.0 {
                self.step(at, window);
            }
        });
    }
}
