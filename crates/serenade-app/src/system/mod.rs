mod call;
mod media;
mod request;
pub mod shortcuts;
mod start_entry;
pub mod taskbar;
pub mod tray;

pub use call::{Call, IN_TRAY, first_or_told};
pub use request::Request;
pub use shortcuts::{Shortcuts, Trouble as ShortcutTrouble, WindowsKeyboard, act_label};
pub use start_entry::{StartEntry, StartState};

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{AnyWindowHandle, App, AppContext, AsyncApp, Context, Entity, Task};
use serenade_win::WindowId;
use tokio::sync::{
    mpsc::{UnboundedReceiver, UnboundedSender},
    watch,
};

use self::{
    media::{Media, MediaShown},
    taskbar::TaskbarShown,
    tray::{Tray, TrayShown},
};
use crate::{desk::Desk, main_window, preferences::Preferences};

/// What Windows shows of this app outside of its windows.
pub struct System {
    media: Media,
    media_shown: watch::Sender<MediaShown>,
    taskbar_shown: watch::Sender<TaskbarShown>,
    tray_shown: watch::Sender<TrayShown>,
    tray: Rc<RefCell<Option<Tray>>>,
    tell: UnboundedSender<Request>,
    main: Option<AnyWindowHandle>,
    taskbar: Option<Task<()>>,
    tasks: Vec<Task<()>>,
}

impl System {
    pub fn start(
        requests: (UnboundedSender<Request>, UnboundedReceiver<Request>),
        cx: &mut App,
    ) -> Entity<Self> {
        let (tell, mut told) = requests;
        cx.new(|cx| {
            let desk = Desk::of(cx);
            let (playing, preferences) = (desk.playing.clone(), desk.preferences.clone());
            let (cover, arrangement) = (desk.playing_cover.clone(), desk.arrangement.clone());
            let position = playing.read(cx).position.clone();
            cx.observe(&playing, |system: &mut Self, _, cx| system.look(cx))
                .detach();
            cx.observe(&position, |system: &mut Self, _, cx| system.look(cx))
                .detach();
            cx.observe(&cover, |system: &mut Self, _, cx| system.look(cx))
                .detach();
            cx.observe(&arrangement, |system: &mut Self, arrangement, cx| {
                system.follow(arrangement.read(cx).main, cx);
            })
            .detach();
            cx.observe(
                &preferences,
                |system: &mut Self, _: Entity<Preferences>, cx| system.look(cx),
            )
            .detach();
            let mut system = Self {
                media: Media::default(),
                media_shown: watch::Sender::default(),
                taskbar_shown: watch::Sender::default(),
                tray_shown: watch::Sender::default(),
                tray: Rc::default(),
                tell: tell.clone(),
                main: None,
                taskbar: None,
                tasks: Vec::new(),
            };
            system.look(cx);
            let media = system.media_shown.subscribe();
            system.tasks = vec![
                cx.spawn({
                    let tell = tell.clone();
                    async move |_, _| {
                        #[cfg(feature = "workbench")]
                        if crate::workbench::leaves_media_keys_alone() {
                            return;
                        }
                        media::keep(media, tell).await;
                    }
                }),
                cx.spawn({
                    let (tray, shown) = (system.tray.clone(), system.tray_shown.subscribe());
                    async move |_, cx| {
                        open_tray(&tray, tell, cx);
                        tray::keep(&tray, shown).await;
                    }
                }),
                cx.spawn({
                    let tray_shown = system.tray_shown.clone();
                    async move |_, cx| {
                        while let Some(request) = told.recv().await {
                            cx.update(|cx| request.obey(cx));
                            tray_shown.send_modify(|_| {});
                        }
                    }
                }),
            ];
            system
        })
    }

    /// The buttons on the taskbar belong to one window, and end with it.
    fn follow(&mut self, main: Option<AnyWindowHandle>, cx: &mut Context<Self>) {
        if self.main == main {
            return;
        }
        self.main = main;
        self.taskbar = main.map(|main| {
            let (shown, tell) = (self.taskbar_shown.subscribe(), self.tell.clone());
            cx.spawn(async move |_, cx| {
                let window = main.update(cx, |_, window, _| WindowId::of(window));
                if let Ok(Some(window)) = window {
                    taskbar::keep(window, shown, tell).await;
                }
            })
        });
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let media = self.media.now(cx);
        tell(&self.media_shown, media);
        tell(&self.taskbar_shown, TaskbarShown::of(cx));
        tell(&self.tray_shown, TrayShown::of(cx));
    }

    pub fn close(&mut self) {
        self.taskbar = None;
        self.tasks.clear();
        drop(self.tray.take());
    }
}

fn open_tray(tray: &RefCell<Option<Tray>>, tell: UnboundedSender<Request>, cx: &mut AsyncApp) {
    let opened = Tray::open(tell);
    if let Err(error) = &opened {
        tracing::warn!(%error, "the tray icon cannot be shown");
    }
    let opened = opened.ok();
    let has_tray = opened.is_some();
    *tray.borrow_mut() = opened;
    cx.update(|cx| {
        Desk::arrange(cx, |arrangement| arrangement.has_tray = has_tray);
        if !has_tray {
            main_window::show(cx);
        }
    });
}

fn tell<T: PartialEq>(line: &watch::Sender<T>, now: T) {
    line.send_if_modified(|shown| {
        let is_new = *shown != now;
        *shown = now;
        is_new
    });
}
