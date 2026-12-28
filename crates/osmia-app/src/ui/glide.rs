use std::time::{Duration, Instant};

use gpui_kit::{App, Pixels, ScrollHandle, Window, point, px};

const GLIDE: Duration = Duration::from_millis(200);

pub fn glide(handle: ScrollHandle, to: Pixels, window: &mut Window, cx: &mut App) {
    let from = handle.offset().x;
    if cx.reduce_motion() {
        handle.set_offset(point(to, handle.offset().y));
        window.refresh();
        return;
    }
    step(handle, from, to, Instant::now(), window);
}

fn step(handle: ScrollHandle, from: Pixels, to: Pixels, start: Instant, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        let part = (start.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.0);
        let eased = 1.0 - (1.0 - part).powi(3);
        let left = px(f32::from(from) + f32::from(to - from) * eased);
        handle.set_offset(point(left, handle.offset().y));
        window.refresh();
        if part < 1.0 {
            step(handle, from, to, start, window);
        }
    });
    window.refresh();
}
