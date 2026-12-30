use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, SharedString, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use serenade_core::{
    brand,
    listen::ListenService,
    settings::{SMALLEST_PORT, Settings},
};
use serenade_services::{DiscordState, LocalState};

use super::{Row, SettingsView, row, switch};
use crate::{
    connections,
    desk::Desk,
    notices::Notice,
    texts,
    theme::Look,
    ui::{Button, EdgeExt, Icon, Space, u},
};

const TOKEN_PAGE: &str = "https://listenbrainz.org/settings/";
const LAST_FM: &str = "https://www.last.fm/";
const EXPLANATION: &str = "blob/main/docs/local-connection.md";

/// What is typed to connect something.
#[derive(Clone)]
pub struct Fields {
    token: Entity<InputState>,
    port: Entity<InputState>,
}

impl Fields {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let port = Desk::of(cx).preferences.read(cx).settings().local_port;
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(texts::user_token())
                .masked(true)
        });
        cx.subscribe_in(&token, window, |_, token, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                join_listenbrainz(token, window, cx);
            }
        })
        .detach();
        let port = cx.new(|cx| InputState::new(window, cx).default_value(port.to_string()));
        cx.subscribe_in(&port, window, |_, port, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let typed = port.read(cx).value().trim().parse::<u16>();
                match typed.ok().filter(|port| *port >= SMALLEST_PORT) {
                    Some(typed) => use_port(typed, cx),
                    None => {
                        let known = Desk::of(cx).preferences.read(cx).settings().local_port;
                        port.update(cx, |port, cx| port.set_value(known.to_string(), window, cx));
                    }
                }
            }
        })
        .detach();
        Self { token, port }
    }
}

pub fn rows(settings: &Settings, fields: &Fields, cx: &App) -> Vec<Row> {
    let mut rows = discord(settings, cx);
    rows.extend(last_fm(cx));
    rows.push(listenbrainz(&fields.token, cx));
    rows.extend(local(settings, &fields.port, cx));
    rows
}

/// What Last.fm wants to have said by an app that uses it.
pub fn credit(cx: &App) -> Option<Row> {
    connections::of(cx).accounts().offers_last_fm.then(|| {
        let open = Button::new("audioscrobbler", texts::open_website())
            .icon(Icon::Open)
            .press(|_, _, cx| cx.open_url(LAST_FM));
        row(texts::audioscrobbler(), texts::audioscrobbler_hint(), open)
    })
}

fn discord(settings: &Settings, cx: &App) -> Vec<Row> {
    let state = connections::of(cx).discord();
    let shown = settings.discord;
    let hint = match state {
        _ if !shown.is_on => texts::discord_hint(),
        _ if settings.is_private => texts::discord_is_private(),
        DiscordState::NotFound => texts::discord_not_found(),
        DiscordState::Connected => texts::discord_connected(),
        DiscordState::Resting => texts::discord_rests(),
    };
    let main = switch(
        "discord",
        texts::discord(),
        shown.is_on,
        |settings, is_on| {
            settings.discord.is_on = is_on;
            settings.knows_about_discord = true;
        },
    );
    let mut rows = vec![row(texts::discord(), hint, main)];
    if shown.is_on {
        let part = |id, label: SharedString, hint, is_on, set: fn(&mut Settings, bool)| {
            row(label.clone(), hint, switch(id, label, is_on, set))
        };
        rows.extend([
            part(
                "discord-artist",
                texts::discord_artist(),
                texts::discord_artist_hint(),
                shown.shows_artist,
                |settings, is_on| settings.discord.shows_artist = is_on,
            ),
            part(
                "discord-cover",
                texts::discord_cover(),
                texts::discord_cover_hint(),
                shown.shows_cover,
                |settings, is_on| settings.discord.shows_cover = is_on,
            ),
            part(
                "discord-time",
                texts::discord_time(),
                texts::discord_time_hint(),
                shown.shows_time,
                |settings, is_on| settings.discord.shows_time = is_on,
            ),
            part(
                "discord-link",
                texts::discord_link(),
                texts::discord_link_hint(),
                shown.shows_link,
                |settings, is_on| settings.discord.shows_link = is_on,
            ),
            part(
                "discord-invitation",
                texts::discord_invitation(brand::NAME),
                texts::discord_invitation_hint(brand::NAME),
                shown.shows_invitation,
                |settings, is_on| settings.discord.shows_invitation = is_on,
            ),
        ]);
    }
    rows
}

fn last_fm(cx: &App) -> Option<Row> {
    let connections = connections::of(cx);
    let accounts = connections.accounts();
    if !accounts.offers_last_fm {
        return None;
    }
    let service = ListenService::LastFm;
    let connect = |label| {
        Button::new("connect-last-fm", label)
            .icon(Icon::SignIn)
            .press(|_, _, cx| connections::with(cx, |it, cx| it.join_last_fm(cx)))
    };
    if accounts.waits_for_browser {
        let cancel = Button::new("stop-connecting", texts::cancel())
            .press(|_, _, cx| connections::with(cx, |it, cx| it.stop_joining(cx)));
        let hint = texts::allow_in_browser(brand::NAME);
        return Some(row(texts::last_fm(), hint, cancel));
    }
    let trouble = connections.trouble(service);
    let Some(account) = accounts.known.get(&service) else {
        let hint = trouble.unwrap_or_else(texts::last_fm_hint);
        return Some(row(texts::last_fm(), hint, connect(texts::connect())));
    };
    let again = account.is_over.then(|| connect(texts::connect_again()));
    let control = div()
        .flex()
        .gap(Space::Near)
        .children(again)
        .child(leave("leave-last-fm", service));
    let hint = trouble.unwrap_or_else(|| known_as(&account.name, account.is_over));
    Some(row(texts::last_fm(), hint, control))
}

