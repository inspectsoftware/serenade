mod exchange;
mod on_air;
mod portraits;

use std::mem;

use gpui_kit::{App, Context, SharedString, Task, WeakEntity};
use serenade_core::{listen::ListenService, settings::Settings};
use serenade_services::{DiscordState, Door, ListenAccounts, LocalState};
use tokio::sync::{mpsc::unbounded_channel, watch};

pub use self::exchange::{Exchange, Lines, OnlineExchange};
use self::{on_air::OnAir, portraits::Portraits};
use crate::{
    catalogue::Answer, desk::Desk, main_window, notices::Notice, playing::describe,
    system::Request, texts, theme::Look,
};

/// Discord, Last.fm, ListenBrainz and the programs on this PC that hear what plays.
pub struct Connections {
    lines: Lines,
    on_air: OnAir,
    portraits: Portraits,
    accounts: ListenAccounts,
    discord: DiscordState,
    local: LocalState,
    token: Option<String>,
    joining: Option<Task<()>>,
    trouble: Option<(ListenService, SharedString)>,
    _hearing: Vec<Task<()>>,
}

pub fn with<R>(
    cx: &mut App,
    act: impl FnOnce(&mut Connections, &mut Context<Connections>) -> R,
) -> R {
    let connections = Desk::of(cx).connections.clone();
    connections.update(cx, act)
}

pub fn of(cx: &App) -> &Connections {
    Desk::of(cx).connections.read(cx)
}

/// Tells listeners once that Discord can show what they play.
pub fn offer_discord(cx: &mut App) {
    let desk = Desk::of(cx);
    let settings = desk.preferences.read(cx).settings();
    let is_known = settings.knows_about_discord || settings.discord.is_on;
    let has_other_news = desk.notices.read(cx).shown().is_some();
    if is_known || settings.is_private || !settings.is_set_up || has_other_news {
        return;
    }
    Desk::change_settings(cx, |settings| settings.knows_about_discord = true);
    Notice::news(texts::discord_question())
        .button(texts::turn_on(), |_, cx| {
            Desk::change_settings(cx, |settings| settings.discord.is_on = true);
        })
        .staying()
        .show(cx);
}

impl Connections {
    pub fn new(mut lines: Lines, cx: &mut Context<Self>) -> Self {
        let accounts = lines.accounts.borrow_and_update().clone();
        let local = *lines.local.borrow_and_update();
        let discord = *lines.discord.borrow_and_update();
        let mut hearing = vec![
            hear(&lines.accounts, cx, |connections, accounts, cx| {
                let was_waiting = connections.accounts.waits_for_browser;
                connections.accounts = accounts;
                let last_fm = connections.accounts.known.get(&ListenService::LastFm);
                let is_joined = last_fm.is_some_and(|account| !account.is_over);
                if was_waiting && !connections.accounts.waits_for_browser && is_joined {
                    main_window::show(cx);
                }
            }),
            hear(&lines.local, cx, |connections, local, _| {
                connections.local = local;
            }),
            hear(&lines.discord, cx, |connections, discord, _| {
                connections.discord = discord;
            }),
        ];
        let mut commands = mem::replace(&mut lines.commands, unbounded_channel().1);
        hearing.push(cx.spawn(async move |_, cx| {
            while let Some(command) = commands.recv().await {
                cx.update(|cx| Request::from(command).obey(cx));
            }
        }));
        Self {
            lines,
            on_air: OnAir::default(),
            portraits: Portraits::default(),
            accounts,
            discord,
            local,
            token: None,
            joining: None,
            trouble: None,
            _hearing: hearing,
        }
    }

    /// Starts to tell the services what plays. The desk has to be there.
    pub fn listen(&mut self, cx: &mut Context<Self>) {
        let desk = Desk::of(cx);
        let (playing, preferences) = (desk.playing.clone(), desk.preferences.clone());
        let (household, cover) = (desk.household.clone(), desk.playing_cover.clone());
        let position = playing.read(cx).position.clone();
        cx.observe(&playing, |it, _, cx| it.look(cx)).detach();
        cx.observe(&position, |it, _, cx| it.look(cx)).detach();
        cx.observe(&household, |it, _, cx| it.look(cx)).detach();
        cx.observe(&cover, |it, _, cx| it.look(cx)).detach();
        cx.observe_global::<Look>(Self::look).detach();
        cx.observe(&preferences, |it, preferences, cx| {
            let settings = preferences.read(cx).settings().clone();
            it.follow(&settings, cx);
        })
        .detach();
        let settings = preferences.read(cx).settings().clone();
        self.follow(&settings, cx);
    }

