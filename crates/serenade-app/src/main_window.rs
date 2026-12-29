use gpui_kit::{App, Window};
use serenade_core::settings::WhenClosed;
use serenade_win::WindowId;

use crate::{
    arrangement::{Mini, Presence},
    desk::Desk,
    theme::Look,
    views::mini,
    window_memory::WindowMemory,
};

pub fn show(cx: &mut App) {
    let arrangement = Desk::of(cx).arrangement.read(cx);
    if matches!(arrangement.mini, Mini::Open(_)) {
        return mini::leave(cx);
    }
    let was = arrangement.presence;
    let Some(main) = arrangement.main else {
        return;
    };
    Desk::arrange(cx, |arrangement| arrangement.presence = Presence::Shown);
    let _ = main.update(cx, |_, window, _| {
        if was == Presence::Hidden
            && let Some(window) = WindowId::of(window)
        {
            window.show();
        }
        window.activate_window();
        window.refresh();
    });
}

pub fn hide(window: &Window, cx: &mut App) {
    if Desk::of(cx).arrangement.read(cx).presence != Presence::Shown {
        return;
    }
    remember(window, cx);
    if let Some(window) = WindowId::of(window) {
        window.hide();
    }
    Desk::arrange(cx, |arrangement| arrangement.presence = Presence::Hidden);
}

pub fn may_close(window: &Window, cx: &mut App) -> bool {
    let desk = Desk::of(cx);
    let settings = desk.preferences.read(cx).settings();
    let can_stay = settings.is_set_up && desk.arrangement.read(cx).has_tray;
    match settings.when_closed.filter(|_| can_stay) {
        None if can_stay => {
            Desk::arrange(cx, |arrangement| arrangement.asks_about_closing = true);
            false
        }
        Some(WhenClosed::Tray) => {
            hide(window, cx);
            false
        }
        None | Some(WhenClosed::Quit) => {
            remember(window, cx);
            true
        }
    }
}

pub fn remember(window: &Window, cx: &App) {
    let desk = Desk::of(cx);
    let arrangement = desk.arrangement.read(cx);
    if arrangement.presence != Presence::NotYet
        && let Some(file) = &desk.folders.window
    {
        WindowMemory::of(window, arrangement, Look::of(cx).wishes().hues).write(file);
    }
}

pub fn remember_at_the_end(cx: &mut App) {
    if let Some(main) = Desk::of(cx).arrangement.read(cx).main {
        let _ = main.update(cx, |_, window, cx| remember(window, cx));
    }
}
