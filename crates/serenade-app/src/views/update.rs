use gpui_kit::App;
use serenade_core::brand;
use serenade_services::Update;

use super::dialog::{self, Content};
use crate::{
    desk::Desk,
    downloads::size_label,
    texts,
    ui::{Button, Icon},
    updates::{self, Step},
};

/// Asks before the app is closed and replaced by its new version.
pub fn content(update: &Update, cx: &App) -> Content {
    let updates = updates::of(cx);
    let size = size_label(update.bytes() as u64).to_string();
    let page = {
        let page = update.page();
        Button::new("update-page", texts::what_is_new())
            .icon(Icon::Open)
            .press(move |_, _, cx| cx.open_url(page.as_str()))
    };
    let later = || {
        Button::new("update-later", texts::later()).press(|_, window, cx| dialog::leave(window, cx))
    };
    let start = |label| {
        let update = update.clone();
        Button::new("update-now", label)
            .main()
            .press(move |_, _, cx| updates::with(cx, |updates, cx| updates.install(&update, cx)))
    };
    let (text, buttons) = if !updates.can_install() {
        (
            texts::update_by_hand(brand::NAME),
            vec![page.main(), later()],
        )
    } else {
        match updates.step() {
            Step::Fetching => (
                texts::update_loads(brand::NAME, size),
                vec![
                    Button::new("update-stop", texts::cancel()).press(|_, _, cx| {
                        updates::with(cx, |updates, cx| updates.stop(cx));
                    }),
                ],
            ),
            Step::Failed(why) => (
                texts::update_failed(why.to_string()),
                vec![start(texts::try_again()), page, later()],
            ),
            Step::Resting | Step::Looking | Step::IsNewest => (
                if updates.is_ready(update) {
                    texts::update_is_ready(brand::NAME)
                } else {
                    texts::update_text(brand::NAME, size)
                },
                vec![start(texts::update_now()), page, later()],
            ),
        }
    };
    let interrupts = updates.can_install() && Desk::of(cx).playing.read(cx).is_playing();
    Content {
        id: "update",
        width: 460.0,
        title: format!("{} {}", brand::NAME, update.version).into(),
        text,
        hint: interrupts.then(texts::update_stops_music),
        body: None,
        buttons,
        on_enter: None,
    }
}