    pub fn accounts(&self) -> &ListenAccounts {
        &self.accounts
    }

    pub fn discord(&self) -> DiscordState {
        self.discord
    }

    pub fn local(&self) -> LocalState {
        self.local
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Why a website was not connected.
    pub fn trouble(&self, service: ListenService) -> Option<SharedString> {
        let (about, trouble) = self.trouble.as_ref()?;
        (*about == service).then(|| trouble.clone())
    }

    pub fn join_last_fm(&mut self, cx: &mut Context<Self>) {
        let answer = self.lines.exchange.join_last_fm();
        self.join(ListenService::LastFm, answer, cx, |page, cx| match page {
            Some(page) => {
                cx.open_url(page.as_str());
                None
            }
            None => Some(texts::last_fm_refuses()),
        });
    }

    pub fn stop_joining(&mut self, cx: &mut Context<Self>) {
        self.joining = None;
        self.lines.exchange.stop_joining();
        cx.notify();
    }

    pub fn join_listenbrainz(&mut self, token: &str, cx: &mut Context<Self>) {
        let answer = self.lines.exchange.join_listenbrainz(token);
        self.join(ListenService::ListenBrainz, answer, cx, |is_known, _| {
            (!is_known).then(texts::token_not_accepted)
        });
    }

    pub fn leave(&mut self, service: ListenService, cx: &mut Context<Self>) {
        self.trouble = None;
        self.lines.exchange.leave(service);
        cx.notify();
    }

    pub fn renew_token(&mut self, cx: &mut Context<Self>) {
        self.token = self.lines.exchange.new_token();
        let settings = Desk::of(cx).preferences.read(cx).settings().clone();
        self.follow(&settings, cx);
    }

    fn join<T: 'static>(
        &mut self,
        service: ListenService,
        answer: Answer<T>,
        cx: &mut Context<Self>,
        accept: impl FnOnce(T, &mut App) -> Option<SharedString> + 'static,
    ) {
        self.trouble = None;
        self.joining = Some(cx.spawn(async move |connections, cx| {
            let answer = answer.await;
            let _ = connections.update(cx, |connections, cx| {
                connections.joining = None;
                let trouble = match answer {
                    Ok(answer) => accept(answer, cx),
                    Err(trouble) => Some(describe(&trouble)),
                };
                connections.trouble = trouble.map(|trouble| (service, trouble));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn follow(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        if settings.local_connection && self.token.is_none() {
            self.token = self.lines.exchange.token();
        }
        let token = self.token.clone().filter(|_| settings.local_connection);
        let door = token.map(|token| Door {
            port: settings.local_port,
            token,
        });
        self.look(cx);
        tell(&self.lines.choice, settings.discord);
        tell(&self.lines.door, door);
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let settings = Desk::of(cx).preferences.read(cx).settings();
        let shows_portrait = settings.discord.shows_portrait();
        if settings.discord.is_on || settings.local_connection {
            let now = self.on_air.now(&self.portraits, cx);
            if let Some(song) = now
                .song
                .as_ref()
                .filter(|_| shows_portrait && now.is_playing)
            {
                self.portraits.ask(song, cx);
            }
            tell(&self.lines.broadcast, now);
        }
    }
}

fn hear<T: Clone + 'static>(
    line: &watch::Receiver<T>,
    cx: &mut Context<Connections>,
    show: impl Fn(&mut Connections, T, &mut Context<Connections>) + 'static,
) -> Task<()> {
    let mut line = line.clone();
    cx.spawn(async move |connections: WeakEntity<Connections>, cx| {
        while line.changed().await.is_ok() {
            let now = line.borrow_and_update().clone();
            let shown = connections.update(cx, |connections, cx| {
                show(connections, now, cx);
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
        }
    })
}

fn tell<T: PartialEq>(line: &watch::Sender<T>, now: T) {
    line.send_if_modified(|told| {
        let is_new = *told != now;
        *told = now;
        is_new
    });
}
