use gpui_kit::{
    AnyElement, App, ClickEvent, FontWeight, Role, TestSupportExt, Window,
    component::menu::PopupMenu, div, point, prelude::*,
};
use serenade_core::settings::Settings;
use serenade_services::Account;

use crate::{
    desk::Desk,
    frame::TITLE_BAR,
    household, menus,
    notices::Notice,
    router::{self, Route},
    texts,
    theme::Look,
    ui::{EdgeExt, Icon, PressExt, Space, TextSize, cover, focus_ring, icon, link_text, tip, u},
};

const PICTURE: f32 = 28.0;

/// The picture of the listening account, which opens everything about accounts.
pub fn account_button(window: &mut Window, cx: &mut App) -> AnyElement {
    let active = household::of(cx).active().cloned();
    let look = Look::of(cx);
    let (raised, muted) = (look.raised, look.muted);
    let picture = active
        .as_ref()
        .and_then(|account| account.channel.picture.as_ref());
    let picture = match picture {
        Some(picture) => cover(Some(picture), PICTURE, PICTURE / 2.0, window, cx),
        None => div()
            .size(u(PICTURE))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(raised)
            .edged(look)
            .child(icon(Icon::Account, 16.0).text_color(muted))
            .into_any_element(),
    };
    let name = match active {
        Some(account) => account.channel.name.into(),
        None => texts::not_signed_in(),
    };
    div()
        .id("account")
        .role(Role::Button)
        .aria_label(texts::account_menu())
        .aria_description(name.clone())
        .test_support()
        .tab_index(0)
        .flex_none()
        .rounded_full()
        .cursor_pointer()
        .hover(|button| button.opacity(0.85))
        .focus_visible(focus_ring(cx))
        .tooltip(tip(name))
        .on_click(|event: &ClickEvent, window, cx| {
            let under_bar = u(TITLE_BAR).to_pixels(window.rem_size());
            let at = point(event.position().x, under_bar);
            menus::show(texts::account_menu(), at, window, cx, |menu, _, cx| {
                fill(menu, cx)
            });
        })
        .child(picture)
        .into_any_element()
}

fn fill(menu: PopupMenu, cx: &App) -> PopupMenu {
    let household = household::of(cx);
    let active = household.active().map(|account| account.id);
    let has_accounts = !household.accounts().is_empty();
    let menu = household.accounts().iter().fold(menu, |menu, account| {
        let id = account.id;
        let choose = move |_: &mut Window, cx: &mut App| {
            household::with(cx, |household, cx| household.switch(Some(id), cx));
        };
        menu.item(menus::choice(label_of(account), active == Some(id), choose))
    });
    let menu = menu.when(has_accounts, |menu| {
        let nobody = |_: &mut Window, cx: &mut App| {
            household::with(cx, |household, cx| household.switch(None, cx));
        };
        let label = texts::listen_without_account();
        menu.item(menus::choice(label, active.is_none(), nobody))
            .separator()
    });
    let sign_in = if has_accounts {
        texts::add_account()
    } else {
        texts::sign_in()
    };
    let is_private = settings(cx).is_private;
    let menu = menu
        .item(menus::entry(Icon::SignIn, sign_in, |_, cx| {
            router::open(Route::SignIn, cx);
        }))
        .item(menus::choice(
            texts::private_mode(),
            is_private,
            move |_, cx| set_private(!is_private, cx),
        ));
    menu.when(has_accounts, |menu| {
        let manage = |_: &mut Window, cx: &mut App| router::open(Route::Settings, cx);
        menu.item(menus::entry(
            Icon::Settings,
            texts::manage_accounts(),
            manage,
        ))
    })
}

fn label_of(account: &Account) -> gpui_kit::SharedString {
    let name = account.channel.name.clone();
    if account.is_over {
        texts::sign_in_again_for(name)
    } else {
        name.into()
    }
}

pub fn set_private(is_private: bool, cx: &mut App) {
    Desk::change_settings(cx, |settings| settings.is_private = is_private);
    if is_private {
        about_private_mode(cx);
    } else {
        Notice::news(texts::private_mode_off()).show(cx);
    }
}

fn about_private_mode(cx: &mut App) {
    let text = match household::of(cx).active() {
        Some(_) => texts::private_mode_on_with_account(),
        None => texts::private_mode_on(),
    };
    Notice::news(text)
        .button(texts::turn_off(), |_, cx| set_private(false, cx))
        .show(cx);
}

pub fn private_chip(cx: &App) -> Option<AnyElement> {
    if !settings(cx).is_private {
        return None;
    }
    let look = Look::of(cx);
    let (raised, text) = (look.raised, look.text);
    let chip = div()
        .id("private")
        .role(Role::Button)
        .aria_label(texts::private_mode())
        .test_support()
        .tab_index(0)
        .flex_none()
        .h(u(26.0))
        .px(Space::Part)
        .flex()
        .items_center()
        .gap(Space::Close)
        .rounded_full()
        .bg(raised)
        .edged(look)
        .text_size(TextSize::Note)
        .cursor_pointer()
        .hover(move |chip| chip.bg(raised.opacity(0.85)))
        .focus_visible(focus_ring(cx))
        .on_press(|_, _, cx| about_private_mode(cx))
        .child(icon(Icon::Private, 14.0).text_color(text))
        .child(texts::private());
    Some(chip.into_any_element())
}

/// Says that the chosen account does not work any more, until it does.
pub fn banner(cx: &App) -> Option<AnyElement> {
    household::of(cx).active().filter(|it| it.is_over)?;
    let look = Look::of(cx);
    let (raised, accent) = (look.raised, look.accent);
    let banner = div()
        .id("sign-in-ended")
        .role(Role::Alert)
        .aria_label(texts::sign_in_ended())
        .test_support()
        .flex_none()
        .px(Space::Wide)
        .py(Space::Near)
        .flex()
        .items_center()
        .justify_between()
        .gap(Space::Block)
        .bg(raised.opacity(0.8))
        .child(div().min_w_0().child(texts::sign_in_ended()))
        .child(
            div()
                .flex_none()
                .text_color(accent)
                .font_weight(FontWeight::SEMIBOLD)
                .child(link_text(
                    "sign-in-again",
                    texts::sign_in_again(),
                    |_, _, cx| router::open(Route::SignIn, cx),
                    cx,
                )),
        );
    Some(banner.into_any_element())
}

fn settings(cx: &App) -> &Settings {
    Desk::of(cx).preferences.read(cx).settings()
}