fn listenbrainz(token: &Entity<InputState>, cx: &App) -> Row {
    let service = ListenService::ListenBrainz;
    let connections = connections::of(cx);
    let trouble = connections.trouble(service);
    let known = connections.accounts().known.get(&service);
    if let Some(account) = known.filter(|account| !account.is_over) {
        let hint = known_as(&account.name, false);
        return row(
            texts::listenbrainz(),
            hint,
            leave("leave-listenbrainz", service),
        );
    }
    let hint = trouble.or_else(|| known.map(|account| known_as(&account.name, true)));
    let connect = Button::new("connect-listenbrainz", texts::connect()).press({
        let token = token.clone();
        move |_, window, cx| join_listenbrainz(&token, window, cx)
    });
    let page = Button::new("listenbrainz-token-page", texts::get_token())
        .icon(Icon::Open)
        .press(|_, _, cx| cx.open_url(TOKEN_PAGE));
    let buttons = div()
        .flex()
        .justify_end()
        .gap(Space::Near)
        .child(page)
        .children(known.map(|_| leave("leave-listenbrainz", service)))
        .child(connect);
    let control = div()
        .flex()
        .flex_col()
        .gap(Space::Near)
        .child(field(token, texts::user_token(), 270.0, cx))
        .child(buttons);
    row(
        texts::listenbrainz(),
        hint.unwrap_or_else(texts::listenbrainz_hint),
        control,
    )
}

fn local(settings: &Settings, port: &Entity<InputState>, cx: &App) -> Vec<Row> {
    let connections = connections::of(cx);
    let state = connections.local();
    let hint = match state {
        _ if !settings.local_connection => texts::local_hint(),
        LocalState::Open { port } => texts::local_is_open(port),
        LocalState::Taken { port, .. } => texts::local_is_taken(port),
        LocalState::Closed => texts::local_opens(),
    };
    let explain = Button::new("explain-local", texts::how_it_works())
        .icon(Icon::Open)
        .press(|_, _, cx| cx.open_url(&format!("{}/{EXPLANATION}", brand::REPOSITORY)));
    let main = switch(
        "local-connection",
        texts::local_connection(),
        settings.local_connection,
        |settings, is_on| settings.local_connection = is_on,
    );
    let main = div()
        .flex()
        .items_center()
        .gap(Space::Part)
        .child(explain)
        .child(main);
    let mut rows = vec![row(texts::local_connection(), hint, main)];
    let Some(token) = connections.token().filter(|_| settings.local_connection) else {
        return rows;
    };
    let other_port = match state {
        LocalState::Taken {
            free: Some(free), ..
        } => Some(free),
        _ => None,
    };
    let other_port = other_port.map(|free| {
        let port = port.clone();
        Button::new("use-free-port", texts::use_port(free))
            .main()
            .press(move |_, window, cx| {
                port.update(cx, |port, cx| port.set_value(free.to_string(), window, cx));
                use_port(free, cx);
            })
    });
    let ports = div()
        .flex()
        .items_center()
        .gap(Space::Near)
        .children(other_port)
        .child(field(port, texts::local_port(), 90.0, cx));
    rows.push(row(texts::local_port(), texts::local_port_hint(), ports));
    let link = format!(
        "http://127.0.0.1:{}/overlay?token={token}",
        settings.local_port
    );
    let link = copy("copy-overlay", texts::copy_link(), link);
    rows.push(row(texts::overlay(), texts::overlay_hint(), link));
    let renew = Button::new("new-token", texts::new_token()).press(|_, _, cx| {
        connections::with(cx, |it, cx| it.renew_token(cx));
        Notice::news(texts::token_is_new()).show(cx);
    });
    let tokens = div().flex().gap(Space::Near).child(renew).child(copy(
        "copy-token",
        texts::copy_token(),
        token.to_owned(),
    ));
    rows.push(row(texts::local_token(), texts::local_token_hint(), tokens));
    rows
}

fn known_as(name: &str, is_over: bool) -> SharedString {
    if is_over {
        texts::connection_is_over()
    } else {
        texts::connected_as(name.to_owned())
    }
}

fn leave(id: &'static str, service: ListenService) -> Button {
    Button::new(id, texts::disconnect())
        .press(move |_, _, cx| connections::with(cx, |it, cx| it.leave(service, cx)))
}

fn copy(id: &'static str, label: SharedString, text: String) -> Button {
    Button::new(id, label).press(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        Notice::news(texts::copied()).show(cx);
    })
}

fn field(input: &Entity<InputState>, label: SharedString, width: f32, cx: &App) -> AnyElement {
    let look = Look::of(cx);
    div()
        .w(u(width))
        .h(u(32.0))
        .px(Space::Tight)
        .flex()
        .items_center()
        .rounded(u(look.corners(8.0)))
        .bg(look.raised)
        .edged(look)
        .child(Input::new(input).appearance(false).aria_label(label))
        .into_any_element()
}

fn use_port(port: u16, cx: &mut App) {
    Desk::change_settings(cx, |settings| settings.local_port = port);
}

fn join_listenbrainz(token: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    let typed = token.read(cx).value();
    if typed.trim().is_empty() {
        token.update(cx, |token, cx| token.focus(window, cx));
        return;
    }
    token.update(cx, |token, cx| token.set_value("", window, cx));
    connections::with(cx, |it, cx| it.join_listenbrainz(&typed, cx));
}
