use gpui_kit::{App, Window};
use serenade_core::{brand, settings::WhenClosed};

use super::dialog::{self, Content};
use crate::{desk::Desk, main_window, texts, ui::Button};

/// Asks once what closing the window means for the music.
pub fn content() -> Content {
    Content {
        id: "close-question",
        width: 440.0,
        title: texts::keep_playing_title(),
        text: texts::keep_playing_text(brand::NAME),
        hint: Some(texts::keep_playing_later()),
        body: None,
        buttons: vec![
            Button::new("keep-playing", texts::keep_playing())
                .main()
                .press(|_, window, cx| answer(WhenClosed::Tray, window, cx)),
            Button::new("quit-instead", texts::quit_instead())
                .press(|_, window, cx| answer(WhenClosed::Quit, window, cx)),
        ],
        on_enter: Some(|window, cx| answer(WhenClosed::Tray, window, cx)),
    }
}

fn answer(when_closed: WhenClosed, window: &mut Window, cx: &mut App) {
    dialog::leave(window, cx);
    Desk::change_settings(cx, |settings| settings.when_closed = Some(when_closed));
    if main_window::may_close(window, cx) {
        window.remove_window();
    }
}
